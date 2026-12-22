//! The icons beside the clock. Programs send them to the window of class Shell_TrayWnd they find
//! first, so there is one here, in front of Explorer's. Everything is passed on to Explorer, which
//! still shows the notifications.
//!
//! Progress bars and badges on the buttons of windows come the same way: ITaskbarList3 looks for the
//! window named by the property TaskbandHWND of that window, and sends it the messages below.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::apps::{self, Picture};
use crate::flyout::About;
use crate::takeover::main_bar;

const SIGNATURE: u32 = 0x3475_3423;
/// Kinds of WM_COPYDATA.
const APPBAR: usize = 0;
const ICON: usize = 1;
const WHERE: usize = 3;

#[derive(Clone)]
pub struct Icon {
    pub window: isize,
    pub id: u32,
    guid: Option<[u8; 16]>,
    callback: u32,
    version: u32,
    pub tip: String,
    hidden: bool,
    pub picture: Option<Arc<Picture>>,
    /// Another one for each picture.
    pub serial: u64,
    /// Beside the clock rather than in the drawer.
    pub promoted: bool,
    /// What it is known by after a restart, once that was asked for.
    name: String,
}

impl Icon {
    /// Its program and its number, or what it has instead of a number.
    fn find_name(&self) -> String {
        if let Some(g) = self.guid {
            return g.iter().map(|b| format!("{b:02x}")).collect();
        }
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(HWND(self.window as _), Some(&mut process)) };
        let program = apps::program_of_process(process).unwrap_or_default().to_lowercase();
        format!("{}:{}", program.rsplit('\\').next().unwrap_or_default(), self.id)
    }

    pub fn key(&self) -> String {
        format!("tray:{}:{}", self.window, self.id)
    }

    /// Those of Windows that Turbo Walnut has something of its own for.
    pub fn about(&self) -> Option<About> {
        match self.guid.map(|g| u32::from_le_bytes([g[0], g[1], g[2], g[3]])) {
            Some(0x7820_ae73) => Some(About::Sound),
            Some(0x7820_ae74) => Some(About::Network),
            _ => None,
        }
    }
}

const PROGRESS: u32 = WM_USER + 0x40;
const PROGRESS_STATE: u32 = WM_USER + 0x41;
const BADGE: u32 = WM_USER + 0x4F;
const BAND: PCWSTR = w!("TaskbandHWND");

/// What a program wants on the button of a window.
#[derive(Clone, Default)]
pub struct Mark {
    /// From 0 to 1.
    pub progress: f32,
    /// 0 for none, or a TBPFLAG: 1 busy, 2 normal, 4 failed, 8 paused.
    pub state: u32,
    pub badge: Option<Arc<Picture>>,
    pub serial: u64,
}

#[derive(Default)]
struct State {
    icons: Vec<Icon>,
    marks: HashMap<isize, Mark>,
    serial: u64,
    own: Option<Own>,
    /// Where each is on screen, for programs that ask.
    places: Vec<(String, RECT)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static CHANGED: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);

fn state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(state.get_or_insert_default())
}

fn changed() {
    if let Some(f) = &*CHANGED.lock().unwrap_or_else(|e| e.into_inner()) {
        f();
    }
}

/// What programs send, always with handles of 32 bits.
struct Sent {
    message: u32,
    window: isize,
    id: u32,
    flags: u32,
    callback: u32,
    icon: u32,
    tip: String,
    state: u32,
    mask: u32,
    version: u32,
    guid: [u8; 16],
}

