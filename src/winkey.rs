//! The Windows key alone opens the menu. With another key it does what it always does.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Tells the keys Turbo Walnut presses itself.
pub const OURS: usize = 0x77686970;
/// A key no keyboard has. The menu has it as a hotkey: only who gets a key may come to the front,
/// and as the Windows key was then not pressed alone, no other start menu opens.
pub const SIGNAL: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    static ALONE: Cell<bool> = const { Cell::new(false) };
}

pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// On a thread of its own, as every key waits for it.
pub fn start() {
    thread::spawn(|| unsafe {
        let Ok(_hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0) else { return };
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
    });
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
        if code == HC_ACTION as i32 && ON.load(Ordering::Relaxed) && key.dwExtraInfo != OURS {
            let code = VIRTUAL_KEY(key.vkCode as u16);
            let up = key.flags.contains(LLKHF_UP);
            let win = matches!(code, VK_LWIN | VK_RWIN);
            if !win {
                ALONE.set(false);
            } else if !up {
                // It repeats while it is held. With others held already, it is part of a shortcut.
                let held = [VK_CONTROL, VK_MENU, VK_SHIFT].iter().any(|k| GetAsyncKeyState(k.0 as i32) < 0);
                if GetAsyncKeyState(code.0 as i32) >= 0 {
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
