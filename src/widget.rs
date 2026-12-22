//! What commands of the user say, on the panel. They are only ever taken from the user's own
//! settings: a skin cannot bring any.

use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Globalization::{CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, WaitForSingleObject};
use windows::core::{PCWSTR, w};

use crate::skin::{Align, Element, Kind};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Widget {
    /// Something of `KINDS` that needs no command.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub show: String,
    /// As it would be typed into a command prompt. The first line it prints is shown.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub run: String,
    /// Seconds between two times.
    pub every: u64,
    /// In units of the skin. It does not follow the text, so that nothing beside it moves.
    pub wide: f32,
    /// Opened by a click. Without one, a click runs the command again.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub open: String,
}

impl Default for Widget {
    fn default() -> Self {
        Self { show: String::new(), run: String::new(), every: 60, wide: 110.0, open: String::new() }
    }
}

/// What can be shown without a command, what that is called, and how often to look.
pub const KINDS: [(&str, &str, u64); 6] = [
    ("network", "Network speed", 2),
    ("memory", "Free memory", 5),
    ("disk", "Free room on the disk", 60),
    ("battery", "Battery", 30),
    ("uptime", "Time since the start", 60),
    ("week", "Week of the year", 600),
];

pub const MOST: usize = 8;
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
                let mut before = None;
                loop {
                    let says = if w.show.is_empty() { say(&w.run, LONGEST) } else { known(&w.show, &mut before) };
                    tell(n, says.unwrap_or_else(|| "\u{2013}".into()));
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

/// When it was looked at, and how much had come and gone by then.
type Traffic = (Instant, [u64; 2]);

fn known(what: &str, before: &mut Option<Traffic>) -> Option<String> {
    unsafe {
        match what {
            "battery" => {
                let mut p = SYSTEM_POWER_STATUS::default();
                GetSystemPowerStatus(&mut p).ok()?;
                let plug = if p.ACLineStatus == 1 { "\u{26a1}" } else { "" };
                // 255 is for none.
                (p.BatteryLifePercent <= 100).then(|| format!("{plug}{} %", p.BatteryLifePercent))
            }
            "disk" => {
                let mut free = 0;
                GetDiskFreeSpaceExW(w!(r"C:\"), Some(&mut free), None, None).ok()?;
                Some(format!("C: {}", amount(free)))
            }
            "memory" => {
                let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
                GlobalMemoryStatusEx(&mut m).ok()?;
                Some(format!("{} free", amount(m.ullAvailPhys)))
            }
            "uptime" => {
                let minutes = GetTickCount64() / 60_000;
                Some(match minutes / 1440 {
                    0 => format!("{} h {:02} min", minutes / 60, minutes % 60),
                    days => format!("{days} d {} h", minutes / 60 % 24),
                })
            }
            "week" => {
                let t = GetLocalTime();
                Some(format!("Week {}", week(t.wYear as i64, t.wMonth as i64, t.wDay as i64)))
            }
            "network" => {
                let (now, all) = (Instant::now(), traffic()?);
                let last = before.replace((now, all));
                let speed = |i: usize| {
                    let (since, had) = last?;
                    let seconds = (now - since).as_secs_f32().max(0.1);
                    Some(amount((all[i].saturating_sub(had[i]) as f32 / seconds) as u64))
                };
                let [down, up] = [0, 1].map(|i| speed(i).unwrap_or_else(|| "0 KB".into()));
                Some(format!("\u{2193} {down}  \u{2191} {up}"))
            }
            _ => None,
        }
    }
}

/// Everything that came and went since the start, of all that is plugged in or on.
fn traffic() -> Option<[u64; 2]> {
    unsafe {
        let mut table = std::ptr::null_mut();
        GetIfTable2(&mut table).ok().ok()?;
        let all = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        // Real ones only: the others count the same again. That is the first bit.
        let real = all.iter().filter(|i| i.InterfaceAndOperStatusFlags._bitfield & 1 != 0);
        let sum = real.fold([0, 0], |a, i| [a[0] + i.InOctets, a[1] + i.OutOctets]);
        FreeMibTable(table as *const _);
        Some(sum)
    }
}

/// Bytes, in three digits or so.
fn amount(bytes: u64) -> String {
    let mut value = bytes as f64 / 1024.0;
    let mut units = ["KB", "MB", "GB", "TB"].into_iter();
    let mut unit = units.next().unwrap_or_default();
    while value >= 1000.0
        && let Some(next) = units.next()
    {
        (value, unit) = (value / 1024.0, next);
    }
    if value < 9.95 && unit != "KB" { format!("{value:.1} {unit}") } else { format!("{value:.0} {unit}") }
}

/// As calendars count them: the first one has the first Thursday.
fn week(year: i64, month: i64, day: i64) -> i64 {
    // Days since the first of March of the year 0.
    let days = |y: i64, m: i64, d: i64| {
        let y = if m > 2 { y } else { y - 1 };
        365 * y + y / 4 - y / 100 + y / 400 + (153 * ((m + 9) % 12) + 2) / 5 + d - 1
    };
    let today = days(year, month, day);
    // That was a Wednesday. The Thursday of this week says which year it is of.
    let thursday = today - (today + 2) % 7 + 3;
    let of = [year + 1, year, year - 1].into_iter().find(|y| days(*y, 1, 1) <= thursday).unwrap_or(year);
    (thursday - days(of, 1, 1)) / 7 + 1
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

    #[test]
    fn weeks_are_those_of_calendars() {
        let all = [(2026, 12, 22, 52), (2027, 1, 1, 53), (2027, 1, 4, 1), (2024, 12, 30, 1), (2021, 1, 3, 53)];
        for (y, m, d, wanted) in all.into_iter().chain([(2024, 2, 29, 9), (2023, 1, 1, 52), (2020, 12, 31, 53)]) {
            assert_eq!(week(y, m, d), wanted, "{y}-{m}-{d}");
        }
    }

    #[test]
    fn some_need_no_command() {
        assert_eq!([0, 5 << 10, 1 << 20, 57 << 30, 3 << 40].map(amount), ["0 KB", "5 KB", "1.0 MB", "57 GB", "3.0 TB"]);
        let mut before = None;
        for (kind, ..) in KINDS {
            // Not every computer has a battery.
            assert!(kind == "battery" || known(kind, &mut before).is_some_and(|s| !s.is_empty()), "{kind}");
        }
        assert!(before.is_some() && known("nothing", &mut before).is_none());
    }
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