fn parse(data: &[u8]) -> Option<Sent> {
    let number = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    if number(0)? != SIGNATURE {
        return None;
    }
    let text = |at: usize, units: usize| {
        let bytes = data.get(at..(at + units * 2).min(data.len())).unwrap_or_default();
        let units: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        String::from_utf16_lossy(units.split(|&u| u == 0).next().unwrap_or_default())
    };
    // The signature and the message, then NOTIFYICONDATAW as a program of 32 bits has it.
    const AT: usize = 8;
    // Old programs have a shorter one, with a shorter tip and nothing after it.
    let long = number(AT)? as usize >= 936;
    Some(Sent {
        message: number(4)?,
        window: number(AT + 4)? as i32 as isize,
        id: number(AT + 8)?,
        flags: number(AT + 12)?,
        callback: number(AT + 16)?,
        icon: number(AT + 20)?,
        tip: text(AT + 24, if long { 128 } else { 64 }),
        state: if long { number(AT + 280)? } else { 0 },
        mask: if long { number(AT + 284)? } else { 0 },
        version: if long { number(AT + 800)? } else { 0 },
        guid: data.get(AT + 936..AT + 952).and_then(|g| g.try_into().ok()).unwrap_or_default(),
    })
}

impl State {
    fn mark(&mut self, message: u32, window: isize, value: isize, picture: impl FnOnce(isize) -> Option<Picture>) {
        self.serial += 1;
        let mark = self.marks.entry(window).or_default();
        match message {
            PROGRESS => {
                mark.progress = value as u32 as f32 / 65534.0;
                // An amount makes it a normal one, unless it is stopped.
                if mark.state & 12 == 0 {
                    mark.state = 2;
                }
            }
            PROGRESS_STATE => mark.state = value as u32,
            _ => (mark.badge, mark.serial) = (picture(value).map(Arc::new), self.serial),
        }
    }

    fn find(&self, window: isize, id: u32, guid: Option<[u8; 16]>) -> Option<usize> {
        self.icons.iter().position(|i| match guid {
            Some(g) => i.guid == Some(g),
            None => i.window == window && i.id == id,
        })
    }

    /// True if there is something new to see.
    fn take(&mut self, s: Sent, picture: impl FnOnce(u32) -> Option<Picture>) -> bool {
        let guid = (s.flags & NIF_GUID.0 != 0).then_some(s.guid);
        // One that was there before Turbo Walnut is known without its guid.
        let at = self.find(s.window, s.id, guid).or_else(|| self.find(s.window, s.id, None));
        let action = NOTIFY_ICON_MESSAGE(s.message);
        if action == NIM_DELETE {
            return at.map(|i| self.icons.remove(i)).is_some();
        }
        if action == NIM_SETVERSION {
            if let Some(i) = at {
                self.icons[i].version = s.version;
            }
            return false;
        }
        if action != NIM_ADD && action != NIM_MODIFY || action == NIM_MODIFY && at.is_none() {
            return false;
        }
        let at = at.unwrap_or_else(|| {
            self.icons.push(Icon {
                window: s.window,
                id: s.id,
                guid,
                callback: 0,
                version: 0,
                tip: String::new(),
                hidden: false,
                picture: None,
                serial: 0,
                promoted: false,
                name: String::new(),
            });
            self.icons.len() - 1
        });
        self.serial += 1;
        let icon = &mut self.icons[at];
        if guid.is_some() {
            icon.guid = guid;
        }
        if s.flags & NIF_MESSAGE.0 != 0 {
            icon.callback = s.callback;
        }
        if s.flags & NIF_TIP.0 != 0 {
            icon.tip = s.tip;
        }
        if s.flags & NIF_STATE.0 != 0 && s.mask & NIS_HIDDEN.0 != 0 {
            icon.hidden = s.state & NIS_HIDDEN.0 != 0;
        }
        if s.flags & NIF_ICON.0 != 0 {
            icon.picture = picture(s.icon).map(Arc::new);
            icon.serial = self.serial;
        }
        true
    }
}

/// All that are to be seen.
pub fn icons() -> Vec<Icon> {
    state(|s| {
        // Programs that crashed do not say goodbye.
        s.icons.retain(|i| unsafe { IsWindow(Some(HWND(i.window as _))) }.as_bool());
        let own = s.own.get_or_insert_with(Own::load);
        for i in s.icons.iter_mut().filter(|i| i.name.is_empty()) {
            i.name = i.find_name();
        }
        let shown = s.icons.iter().filter(|i| !i.hidden && i.picture.is_some());
        shown.map(|i| Icon { promoted: own.beside(&i.name).unwrap_or(i.promoted), ..i.clone() }).collect()
    })
}

