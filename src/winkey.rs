//! The Windows key alone opens the menu. With another key it does what it always does.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::thread;

use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Tells the keys Turbo Walnut presses itself.
pub const OURS: usize = 0x77686970;
/// A key no keyboard has. The menu has it as a hotkey: only who gets a key may come to the front,
/// and as the Windows key was then not pressed alone, no other start menu opens.
pub const SIGNAL: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// The same for the Windows key and a number, which the taskbar of Windows would otherwise take.
pub const NUMBER: VIRTUAL_KEY = VIRTUAL_KEY(0x97);

static ON: AtomicBool = AtomicBool::new(false);
static NUMBERS: AtomicBool = AtomicBool::new(false);
static LAST: AtomicUsize = AtomicUsize::new(0);
/// Who listens to the keys.
static THREAD: AtomicU32 = AtomicU32::new(0);
/// Tells it to begin again.
const AGAIN: u32 = WM_APP;
/// The longest time in ms between a key that is held and its first repeat, and a little more.
const REPEAT: u32 = 1100;

thread_local! {
    static ALONE: Cell<bool> = const { Cell::new(false) };
    /// When the Windows key was last heard to be down.
    static HEARD: Cell<u32> = const { Cell::new(0) };
    /// The number that is held, which nobody else hears of.
    static HELD: Cell<VIRTUAL_KEY> = const { Cell::new(VIRTUAL_KEY(0)) };
}

pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// Whether the Windows key and a number are for the panel.
pub fn set_numbers(on: bool) {
    NUMBERS.store(on, Ordering::Relaxed);
}

/// The number of the last `NUMBER`, from 0.
pub fn number() -> usize {
    LAST.load(Ordering::Relaxed)
}

/// Which place on the panel a key is for.
fn place(key: VIRTUAL_KEY) -> Option<usize> {
    match key {
        VK_0 => Some(9),
        _ => (VK_1.0..=VK_9.0).contains(&key.0).then(|| (key.0 - VK_1.0) as usize),
    }
}

/// Whether nobody else should get it.
fn takes_number(key: VIRTUAL_KEY, up: bool) -> bool {
    let down = |keys: &[VIRTUAL_KEY]| keys.iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0);
    let Some(place) = place(key) else { return false };
    let held = HELD.get() == key;
    if up {
        if held {
            HELD.set(VIRTUAL_KEY(0));
        }
        return held;
    }
    let windows = down(&[VK_LWIN, VK_RWIN]);
    if !windows {
        // It went up while nobody could hear it, such as when Windows asked for an administrator.
        HELD.set(VIRTUAL_KEY(0));
    }
    if !NUMBERS.load(Ordering::Relaxed) || !windows || down(&[VK_CONTROL, VK_MENU]) {
        return false;
    }
    // It repeats while it is held.
    if !held {
        HELD.set(key);
        LAST.store(place, Ordering::Relaxed);
        unsafe { SendInput(&[press(NUMBER, false), press(NUMBER, true)], size_of::<INPUT>() as i32) };
    }
    true
}

/// On a thread of its own, as every key waits for it.
pub fn start() {
    thread::spawn(|| unsafe {
        let listen = || SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0).ok();
        let mut now = listen();
        THREAD.store(GetCurrentThreadId(), Ordering::Relaxed);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == AGAIN {
                if let Some(old) = now.take() {
                    let _ = UnhookWindowsHookEx(old);
                }
                now = listen();
                ALONE.set(false);
                HELD.set(VIRTUAL_KEY(0));
            }
        }
    });
}

/// Windows stops telling whoever was too slow once, such as while the computer woke up, and does not
/// say so. After that and after the lock screen, it is asked again.
pub fn listen_again() {
    let _ = unsafe { PostThreadMessageW(THREAD.load(Ordering::Relaxed), AGAIN, WPARAM(0), LPARAM(0)) };
}

/// Whether a key that goes down was held already. One that went up behind the lock screen still counts
/// as down, but then it was not heard for longer than it takes to repeat.
fn repeats(down: bool, now: u32, heard: u32) -> bool {
    down && now.wrapping_sub(heard) < REPEAT
}

pub fn press(key: VIRTUAL_KEY, up: bool) -> INPUT {
    let extended = matches!(key, VK_LEFT | VK_RIGHT | VK_LWIN | VK_RWIN);
    let mut flags = if extended { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    let ki = KEYBDINPUT { wVk: key, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

/// Holds the first keys while it presses the last one.
pub fn combine(held: &[VIRTUAL_KEY], key: VIRTUAL_KEY, times: usize) {
    let down = held.iter().map(|&k| press(k, false));
    let taps = (0..times).flat_map(|_| [press(key, false), press(key, true)]);
    let up = held.iter().rev().map(|&k| press(k, true));
    let keys: Vec<INPUT> = down.chain(taps).chain(up).collect();
    unsafe { SendInput(&keys, size_of::<INPUT>() as i32) };
}

unsafe extern "system" fn hook(code: i32, msg: WPARAM, data: LPARAM) -> LRESULT {
    unsafe {
        let key = &*(data.0 as *const KBDLLHOOKSTRUCT);
        let (pressed, up) = (VIRTUAL_KEY(key.vkCode as u16), key.flags.contains(LLKHF_UP));
        let theirs = code == HC_ACTION as i32 && key.dwExtraInfo != OURS;
        if theirs && !up && matches!(pressed, VK_LWIN | VK_RWIN) {
            HELD.set(VIRTUAL_KEY(0));
        }
        if theirs && takes_number(pressed, up) {
            ALONE.set(false);
            return LRESULT(1);
        }
        if theirs && ON.load(Ordering::Relaxed) {
            let code = pressed;
            let win = matches!(code, VK_LWIN | VK_RWIN);
            if !win {
                ALONE.set(false);
            } else if !up {
                // It repeats while it is held. With others held already, it is part of a shortcut.
                let held = [VK_CONTROL, VK_MENU, VK_SHIFT].iter().any(|k| GetAsyncKeyState(k.0 as i32) < 0);
                if !repeats(GetAsyncKeyState(code.0 as i32) < 0, key.time, HEARD.replace(key.time)) {
                    ALONE.set(!held);
                }
            } else if ALONE.replace(false) {
                let keys = [press(SIGNAL, false), press(SIGNAL, true), press(code, true)];
                if SendInput(&keys, size_of::<INPUT>() as i32) == 3 {
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, msg, data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_that_went_up_behind_the_lock_screen_does_not_repeat() {
        assert!(!repeats(false, 5000, 4990));
        assert!(repeats(true, 5000, 4000) && repeats(true, 5, u32::MAX - 5));
        assert!(!repeats(true, 9000, 5000));
    }
}
