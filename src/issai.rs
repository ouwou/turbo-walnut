//! issai, which knows every file on the computer. Without it nothing here is offered.

use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, SystemTime};

use serde::Deserialize;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::core::*;

fn installed(name: PCWSTR) -> Option<String> {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\issai");
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    let to = Some(text.as_mut_ptr().cast());
    let err = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, name, RRF_RT_REG_SZ, None, to, Some(&mut size)) };
    let end = text.iter().position(|&u| u == 0)?;
    err.is_ok().then(|| String::from_utf16_lossy(&text[..end]))
}

/// Where it is installed.
fn folder() -> Option<PathBuf> {
    installed(w!("InstallLocation")).map(PathBuf::from).filter(|f| f.is_absolute())
}

/// Says that this program can pin things, for issai to offer it. The name is only here.
pub fn offer_to_pin() -> std::result::Result<(), Box<dyn std::error::Error>> {
    if !is_there() {
        return Ok(());
    }
    let key = w!(r"Software\issai\Pin");
    for (name, value) in
        [(PCWSTR::null(), HSTRING::from(&*std::env::current_exe()?)), (w!("Name"), h!("Turbo Walnut").clone())]
    {
        let size = (value.len() as u32 + 1) * 2;
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(value.as_ptr().cast()), size) }.ok()?;
    }
    Ok(())
}

/// If it is this Turbo Walnut that was offered.
pub fn no_more_pins(program: &Path) {
    let key = w!(r"Software\issai\Pin");
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    let to = Some(text.as_mut_ptr().cast());
    let read = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, None, RRF_RT_REG_SZ, None, to, Some(&mut size)) };
    let end = text.iter().position(|&u| u == 0).unwrap_or(0);
    if read.is_ok() && String::from_utf16_lossy(&text[..end]).eq_ignore_ascii_case(&program.to_string_lossy()) {
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key) };
    }
}

/// Whether its search and its Task Manager can be opened with a text, which came together with the
/// search that stays. Asked once for each version of the program.
pub fn takes_text() -> bool {
    type Known = Option<((PathBuf, Option<SystemTime>), bool)>;
    static KNOWN: Mutex<Known> = Mutex::new(None);
    let Some(program) = program("issai.exe").filter(|_| is_there()) else { return false };
    let written = std::fs::metadata(&program).and_then(|m| m.modified()).ok();
    let this = (program, written);
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, does)) = known.as_ref().filter(|k| k.0 == this) {
        return *does;
    }
    let help = Command::new(&this.0).args(["find", "--help"]).creation_flags(CREATE_NO_WINDOW.0).output();
    let does = help.is_ok_and(|h| String::from_utf8_lossy(&h.stdout).contains("--serve"));
    *known = Some((this, does));
    does
}

fn program(name: &str) -> Option<PathBuf> {
    // To try one that is not installed.
    if cfg!(debug_assertions)
        && name == "issai.exe"
        && let Some(other) = std::env::var_os("WALNUT_ISSAI")
    {
        return Some(other.into());
    }
    folder().map(|f| f.join(name)).filter(|p| p.exists())
}

pub fn is_there() -> bool {
    program("issai-gui.exe").is_some()
}

/// Its windows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Browse,
    Usage,
    Using,
    Changes,
    Tasks,
    /// Its search with a text. Only if `takes_text`.
    Find,
}

/// Opens one, or hands it to the issai that runs already.
pub fn open(part: Part, about: &str) -> std::io::Result<()> {
    let option = match part {
        Part::Browse => "--browse",
        Part::Usage => "--usage",
        Part::Using => "--using",
        Part::Changes => "--changes",
        Part::Tasks => "--tasks",
        Part::Find => "--find",
    };
    let gui = program("issai-gui.exe").ok_or(std::io::ErrorKind::NotFound)?;
    Command::new(gui).args([option, about]).spawn().map(|_| ())
}