/// Which icons someone put beside the clock, or into the drawer. The rest are where Windows has them.
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Own {
    beside_the_clock: Vec<String>,
    in_the_drawer: Vec<String>,
}

impl Own {
    fn load() -> Self {
        let text = std::fs::read_to_string(crate::home().join("tray.toml")).unwrap_or_default();
        toml::from_str(&text).unwrap_or_default()
    }

    fn beside(&self, name: &String) -> Option<bool> {
        match self.beside_the_clock.contains(name) {
            true => Some(true),
            false => self.in_the_drawer.contains(name).then_some(false),
        }
    }

    fn put(&mut self, name: &str, beside: bool) {
        self.beside_the_clock.retain(|n| n != name);
        self.in_the_drawer.retain(|n| n != name);
        if beside { &mut self.beside_the_clock } else { &mut self.in_the_drawer }.push(name.into());
    }
}

/// Moves one beside the clock, or into the drawer, for good.
pub fn put_beside_clock(key: &str, beside: bool) {
    let text = state(|s| {
        let name = s.icons.iter().find(|i| i.key() == key).map(|i| i.name.clone()).filter(|n| !n.is_empty())?;
        let own = s.own.get_or_insert_with(Own::load);
        own.put(&name, beside);
        toml::to_string(own).ok()
    });
    if let Some(text) = text {
        let _ = std::fs::write(crate::home().join("tray.toml"), text);
    }
}

pub fn marks() -> HashMap<isize, Mark> {
    state(|s| {
        s.marks
            .retain(|&w, m| (m.state != 0 || m.badge.is_some()) && unsafe { IsWindow(Some(HWND(w as _))) }.as_bool());
        s.marks.clone()
    })
}

pub fn set_places(places: Vec<(String, RECT)>) {
    state(|s| s.places = places);
}

/// Tells the program what the mouse did, in the way its version of icons has it.
pub fn tell(key: &str, message: u32, at: POINT) {
    let Some(icon) = state(|s| s.icons.iter().find(|i| i.key() == key).cloned()) else { return };
    if icon.callback == 0 {
        return;
    }
    let hwnd = HWND(icon.window as _);
    let send = |message: u32| {
        let (w, l) = if icon.version >= 4 {
            (at.x as u16 as usize | (at.y as u16 as usize) << 16, message as isize | (icon.id as u16 as isize) << 16)
        } else {
            (icon.id as usize, message as isize)
        };
        let _ = unsafe { SendNotifyMessageW(hwnd, icon.callback, WPARAM(w), LPARAM(l)) };
    };
    if message != WM_MOUSEMOVE {
        // Its menu has to come to the front.
        let mut process = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut process));
            let _ = AllowSetForegroundWindow(process);
        }
    }
    send(message);
    if icon.version >= 3 {
        match message {
            WM_LBUTTONUP => send(NIN_SELECT),
            WM_RBUTTONUP => send(WM_CONTEXTMENU),
            _ => {}
        }
    }
}

/// Icons that were there before Turbo Walnut, out of Explorer's own toolbars.
fn read_explorer() -> Vec<Icon> {
    unsafe fn children(of: HWND, out: &mut Vec<HWND>) {
        let mut last = None;
        while let Ok(h) = unsafe { FindWindowExW(Some(of), last, None, None) } {
            let mut name = [0u16; 32];
            let n = unsafe { GetClassNameW(h, &mut name) }.max(0) as usize;
            match String::from_utf16_lossy(&name[..n]).as_str() {
                "ToolbarWindow32" => out.push(h),
                "SysPager" => unsafe { children(h, out) },
                _ => {}
            }
            last = Some(h);
        }
    }
    let mut out = Vec::new();
    unsafe {
        let shown = main_bar().and_then(|b| FindWindowExW(Some(b), None, w!("TrayNotifyWnd"), None).ok());
        let drawer = FindWindowW(w!("NotifyIconOverflowWindow"), None).ok();
        for (parent, promoted) in [(shown, true), (drawer, false)] {
            let mut bars = Vec::new();
            if let Some(p) = parent {
                children(p, &mut bars);
            }
            for bar in bars {
                read_toolbar(bar, promoted, &mut out);
            }
        }
    }
    out
}

