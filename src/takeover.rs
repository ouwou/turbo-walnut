//! Puts the taskbar of Windows away while the panel does its job, and brings it back whatever
//! happens: a second process waits for this one to end.

use std::error::Error;
use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

/// Windows of a class that are not our own.
fn others(class: PCWSTR) -> Vec<HWND> {
    let mut out = Vec::new();
    let mut last = None;
    while let Ok(h) = unsafe { FindWindowExW(None, last, class, None) } {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut process)) };
        if process != std::process::id() {
            out.push(h);
        }
        last = Some(h);
    }
    out
}

/// Explorer's, also while there is one of ours.
pub fn main_bar() -> Option<HWND> {
    others(w!("Shell_TrayWnd")).first().copied()
}

fn bars() -> Vec<HWND> {
    main_bar().into_iter().chain(others(w!("Shell_SecondaryTrayWnd"))).collect()
}

fn message(message: u32, state: u32) -> usize {
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: main_bar().unwrap_or_default(),
        lParam: LPARAM(state as isize),
        ..Default::default()
    };
    unsafe { SHAppBarMessage(message, &mut data) }
}

/// Says how the taskbar was, for as long as it is away. A Turbo Walnut that is started again right after
/// it was ended would otherwise take its own changes for that.
fn note() -> std::path::PathBuf {
    crate::home().join("taskbar.txt")
}

/// Whether it hid itself before any Turbo Walnut changed that, which is also written down.
pub fn hid_itself() -> bool {
    let hid = noted().unwrap_or_else(hides_itself);
    let _ = std::fs::write(note(), if hid { "hides" } else { "stays" });
    hid
}

fn noted() -> Option<bool> {
    match std::fs::read_to_string(note()).as_deref() {
        Ok("hides") => Some(true),
        Ok("stays") => Some(false),
        _ => None,
    }
}

fn hides_itself() -> bool {
    message(ABM_GETSTATE, 0) as u32 & ABS_AUTOHIDE != 0
}

/// One that hides itself keeps no room for itself either.
pub fn set_hides_itself(on: bool) {
    message(ABM_SETSTATE, if on { ABS_AUTOHIDE } else { ABS_ALWAYSONTOP });
}

pub fn is_bar(hwnd: HWND) -> bool {
    bars().contains(&hwnd)
}

/// Explorer shows them again now and then, so this is called again and again.
pub fn put_away() {
    for h in bars().into_iter().filter(|&h| unsafe { IsWindowVisible(h) }.as_bool()) {
        let _ = unsafe { ShowWindowAsync(h, SW_HIDE) };
    }
}

pub fn bring_back(hid_itself: bool) {
    for h in bars() {
        let _ = unsafe { ShowWindowAsync(h, SW_SHOWNA) };
    }
    if !hid_itself {
        set_hides_itself(false);
    }
    let _ = std::fs::remove_file(note());
}

/// Starts the process that brings the taskbar back should this one not get to it. One is enough,
/// however often the taskbar goes and comes.
pub fn start_guard() -> std::io::Result<()> {
    static GUARDED: AtomicBool = AtomicBool::new(false);
    if GUARDED.load(Ordering::Relaxed) {
        return Ok(());
    }
    let start = |flags: PROCESS_CREATION_FLAGS| {
        std::process::Command::new(std::env::current_exe()?)
            .args(["--guard", &std::process::id().to_string()])
            .creation_flags(flags.0)
            .spawn()
    };
    // Not every job lets go of its processes.
    start(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(CREATE_NO_WINDOW))?;
    GUARDED.store(true, Ordering::Relaxed);
    Ok(())
}

pub fn guard(process: &str) -> std::result::Result<(), Box<dyn Error>> {
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, process.parse()?) {
            WaitForSingleObject(handle, INFINITE);
            let _ = CloseHandle(handle);
        }
        crate::panel::live_preview(None, HWND::default());
        // Another Turbo Walnut may have taken over already. Without a note, nothing was changed.
        if FindWindowW(w!("TurboWalnut"), None).is_err() {
            bring_back(noted().unwrap_or(true));
        }
    }
    Ok(())
}