#[derive(Deserialize)]
pub struct Found {
    pub path: String,
    /// On a drive of which no names may be written to another one. Those before 0.9.1 did not say.
    #[serde(default = "unknown")]
    pub private: bool,
}

fn unknown() -> bool {
    true
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    id: u64,
    #[serde(default)]
    results: Vec<Found>,
}

/// One that stays and answers a line with a line, as a process for each letter takes longer.
struct Server {
    process: Child,
    to: ChildStdin,
    from: Receiver<String>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Server {
    fn start(program: &Path) -> Option<Self> {
        let mut command = Command::new(program);
        command.args(["find", "--serve"]).creation_flags(CREATE_NO_WINDOW.0);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut process = command.spawn().ok()?;
        let (to, lines) = (process.stdin.take()?, BufReader::new(process.stdout.take()?).lines());
        let (sender, from) = channel();
        std::thread::spawn(move || lines.map_while(|l| l.ok()).try_for_each(|l| sender.send(l)));
        Some(Self { process, to, from })
    }

    fn ask(&mut self, id: u64, text: &str) -> Option<Answer> {
        let question = serde_json::json!({"id": id, "query": text, "limit": 300, "sort": "modified", "desc": true});
        writeln!(self.to, "{question}").ok()?;
        self.to.flush().ok()?;
        loop {
            let answer: Answer = serde_json::from_str(&self.from.recv_timeout(HUNG).ok()?).ok()?;
            if answer.id == id {
                return Some(answer);
            }
        }
    }
}

const HUNG: Duration = Duration::from_secs(3);

/// Asks for files.
#[derive(Default)]
pub struct Issai {
    server: Option<Server>,
    /// The program that cannot stay, and when that was written. Another one may be able to.
    old: Option<(PathBuf, Option<SystemTime>)>,
    asked: u64,
}

impl Issai {
    /// Whether it is one that stays.
    pub fn is_new(&self) -> bool {
        self.server.is_some()
    }

    /// How long to wait for the next letter before asking.
    pub fn patience(&self) -> Duration {
        Duration::from_millis(if self.is_new() { 5 } else { 50 })
    }

    /// The newest files for a text.
    pub fn find(&mut self, text: &str) -> Vec<Found> {
        let Some(program) = program("issai.exe") else {
            self.server = None;
            return vec![];
        };
        let written = std::fs::metadata(&program).and_then(|m| m.modified()).ok();
        let this = Some((program.clone(), written));
        if self.old != this {
            // A second time, as it may have been updated or ended meanwhile.
            for _ in 0..2 {
                if self.server.is_none() {
                    self.server = Server::start(&program);
                }
                self.asked += 1;
                if let Some(answer) = self.server.as_mut().and_then(|s| s.ask(self.asked, text)) {
                    return answer.results;
                }
                self.server = None;
            }
            self.old = this;
        }
        find_once(&program, text).map(|a| a.results).unwrap_or_default()
    }
}

fn find_once(program: &Path, text: &str) -> Option<Answer> {
    let mut command = Command::new(program);
    command.args(["find", "--json", "--sort", "modified", "--desc", "--limit", "300", "--", text]);
    let out = command.creation_flags(CREATE_NO_WINDOW.0).output().ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_private_unless_told() {
        let read = |t: &str| serde_json::from_str::<Found>(t).unwrap().private;
        assert!(read(r#"{"path":"a"}"#) && read(r#"{"path":"a","private":true}"#));
        assert!(!read(r#"{"path":"a","private":false,"size":1}"#));
    }

    /// With WALNUT_ISSAI as the program, or the installed one.
    #[test]
    #[ignore = "asks the issai that is installed here"]
    fn finds_files() {
        let mut issai = Issai::default();
        for text in ["report", "repor", "a\"b \\ü", "report", "cargo.toml"] {
            let start = std::time::Instant::now();
            let found = issai.find(text).len();
            println!("{text}: {found} in {:?}, stays: {}", start.elapsed(), issai.is_new());
        }
    }
}