unsafe fn read_toolbar(bar: HWND, promoted: bool, out: &mut Vec<Icon>) -> Option<()> {
    const COUNT: u32 = WM_USER + 24;
    const BUTTON: u32 = WM_USER + 23;
    const TEXT: u32 = WM_USER + 75;
    const HIDDEN: u8 = 8;
    let ask = |message: u32, w: usize, l: usize| {
        let mut answer = 0usize;
        let ok = unsafe {
            SendMessageTimeoutW(bar, message, WPARAM(w), LPARAM(l as isize), SMTO_ABORTIFHUNG, 500, Some(&mut answer))
        };
        (ok.0 != 0).then_some(answer)
    };
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(bar, Some(&mut process));
        let access = PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE;
        let explorer = OpenProcess(access, false, process).ok()?;
        const SIZE: usize = 4096;
        // The toolbar writes its answers into its own process.
        let memory = VirtualAllocEx(explorer, None, SIZE, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        if !memory.is_null() {
            let read = |from: usize, to: &mut [u8]| {
                ReadProcessMemory(explorer, from as *const c_void, to.as_mut_ptr().cast(), to.len(), None).is_ok()
            };
            for i in 0..ask(COUNT, 0, 0).unwrap_or(0).min(200) {
                let (mut button, mut data) = ([0u8; 32], [0u8; 32]);
                if ask(BUTTON, i, memory as usize).unwrap_or(0) == 0 || !read(memory as usize, &mut button) {
                    continue;
                }
                let number = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
                let long = |b: &[u8], at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap()) as usize;
                if !read(long(&button, 16), &mut data) {
                    continue;
                }
                // Only those of Windows itself, as the place is not documented.
                const GUID_AT: usize = 1092;
                const WINDOWS: [u8; 7] = [0x78, 0xe3, 0x23, 0x29, 0x42, 0x82, 0xc1];
                let mut guid = [0u8; 16];
                read(long(&button, 16) + GUID_AT, &mut guid);
                let blank = [0u8; 2];
                let _ = WriteProcessMemory(explorer, memory, blank.as_ptr().cast(), 2, None);
                ask(TEXT, number(&button, 4) as usize, memory as usize);
                let mut text = [0u8; 512];
                read(memory as usize, &mut text);
                let units: Vec<u16> =
                    text.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|&u| u != 0).collect();
                let icon = HICON(long(&data, 24) as _);
                out.push(Icon {
                    window: long(&data, 0) as isize,
                    id: number(&data, 8),
                    guid: (guid[3..10] == WINDOWS).then_some(guid),
                    callback: number(&data, 12),
                    version: number(&data, 20),
                    tip: String::from_utf16_lossy(&units),
                    hidden: button[8] & HIDDEN != 0,
                    picture: apps::picture_of(icon, 32).map(Arc::new),
                    serial: 0,
                    promoted,
                    name: String::new(),
                });
            }
            let _ = VirtualFreeEx(explorer, memory, 0, MEM_RELEASE);
        }
        let _ = CloseHandle(explorer);
    }
    Some(())
}

/// Adds what Explorer knows and we do not, and takes over its order and which ones are beside the
/// clock there. True if that
/// changed anything.
pub fn compare_with_explorer() -> bool {
    let theirs = read_explorer();
    state(|s| {
        let mut changed = false;
        let order: Vec<_> = theirs.iter().map(|t| (t.window, t.id)).collect();
        for mut t in theirs {
            match s.find(t.window, t.id, None) {
                Some(i) => {
                    changed |= s.icons[i].promoted != t.promoted;
                    s.icons[i].promoted = t.promoted;
                    s.icons[i].guid = s.icons[i].guid.or(t.guid);
                }
                None => {
                    s.serial += 1;
                    t.serial = s.serial;
                    s.icons.push(t);
                    changed = true;
                }
            }
        }
        let place = |i: &Icon| order.iter().position(|o| *o == (i.window, i.id)).unwrap_or(usize::MAX);
        if !s.icons.is_sorted_by_key(place) {
            s.icons.sort_by_key(place);
            changed = true;
        }
        changed
    })
}

