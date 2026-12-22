//! What commands of the user say, on the panel. They are only ever taken from the user's own
//! settings: a skin cannot bring any.

use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Globalization::{CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, WaitForSingleObject};
use windows::core::PCWSTR;

use crate::skin::{Align, Element, Kind};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Widget {
    /// As it would be typed into a command prompt. The first line it prints is shown.
    pub run: String,
    /// Seconds between two times.
    pub every: u64,
    /// In units of the skin. It does not follow the text, so that nothing beside it moves.
    pub wide: f32,
    /// Opened by a click. Without one, a click runs the command again.
    pub open: String,
}

impl Default for Widget {
    fn default() -> Self {
        Self { run: String::new(), every: 60, wide: 110.0, open: String::new() }
    }
}

const MOST: usize = 8;
const LONGEST: Duration = Duration::from_secs(30);
/// Windows keep at least this much room.
const FOR_WINDOWS: f32 = 200.0;
/// The same for a panel at the side, and how high each is there.
const FEW_WINDOWS: f32 = 84.0;
const HIGH: f32 = 28.0;
const LETTERS: usize = 80;

/// The commands run until this is dropped.
pub struct Runner(Vec<Sender<()>>);

impl Runner {
    /// `tell` gets the place of a widget and its text.
    pub fn start(all: &[Widget], tell: impl Fn(usize, String) + Clone + Send + 'static) -> Self {
        let one = |(n, w): (usize, &Widget)| {
            let (again, wanted) = channel();
            let (w, tell) = (w.clone(), tell.clone());
            // One that takes long is not in the way of the others.
            thread::spawn(move || {
                loop {
                    tell(n, say(&w.run, LONGEST).unwrap_or_else(|| "\u{2013}".into()));
                    match wanted.recv_timeout(Duration::from_secs(w.every.clamp(2, 86_400))) {
                        Err(RecvTimeoutError::Disconnected) => return,
                        // Many clicks are one.
                        _ => while wanted.try_recv().is_ok() {},
                    }
                }
            });
            again
        };
        Self(all.iter().take(MOST).enumerate().map(one).collect())
    }

    pub fn again(&self, n: usize) {
        self.0.get(n).map(|w| w.send(()));
    }
}

/// Everything that is started in it ends with it.
struct Job(HANDLE);

impl Job {
    fn new() -> Option<Self> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            let job = Self(CreateJobObjectW(None, PCWSTR::null()).ok()?);
            let size = size_of_val(&limits) as u32;
            SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size).ok()?;
            Some(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The first line that a command prints, or nothing if there is none in time.
fn say(line: &str, longest: Duration) -> Option<String> {
    let job = Job::new()?;
    let mut command = Command::new("cmd.exe");
    command.raw_arg(format!("/d /s /c \"{line}\"")).creation_flags(CREATE_NO_WINDOW.0);
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut process = command.current_dir(crate::home()).spawn().ok()?;
    let handle = HANDLE(process.as_raw_handle());
    if unsafe { AssignProcessToJobObject(job.0, handle) }.is_err() {
        let _ = process.kill();
        return None;
    }
    let mut out = process.stdout.take()?;
    let reader = thread::spawn(move || {
        let mut start = Vec::new();
        let _ = out.by_ref().take(4096).read_to_end(&mut start);
        // The rest is not of interest, but the command waits for someone to take it.
        let _ = std::io::copy(&mut out, &mut std::io::sink());
        start
    });
    unsafe { WaitForSingleObject(handle, longest.as_millis() as u32) };
    drop(job);
    let _ = process.wait();
    first_line(&text_of(&reader.join().ok()?))
}

fn first_line(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(line.chars().filter(|c| !c.is_control()).take(LETTERS).collect())
}

/// UTF-8, or else what command prompts use here.
fn text_of(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.into();
    }
    let mut units = vec![0; bytes.len()];
    let count = unsafe { MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut units)) };
    String::from_utf16_lossy(&units[..count.max(0) as usize])
}