/// The window programs send to, on a thread of its own: they wait for the answer.
pub struct Host {
    window: isize,
    thread: Option<JoinHandle<()>>,
}

impl Host {
    pub fn start(on_change: impl Fn() + Send + 'static) -> Option<Self> {
        *CHANGED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(on_change));
        let (sender, made) = std::sync::mpsc::channel();
        let thread = thread::spawn(move || unsafe {
            let window = make_window();
            let _ = sender.send(window.as_ref().map_or(0, |w| w.0 as isize));
            if window.is_err() {
                return;
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                DispatchMessageW(&msg);
            }
        });
        let window = made.recv().ok().filter(|&w| w != 0)?;
        Some(Self { window, thread: Some(thread) })
    }

    /// Programs take the first they find, which is the one in front.
    pub fn stay_first(&self) {
        unsafe {
            if FindWindowW(w!("Shell_TrayWnd"), None).is_ok_and(|h| h.0 as isize != self.window) {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
                let _ = SetWindowPos(HWND(self.window as _), Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            }
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = unsafe { PostMessageW(Some(HWND(self.window as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

unsafe fn make_window() -> Result<HWND> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        type Procedure = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
        let all: [(PCWSTR, Procedure); 3] = [
            (w!("Shell_TrayWnd"), procedure),
            (w!("TrayNotifyWnd"), procedure),
            (w!("TurboWalnut-band"), band_procedure),
        ];
        for (class, procedure) in all {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            });
        }
        let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let class = w!("Shell_TrayWnd");
        let window = CreateWindowExW(style, class, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)?;
        // Some look for it to tell whether there is a tray.
        let child = w!("TrayNotifyWnd");
        let none = WINDOW_EX_STYLE(0);
        let _ = CreateWindowExW(none, child, w!(""), WS_CHILD, 0, 0, 0, 0, Some(window), None, Some(instance), None);
        let class = w!("TurboWalnut-band");
        if let Ok(band) =
            CreateWindowExW(none, class, w!(""), WS_CHILD, 0, 0, 0, 0, Some(window), None, Some(instance), None)
        {
            for message in [PROGRESS, PROGRESS_STATE, BADGE] {
                let _ = ChangeWindowMessageFilterEx(band, message, MSGFLT_ALLOW, None);
            }
            let _ = SetPropW(window, BAND, Some(HANDLE(band.0)));
        }
        for message in [WM_COPYDATA, WM_COMMAND, WM_USER + 100] {
            let _ = ChangeWindowMessageFilterEx(window, message, MSGFLT_ALLOW, None);
        }
        let _ = SetWindowPos(window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        Ok(window)
    }
}

/// Where an icon is: first the left top corner, then the right bottom one.
fn place_of(data: &[u8]) -> Option<LRESULT> {
    let number = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    if number(0)? != SIGNATURE {
        return None;
    }
    let (which, window, id) = (number(4)?, number(16)? as i32 as isize, number(20)?);
    let guid: [u8; 16] = data.get(24..40)?.try_into().ok()?;
    state(|s| {
        let at = s.find(window, id, (guid != [0; 16]).then_some(guid))?;
        let key = s.icons[at].key();
        let r = s.places.iter().find(|p| p.0 == key)?.1;
        let pack = |x: i32, y: i32| LRESULT((x as u16 as u32 | (y as u16 as u32) << 16) as i32 as isize);
        Some(if which == 1 { pack(r.left, r.top) } else { pack(r.right, r.bottom) })
    })
}

extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            WM_DESTROY => {
                if GetParent(hwnd).is_err() {
                    PostQuitMessage(0);
                }
                return LRESULT(0);
            }
            WM_COPYDATA => {
                let sent = &*(lparam.0 as *const COPYDATASTRUCT);
                let bytes: &[u8] = if sent.lpData.is_null() {
                    &[]
                } else {
                    std::slice::from_raw_parts(sent.lpData.cast(), sent.cbData as usize)
                };
                if sent.dwData == WHERE
                    && let Some(place) = place_of(bytes)
                {
                    return place;
                }
                if sent.dwData == APPBAR
                    && let Some(answer) = pass_on_shared(wparam, bytes)
                {
                    return answer;
                }
                // The icon is only sure to be there until this returns.
                let seen = sent.dwData == ICON
                    && parse(bytes)
                        .is_some_and(|p| state(|s| s.take(p, |i| apps::picture_of(HICON(i as usize as _), 32))));
                let answer = pass_on(msg, wparam, lparam);
                if seen {
                    changed();
                }
                return answer.unwrap_or(LRESULT(1));
            }
            WM_COMMAND | WM_SYSCOMMAND => return pass_on(msg, wparam, lparam).unwrap_or_default(),
            m if m >= WM_USER => return pass_on(msg, wparam, lparam).unwrap_or_default(),
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

extern "system" fn band_procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            PROGRESS | PROGRESS_STATE | BADGE => {
                state(|s| {
                    s.mark(msg, wparam.0 as isize, lparam.0, |i| {
                        if i == 0 { None } else { apps::picture_of(HICON(i as _), 32) }
                    })
                });
                // Explorer's has it too then, for when it is back.
                if let Some(band) = main_bar().map(|b| HWND(GetPropW(b, BAND).0)).filter(|b| !b.is_invalid()) {
                    let flags = SMTO_ABORTIFHUNG;
                    SendMessageTimeoutW(band, msg, wparam, lparam, flags, 1000, None);
                }
                changed();
                LRESULT(1)
            }
            // The others come with memory only Explorer could read, for things a panel does not have.
            m if (WM_USER..0x8000).contains(&m) => LRESULT(1),
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// SHAppBarMessage. Its answer goes into memory the program shares with the process of the window
/// it found, which is this one. Explorer gets a copy that it can read, and the answer goes back.
unsafe fn pass_on_shared(wparam: WPARAM, data: &[u8]) -> Option<LRESULT> {
    /// APPBARDATA with handles of 32 bits, the message, the memory and the process.
    const SIZE: usize = 64;
    const MEMORY: usize = 48;
    const SENDER: usize = 56;
    const ANSWER: usize = 40;
    if data.len() != SIZE {
        return None;
    }
    let number = |at: usize| u64::from_le_bytes(data[at..at + 8].try_into().unwrap());
    let memory = number(MEMORY);
    // Between processes it is an atom. Within one it is an address, and only our own are any good.
    let ours_too = number(SENDER) as u32 == std::process::id();
    if !(0xC000..=0xFFFF).contains(&memory) && (memory == 0 || !ours_too) {
        return None;
    }
    let theirs = HANDLE(memory as usize as _);
    unsafe {
        let bar = main_bar()?;
        let mut explorer = 0;
        GetWindowThreadProcessId(bar, Some(&mut explorer));
        let ours = std::process::id();
        let from = SHLockShared(theirs, ours);
        if from.is_null() {
            return None;
        }
        let copy = SHAllocShared(Some(from), ANSWER as u32, explorer);
        let mut answer = None;
        if !copy.is_invalid() {
            let mut data = data.to_vec();
            data[MEMORY..MEMORY + 8].copy_from_slice(&(copy.0 as usize as u64).to_le_bytes());
            let sent = COPYDATASTRUCT { dwData: APPBAR, cbData: data.len() as u32, lpData: data.as_mut_ptr().cast() };
            answer = pass_on(WM_COPYDATA, wparam, LPARAM(&sent as *const _ as isize));
            let result = SHLockShared(copy, explorer);
            if !result.is_null() {
                std::ptr::copy_nonoverlapping(result as *const u8, from as *mut u8, ANSWER);
                let _ = SHUnlockShared(result);
            }
            let _ = SHFreeShared(copy, explorer);
        }
        let _ = SHUnlockShared(from);
        answer
    }
}

unsafe fn pass_on(msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let mut answer = 0usize;
    let sent =
        unsafe { SendMessageTimeoutW(main_bar()?, msg, wparam, lparam, SMTO_ABORTIFHUNG, 3000, Some(&mut answer)) };
    (sent.0 != 0).then_some(LRESULT(answer as isize))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(message: NOTIFY_ICON_MESSAGE, flags: NOTIFY_ICON_DATA_FLAGS, tip: &str) -> Sent {
        let mut data = vec![0u8; 8 + 956];
        let mut put = |at: usize, v: u32| data[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0, SIGNATURE);
        put(4, message.0);
        put(8, 956);
        put(12, 77);
        put(16, 5);
        put(20, flags.0);
        put(24, 0x401);
        put(28, 9);
        put(8 + 280, NIS_HIDDEN.0);
        put(8 + 284, NIS_HIDDEN.0);
        put(8 + 800, 4);
        for (i, u) in tip.encode_utf16().enumerate() {
            data[32 + i * 2..34 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        parse(&data).unwrap()
    }

    fn picture(_: u32) -> Option<Picture> {
        Some(Picture { width: 1, height: 1, pixels: vec![0; 4] })
    }

    #[test]
    fn own_places_of_icons_are_kept() {
        let mut own = Own::default();
        let (a, b) = ("a.exe:1".to_string(), "b.exe:1".to_string());
        own.put(&a, true);
        own.put(&b, false);
        assert_eq!((own.beside(&a), own.beside(&b), own.beside(&"c".into())), (Some(true), Some(false), None));
        own.put(&a, false);
        let again: Own = toml::from_str(&toml::to_string(&own).unwrap()).unwrap();
        assert_eq!((again.beside(&a), again.beside_the_clock.len(), again.in_the_drawer.len()), (Some(false), 0, 2));
    }

    #[test]
    fn icons_come_change_and_go() {
        let mut s = State::default();
        let all = NIF_ICON | NIF_TIP | NIF_MESSAGE;
        assert!(!s.take(sent(NIM_MODIFY, all, "early"), picture));
        assert!(s.take(sent(NIM_ADD, all, "Hé"), picture));
        assert!(!s.take(sent(NIM_SETVERSION, NIF_TIP, ""), picture));
        let i = s.icons[0].clone();
        assert_eq!((i.window, i.id, i.callback, i.version, &*i.tip, i.hidden), (77, 5, 0x401, 4, "Hé", false));
        // Only what the flags name changes.
        assert!(s.take(sent(NIM_MODIFY, NIF_STATE, "not this"), picture));
        assert_eq!((&*s.icons[0].tip, s.icons[0].hidden, s.icons[0].serial), ("Hé", true, i.serial));
        assert!(s.take(sent(NIM_ADD, NIF_TIP, "again"), picture));
        assert_eq!(s.icons.len(), 1);
        assert!(s.take(sent(NIM_DELETE, all, ""), picture) && s.icons.is_empty());
    }

    #[test]
    fn progress_and_badges() {
        let mut s = State::default();
        let none = |_| None;
        s.mark(PROGRESS, 7, 32767, none);
        assert!((s.marks[&7].progress - 0.5).abs() < 0.001 && s.marks[&7].state == 2);
        s.mark(PROGRESS_STATE, 7, 4, none);
        s.mark(PROGRESS, 7, 65534, none);
        assert_eq!((s.marks[&7].progress, s.marks[&7].state), (1.0, 4));
        s.mark(BADGE, 7, 1, |_| picture(1));
        assert!(s.marks[&7].badge.is_some());
        s.mark(BADGE, 7, 0, none);
        assert!(s.marks[&7].badge.is_none());
    }

    #[test]
    fn nonsense_is_left_out() {
        assert!(parse(&[]).is_none() && parse(&[1; 2000]).is_none());
        assert!(parse(&SIGNATURE.to_le_bytes()).is_none());
        assert!(place_of(&[0; 10]).is_none());
    }
}