/// Puts widgets at the end of the windows of a panel, in the look of those, so that every
/// skin has a place for them.
pub fn place(elements: &mut Vec<Element>, all: &[Widget], texts: &[String]) {
    let Some(at) = elements.iter().position(|e| e.kind == Kind::Windows) else { return };
    let mut new = Vec::new();
    for (n, w) in all.iter().take(MOST).enumerate().rev() {
        let windows = &mut elements[at];
        // Below them, where they are one below the other.
        if windows.column {
            if windows.rect[3] - HIGH < FEW_WINDOWS {
                break;
            }
            windows.rect[3] -= HIGH;
            let [x, y, w, room] = windows.rect;
            let rect = [x, y + room, w, HIGH - windows.gap];
            new.push(button(windows, rect, n, texts));
            continue;
        }
        let wide = if w.wide.is_finite() { w.wide.clamp(24.0, 400.0) } else { 110.0 };
        if windows.rect[2] - wide < FOR_WINDOWS {
            continue;
        }
        windows.rect[2] -= wide;
        let [x, y, room, h] = windows.rect;
        new.push(button(windows, [x + room, y, wide - windows.gap, h], n, texts));
    }
    elements.splice(at + 1..at + 1, new);
}

fn button(windows: &Element, rect: [f32; 4], n: usize, texts: &[String]) -> Element {
    Element {
        kind: Kind::Button,
        rect,
        text: texts.get(n).cloned().unwrap_or_default(),
        action: format!("widget:{n}"),
        align: Align::Center,
        when: None,
        selected: None,
        column: false,
        ..windows.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::side::Edge;

    #[test]
    fn commands_say_one_line() {
        let _ = std::fs::create_dir_all(crate::home());
        let soon = Duration::from_secs(20);
        assert_eq!(say("echo.& echo  one & echo two", soon).as_deref(), Some("one"));
        assert_eq!(say(r#"echo "a  b" | findstr a"#, soon).as_deref(), Some("\"a  b\""));
        assert_eq!((say("exit 3", soon), say("no-such-program-here", soon)), (None, None));
        // What was printed before the end counts, and nothing it started stays.
        let start = std::time::Instant::now();
        assert_eq!(say("echo x& ping -n 30 127.0.0.1", Duration::from_millis(1500)).as_deref(), Some("x"));
        assert!(start.elapsed() < Duration::from_secs(10));
        assert_eq!((text_of("\u{b0}C".as_bytes()), text_of(&[0x41, 0xF8]).chars().count()), ("\u{b0}C".into(), 2));
        assert_eq!(first_line(&"x".repeat(500)).unwrap().len(), LETTERS);
    }

    #[test]
    fn widgets_leave_room_for_windows() {
        for skin in crate::skin::built_in() {
            let Some(panel) = &skin.panel else { continue };
            let mut e = panel.laid_out(1600.0, false);
            let before = e.iter().find(|e| e.kind == Kind::Windows).unwrap().rect;
            let all = vec![Widget::default(); 12];
            place(&mut e, &all, &["a".into(), "b".into()]);
            let windows = e.iter().find(|e| e.kind == Kind::Windows).unwrap().rect;
            let mine: Vec<_> = e.iter().filter(|e| e.action.starts_with("widget:")).collect();
            assert!(!mine.is_empty() && mine.len() <= MOST && windows[2] >= FOR_WINDOWS, "{}", skin.name);
            assert!((windows[2] + mine.len() as f32 * 110.0 - before[2]).abs() < 0.1, "{}", skin.name);
            assert!(mine.iter().all(|m| m.rect[0] >= windows[0] + windows[2]), "{}", skin.name);
            // At the side they are below.
            let mut e = panel.arranged(Edge::Left, [panel.thick(Edge::Left), 1000.0], false, 6);
            place(&mut e, &all, &[]);
            let windows = e.iter().find(|e| e.kind == Kind::Windows).unwrap().rect;
            let mine: Vec<_> = e.iter().filter(|e| e.action.starts_with("widget:")).collect();
            assert!(!mine.is_empty() && windows[3] >= FEW_WINDOWS, "{}", skin.name);
            assert!(
                mine.iter().all(|m| m.rect[1] >= windows[1] + windows[3] && m.rect[2] == windows[2]),
                "{}",
                skin.name
            );
        }
    }
}
