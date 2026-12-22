//! The window, its keys and mouse, and what happens when something is picked.

use std::cell::RefCell;
use std::collections::HashSet;
use std::error::Error;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::{CF_UNICODETEXT, OleInitialize};
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOLDERID_Downloads, FileOpenDialog,
    IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SHFILEOPSTRUCTW, SHFileOperationW, SIGDN_FILESYSPATH,
    ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::apps::{self, App, Picture};
use crate::audio::{Audio, BANDS};
use crate::calendar::Month;
use crate::flyout::{About, Act, Flyout};
use crate::folder::{self, Folder};
use crate::light::{self, Light};
use crate::line::{Did, Line};
use crate::media::{Button, Media, Player};
use crate::paint::{Now, Painter, Task, View, separators, under};
use crate::panel::{self, Hides, Panels};
use crate::results::{self, Action, Command, Item, Memory};
use crate::shape::Shape;
use crate::side::{Edge, pack};
use crate::skin::{self, Kind, Skin};
use crate::tweak::{self, Tweak, Tweaks};
use crate::widget::{Runner, Widget};
use crate::{Config, Place, home, now};
use crate::{bluetooth, desktops, glass, issai, network, running, settings, sound, takeover, tray, update, winkey};

const CLASS: PCWSTR = w!("TurboWalnut");
/// Of WM_COPYDATA: pin something. One more is to unpin it.
const PIN: usize = 0x7768_6970;
/// The same: use a skin that was just added.
const USE_SKIN: usize = PIN + 2;
const SHOW_SETTINGS: usize = PIN + 3;
const WM_EVENT: u32 = WM_APP + 1;
const WM_SHOW: u32 = WM_APP + 2;
/// Answers with 1 once everything is there.
pub const WM_READY: u32 = WM_APP + 3;
const HOTKEY: i32 = 1;
/// One more is with Shift.
const NUMBERS: i32 = 3;
pub const WM_MOUSELEAVE: u32 = 0x02A3;
const TIMER: usize = 1;
const PANEL_TIMER: usize = 2;
/// Whether it starts again once it has ended.
static AGAIN: AtomicBool = AtomicBool::new(false);
const WATCH_TIMER: usize = 3;
const SLIDE_TIMER: usize = 4;
const SKIN_TIMER: usize = 5;
/// What a button for all programs types.
const ALL: &str = "all programs";
/// Runs while something in the menu lights up or fades.
const FADE_TIMER: usize = 6;
/// How long a skin has to be selected until it is tried on.
const TRY_AFTER: u32 = 70;
/// Between two pictures, in milliseconds: with a visualizer, and without.
const FAST: u32 = 33;
const SLOW: u32 = 500;
const ICON: i32 = 48;
/// More than anybody types.
const MOST_LETTERS: usize = 200;
/// Shorter texts match too many files to be of use.
const FILES_FROM: usize = 3;

type Outcome<T> = std::result::Result<T, Box<dyn Error>>;

enum Event {
    Apps(Vec<App>),
    Files(u64, Vec<Item>),
    Icon(String, Option<Picture>),
    /// Something about the icons beside the clock.
    Tray,
    Sound(sound::Sound),
    Network(network::Network),
    /// And when it was asked for.
    Lights(Vec<Light>, Instant),
    /// The place of a command of the user, and what it said.
    Widget(usize, String),
    /// What is in a folder, the panel and what it was opened from. Or else it is opened itself.
    Folder(Folder, usize, panel::Hit, u64),
    /// The jump list of an app, whether that is late, and its button.
    Jumps(crate::jumps::Lists, bool, panel::Offer, u64),
    /// All that plays.
    Media(Vec<Media>),
    /// The programs that can be heard.
    Sounds(Vec<sound::Program>),
    /// A newer Turbo Walnut was downloaded. If it was asked for, it is installed at once.
    Update(update::Installer, Vec<String>, bool),
    /// An answer for who asked for updates.
    Tell(String),
}

/// The channel, and a nudge for the window to look at it.
#[derive(Clone)]
struct Post(Sender<Event>, isize);

impl Post {
    fn send(&self, event: Event) {
        if self.0.send(event).is_ok() {
            let _ = unsafe { PostMessageW(Some(HWND(self.1 as _)), WM_EVENT, WPARAM(0), LPARAM(0)) };
        }
    }
}

pub struct Menu {
    pub config: Config,
    /// What was changed about skins.
    pub tweaks: Tweaks,
    pub skin: Skin,
    pub of_bar: bool,
    skin_version: Option<(PathBuf, SystemTime)>,
    /// The one that is shown, which is another one than in the settings while it is only tried on.
    worn: String,
    /// Since the panels were made.
    skin_changed: bool,
    changes: u32,
    painter: Painter,
    apps: Vec<App>,
    memory: Memory,
    line: Line,
    /// The mouse selects.
    selecting: bool,
    /// Results up to here do not depend on files.
    own: usize,
    items: Vec<Item>,
    selected: usize,
    scroll: usize,
    mouse: Option<(f32, f32)>,
    levels: [f32; BANDS],
    peaks: [f32; BANDS],
    note: String,
    /// All programs are listed, and which of their folders are open.
    all: bool,
    open_groups: HashSet<String>,
    /// Asked about already.
    sure: Option<Action>,
    /// Counts the texts, to tell late answers.
    turn: u64,
}

impl Menu {
    fn new(config: Config) -> Outcome<Self> {
        let (tweaks, shape) = (tweak::load(), config.shape());
        let own = tweaks.get(&config.skin).cloned().unwrap_or_default();
        let (skin, note) = match skin::load_as(&config.skin, &own, &shape) {
            Ok(s) => (s, String::new()),
            Err(e) => (skin::load_as(skin::DEFAULT, &Tweak::default(), &shape)?, e),
        };
        Ok(Self {
            tweaks,
            skin_version: skin::version(&config.skin),
            worn: config.skin.clone(),
            skin_changed: false,
            of_bar: false,
            changes: 0,
            config,
            skin,
            painter: Painter::new()?,
            apps: vec![],
            memory: Memory::load(),
            line: Line::default(),
            selecting: false,
            own: 0,
            items: vec![],
            selected: 0,
            scroll: 0,
            mouse: None,
            levels: [0.0; BANDS],
            peaks: [0.0; BANDS],
            note,
            all: false,
            open_groups: HashSet::new(),
            sure: None,
            turn: 0,
        })
    }

    fn typed(&self) -> String {
        self.line.text()
    }

    /// The text is another one: everything starts over.
    fn search(&mut self) {
        self.turn += 1;
        self.items = self.found();
        self.leave_out();
        self.skin.list_all(self.lists_all());
        self.own = self.items.len();
        (self.selected, self.scroll, self.sure) = (0, 0, None);
        self.own_skin_first();
    }

    fn found(&self) -> Vec<Item> {
        if self.lists_all() {
            return results::programs(&self.apps, &self.open_groups);
        }
        results::find(&self.typed(), &self.apps, &self.memory, now())
    }

    /// By its button, or as somebody typed it.
    fn lists_all(&self) -> bool {
        let text = self.typed();
        self.all && text.is_empty() || text.trim().eq_ignore_ascii_case(ALL)
    }

    fn list_all(&mut self, on: bool) {
        self.line.clear();
        self.open_groups.clear();
        self.all = on;
        self.changed();
    }

    /// Opens a folder of apps, or closes it. What is above it stays where it is.
    fn toggle_group(&mut self, at: usize, open: Option<bool>) -> bool {
        let Some(Action::Group(path)) = self.items.get(at).map(|i| i.action.clone()) else { return false };
        let is = self.open_groups.contains(&path);
        if open == Some(is) {
            return true;
        }
        if is {
            self.open_groups.remove(&path);
        } else {
            self.open_groups.insert(path);
        }
        self.items = self.found();
        self.own = self.items.len();
        self.select(at as isize);
        self.scroll = self.scroll.min(self.items.len().saturating_sub(self.skin.list().rows()));
        true
    }

    /// What the settings do not want to be found.
    fn leave_out(&mut self) {
        if !self.config.pages {
            self.items.retain(|i| !matches!(i.action, Action::Page(_)));
        }
    }

    /// Files go below the rest, so nothing that is there moves, and the selection stays.
    fn add_files(&mut self, mut files: Vec<Item>) {
        self.memory.sort(&self.typed(), &mut files, now());
        self.items.truncate(self.own);
        self.items.extend(files);
        self.selected = self.selected.min(self.items.len().saturating_sub(1));
    }

    /// Apps were read again, while the menu may be open: stay on what is selected.
    fn set_apps(&mut self, apps: Vec<App>) {
        self.apps = apps;
        let files = self.items.split_off(self.own.min(self.items.len()));
        let before = self.items.get(self.selected).map(|i| i.action.clone());
        self.items = self.found();
        self.leave_out();
        self.own = self.items.len();
        self.items.extend(files);
        let same = before.and_then(|b| self.items.iter().position(|i| i.action == b));
        self.selected = same.unwrap_or(0);
        self.own_skin_first();
        self.reveal();
    }

    /// So that a look at the skins begins with the one there is.
    fn own_skin_first(&mut self) {
        let is = |i: &Item, id: Option<&str>| matches!(&i.action, Action::Skin(s) if id.is_none_or(|id| s == id));
        let first = self.items.iter().position(|i| is(i, None));
        let own = self.items.iter().position(|i| is(i, Some(&self.config.skin)));
        let (Some(first), Some(own)) = (first, own) else { return };
        let selected = self.items.get(self.selected).map(|i| i.action.clone());
        self.items.iter_mut().filter(|i| is(i, None)).for_each(|i| i.about = "Skin".into());
        self.items[own].about = "In use".into();
        self.items[first..=own].rotate_right(1);
        // Not where a new search begins.
        if self.selected > 0 {
            self.selected = self.items.iter().position(|i| Some(&i.action) == selected.as_ref()).unwrap_or(0);
        }
    }

    /// The skin to be seen right now: the one that is selected, or else the one in the settings.
    fn wanted_skin(&self) -> &str {
        match self.items.get(self.selected).map(|i| &i.action) {
            Some(Action::Skin(id)) => id,
            _ => &self.config.skin,
        }
    }

    fn select(&mut self, to: isize) {
        let last = self.items.len().saturating_sub(1) as isize;
        self.selected = to.clamp(0, last) as usize;
        self.sure = None;
        self.note.clear();
        self.reveal();
    }

    fn reveal(&mut self) {
        let rows = self.skin.list().rows();
        self.scroll = self.scroll.clamp((self.selected + 1).saturating_sub(rows), self.selected);
    }

    fn set_skin(&mut self, id: &str) {
        self.wear(id);
        if self.worn == id {
            self.config.skin = id.into();
        }
    }

    /// The skin that is seen, and how many were before it.
    pub fn worn(&self) -> (String, u32) {
        (self.worn.clone(), self.changes)
    }

    /// What changes to colors are for: the skin, or the bar while that is customized.
    pub fn tweaked(&self) -> String {
        if self.of_bar { bar_key(&self.config.top_bar) } else { self.config.skin.clone() }
    }

    pub fn tweak_of(&self, id: &str) -> Tweak {
        self.tweaks.get(id).cloned().unwrap_or_default()
    }

    /// Shows a skin, without a change to the settings.
    fn wear(&mut self, id: &str) {
        match skin::load_as(id, &self.tweak_of(id), &self.config.shape()) {
            Ok(s) => {
                self.skin_version = skin::version(id);
                self.worn = id.into();
                self.skin = s;
                self.skin_changed = true;
                self.changes += 1;
                self.painter.skin_changed();
                self.skin.list_all(self.lists_all());
                self.note.clear();
                self.reveal();
            }
            // Someone is in the middle of editing it. The one before stays.
            Err(e) => self.note = e.lines().next().unwrap_or_default().into(),
        }
    }

    fn reload_skin(&mut self) {
        let version = skin::version(&self.worn);
        if version != self.skin_version {
            self.skin_version = version;
            self.wear(&self.worn.clone());
        }
    }

    fn next_skin(&mut self) {
        let all = skin::all();
        let at = all.iter().position(|s| *s == self.config.skin).map_or(0, |i| i + 1);
        self.set_skin(&all[at % all.len()].clone());
    }

    /// Results on screen whose icons are not there yet.
    fn missing(&self) -> Vec<String> {
        let shown = self.items.iter().skip(self.scroll).take(self.skin.list().rows() + 2);
        let places = self.skin.places().map(|p| format!("place:{p}"));
        shown.filter_map(Item::icon).chain(places).filter(|i| !self.painter.has_icon(i)).collect()
    }

    fn paint(&mut self, scale: f32) -> Outcome<()> {
        let [w, h] = self.skin.size.map(|s| (s * scale).round() as i32);
        self.painter.resize(w, h)?;
        let text = self.typed();
        let (from, to) = self.line.marked();
        let view = View {
            caret: self.line.units(self.line.caret),
            marked: (self.line.units(from), self.line.units(to)),
            text: &text,
            items: &self.items,
            selected: self.selected,
            scroll: self.scroll,
            mouse: self.mouse,
            levels: self.levels,
            peaks: self.peaks,
            now: clock(),
            note: &self.note,
            place: self.mouse.and_then(|(x, y)| {
                let on = self.skin.elements.iter().rev().find(|e| !e.action.is_empty() && e.contains(x, y))?;
                on.action.strip_prefix("open:")
            }),
            all: self.lists_all(),
            ..Default::default()
        };
        Ok(self.painter.paint(&self.skin, &self.skin.elements, &view, scale)?)
    }

    fn put(&mut self, text: &str) {
        self.line.put(text, MOST_LETTERS);
        self.changed();
    }

    /// Something else is typed now.
    fn changed(&mut self) {
        self.note.clear();
        self.search();
    }

    /// Where in the text the mouse is.
    fn letter_at(&self, x: f32) -> usize {
        let Some(e) = self.skin.elements.iter().find(|e| e.kind == Kind::Search) else { return 0 };
        let caret = self.line.units(self.line.caret);
        self.line.letter(self.painter.text_at(&self.skin, e, &self.typed(), caret, x).unwrap_or(0))
    }
}

/// How clocks are to look: 1 for 24 hours, 2 for twelve, and 4 for seconds.
static CLOCK: AtomicU8 = AtomicU8::new(0);

pub fn set_clock(config: &Config) {
    CLOCK.store(config.twelve_hours.map_or(0, |t| 1 + t as u8) | (config.seconds as u8) << 2, Ordering::Relaxed);
}

pub fn clock() -> Now {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let t = unsafe { GetLocalTime() };
    let style = CLOCK.load(Ordering::Relaxed);
    Now {
        hour: t.wHour,
        minute: t.wMinute,
        second: (style & 4 != 0).then_some(t.wSecond),
        twelve: (style & 3 != 0).then_some(style & 3 == 2),
        day: t.wDay,
        weekday: DAYS[t.wDayOfWeek as usize % 7],
        month: MONTHS[(t.wMonth as usize + 11) % 12],
    }
}

pub struct Window {
    hwnd: HWND,
    /// The screen the menu is on.
    monitor: HMONITOR,
    /// The skin that is tried on in a moment.
    trying: String,
    pub menu: Menu,
    pub panels: Panels,
    /// While the taskbar is put away: what programs send their icons to, and whether the taskbar
    /// hid itself before.
    host: Option<tray::Host>,
    player: Option<Player>,
    widgets: Option<Runner>,
    /// What was read last, as screens take longer than sounds.
    sound: Option<sound::Sound>,
    lights: Vec<Light>,
    /// Whether screens are asked right now, and when a slider of one was moved last.
    asking_lights: bool,
    turned: Option<Instant>,
    /// Whether sounds and networks are read right now, and whether to do it once more after that.
    reading: [bool; 2],
    read_again: bool,
    /// Counts what was opened, as a folder may answer when something else is open already.
    opened: u64,
    /// The month the calendar shows, from the current one.
    month: i32,
    hid_itself: Option<bool>,
    /// What the bar at the top was made of.
    bar_of: Option<BarOf>,
    /// Icons changed since they were compared with Explorer's.
    tray_changed: bool,
    /// Explorer's taskbar, and for how many seconds more its icons are looked at. When it starts,
    /// some are sent before there is anyone else to send them to.
    bar: Option<HWND>,
    /// The last one there was.
    last_bar: Option<HWND>,
    settling: u32,
    /// What Windows sends when windows come, go or want attention.
    shell_hook: u32,
    audio: Audio,
    events: Receiver<Event>,
    icons: Sender<String>,
    asked: HashSet<String>,
    /// How many skins were worn when all painters were made.
    renewed: u32,
    files: Sender<(u64, String)>,
    post: Post,
    scale: f32,
    visible: bool,
    /// Whether the timers that watch and slide the panels run.
    running: [bool; 2],
    /// What was in front before the menu.
    before: HWND,
    ticks: u32,
    /// A newer Turbo Walnut, and what is new in it until that was shown.
    newer: Option<update::Installer>,
    news: Option<Vec<String>>,
}

/// Its id, the version of its file, and what was changed about it.
type BarOf = (String, Option<(PathBuf, SystemTime)>, Tweak);

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

/// Calls into Windows can lead back here while the window is in use; those messages are skipped.
pub fn with<T>(f: impl FnOnce(&mut Window) -> T) -> Option<T> {
    WINDOW.with(|w| w.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn complain(text: &str) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Turbo Walnut"), MB_ICONERROR) };
}

pub fn run(show: bool) -> Outcome<()> {
    run_with(show, false)
}

fn run_with(show: bool, with_settings: bool) -> Outcome<()> {
    // To try what happens when a new version does not start.
    if cfg!(debug_assertions) && std::env::var_os("WALNUT_BROKEN").is_some() {
        return Ok(());
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // Only one at a time, also of two that start in the same moment. Held until the process ends.
        let only = CreateMutexW(None, false, w!(r"Local\TurboWalnut"))?;
        while WaitForSingleObject(only, 50) == WAIT_TIMEOUT {
            // Started again: the one that runs already is shown.
            if let Ok(other) = FindWindowW(CLASS, None) {
                let mut process = 0;
                GetWindowThreadProcessId(other, Some(&mut process));
                let _ = AllowSetForegroundWindow(process);
                PostMessageW(Some(other), WM_SHOW, WPARAM(0), LPARAM(0))?;
                return Ok(());
            }
        }
        // Also for what is dragged from other programs.
        OleInitialize(None)?;
        std::fs::create_dir_all(home().join("skins"))?;
        // Not one that is being worked on.
        if !cfg!(debug_assertions) {
            let _ = issai::offer_to_pin();
        }
        let mut config = Config::load();
        set_clock(&config);
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class);
        panel::register()?;
        let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let hwnd =
            CreateWindowExW(style, CLASS, w!("Turbo Walnut"), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance), None)?;
        let (keys, key) = hotkey(&config.hotkey).ok_or_else(|| format!("{:?} is not a hotkey", config.hotkey))?;
        RegisterHotKey(Some(hwnd), HOTKEY, keys | MOD_NOREPEAT, key.0 as u32).map_err(|_| {
            format!(
                "The shortcut {} is already used by another program. Choose a different one in {}",
                config.hotkey,
                home().join("config.toml").display()
            )
        })?;
        let _ = config.save();
        if let Some(mistake) = config.mistake.clone() {
            let path = home().join("config.toml");
            thread::spawn(move || {
                let what =
                    "Default settings are used, and changes are not saved, until you fix it and restart Turbo Walnut.";
                complain(&format!("There is an error in {}.\n{what}\n\n{mistake}", path.display()));
            });
        }
        // Without it the other hotkey still works.
        let _ = RegisterHotKey(Some(hwnd), HOTKEY + 1, MOD_WIN | MOD_NOREPEAT, winkey::SIGNAL.0 as u32);
        let number = winkey::NUMBER.0 as u32;
        let _ = RegisterHotKey(Some(hwnd), NUMBERS, MOD_WIN | MOD_NOREPEAT, number);
        let _ = RegisterHotKey(Some(hwnd), NUMBERS + 1, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, number);
        winkey::set(config.windows_key);
        winkey::start();

        let (sender, events) = channel();
        let post = Post(sender, hwnd.0 as isize);
        let window = Window {
            hwnd,
            monitor: HMONITOR::default(),
            trying: String::new(),
            panels: Panels::of_size(config.taskbar_scale),
            menu: Menu::new(config)?,
            host: None,
            player: None,
            month: 0,
            hid_itself: None,
            bar_of: None,
            tray_changed: false,
            bar: None,
            last_bar: None,
            settling: 0,
            shell_hook: RegisterWindowMessageW(w!("SHELLHOOK")),
            audio: Audio::new(),
            events,
            icons: icon_reader(post.clone()),
            asked: HashSet::new(),
            renewed: 0,
            files: file_finder(post.clone()),
            post,
            scale: 1.0,
            visible: false,
            running: [false; 2],
            before: HWND::default(),
            ticks: 0,
            newer: None,
            news: None,
            widgets: None,
            sound: None,
            lights: vec![],
            asking_lights: false,
            turned: None,
            reading: [false; 2],
            read_again: false,
            opened: 0,
        };
        window.read_apps();
        look_for_updates(window.post.clone());
        WINDOW.with(|w| *w.borrow_mut() = Some(window));
        let _ = RegisterShellHookWindow(hwnd);
        let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        SetTimer(Some(hwnd), PANEL_TIMER, 1000, None);
        with(Window::build_panels);
        if show {
            PostMessageW(Some(hwnd), WM_SHOW, WPARAM(0), LPARAM(0))?;
        }
        if with_settings {
            settings::open(None);
        }
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        with(Window::give_back);
        let _ = DestroyWindow(hwnd);
        if AGAIN.load(Ordering::Relaxed) {
            // It waits until this one is gone.
            std::process::Command::new(std::env::current_exe()?).spawn()?;
        }
        Ok(())
    }
}

/// Draws the menu into a file, with the apps of this computer and a made up sound.
pub fn shot(skin: &str, text: &str, file: &Path) -> Outcome<()> {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    skin::load(skin)?;
    let mut menu = Menu::new(Config { skin: skin.into(), ..Config::default() })?;
    menu.apps = apps::list();
    menu.put(text);
    if menu.line.text.len() >= FILES_FROM {
        menu.add_files(results::files(text, &mut issai::Issai::default()));
    }
    for of in menu.missing() {
        let icon = apps::icon(&of, ICON);
        menu.painter.add_icon(of, icon);
    }
    menu.levels = std::array::from_fn(|i| {
        let i = i as f32;
        ((1.0 - i / 80.0) * (0.55 + 0.45 * (i * 0.7).sin() * (i * 0.23).cos())).clamp(0.05, 1.0)
    });
    menu.peaks = menu.levels.map(|l| (l + 0.08).min(1.0));
    menu.paint(2.0)?;
    write_png(&menu.painter, file)
}

/// The same for the panel, with made up windows.
pub fn shot_panel(skin: &str, file: &Path, edge: Edge) -> Outcome<()> {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    // To see what skins look like without some of their parts, or with "joined", "names" or "icons".
    let hide = std::env::var("WALNUT_HIDE").ok().filter(|_| cfg!(debug_assertions)).unwrap_or_default();
    let has = |what| hide.split(',').any(|h| h == what);
    let shape = Shape {
        hide: hide.split(',').map(str::to_string).collect(),
        joined: has("joined").then_some(true),
        titles: has("names").then_some(true).or(has("icons").then_some(false)),
        ..Shape::default()
    };
    let bar = skin.strip_prefix("bar:").map(|id| skin::load_bar(id, &Tweak::default())).transpose()?;
    let skin = bar.map_or_else(|| skin::load_as(skin, &Tweak::default(), &shape), Ok)?;
    let panel = skin.panel.as_ref().ok_or("this skin has no panel")?;
    let mut painter = Painter::new()?;
    let mut pinned: Vec<String> = apps::pinned_files().iter().map(|f| f.to_string_lossy().into_owned()).collect();
    if has("apart") {
        pinned.insert(pinned.len().min(2), crate::pins::SEPARATOR.into());
    }
    for of in &pinned {
        painter.add_icon(of.clone(), apps::icon(of, ICON));
    }
    let task = |n: usize, title: &str| Task {
        window: n as isize,
        title: title.into(),
        icon: pinned.get(n).cloned().unwrap_or_default(),
        active: n == 0,
        minimized: n == 1,
        flashing: n == 2,
        progress: (n == 3).then_some((0.6, 2)),
        badge: None,
        count: if n == 0 { 3 } else { 1 },
    };
    let tasks = [task(0, "Active window"), task(1, "Minimized"), task(2, "Look at me"), task(3, "A window")];
    let tray: Vec<String> = pinned.iter().cycle().take(9).cloned().collect();
    let language = "EN";
    let busy: Vec<f32> = (0..60).map(|i| 0.35 + 0.3 * (i as f32 * 0.31).sin() * (i as f32 * 0.17).cos()).collect();
    let media =
        Media { title: "A song".into(), artist: "Somebody".into(), playing: true, after: true, ..Default::default() };
    let view = View {
        now: clock(),
        pinned: &pinned,
        tray: &tray,
        language,
        busy: &busy,
        memory: 0.55,
        media: Some(&media),
        window: "Letter to Santa - Notes",
        app: "Notes",
        ..Default::default()
    };
    let scale = 2.0;
    let long = if panel.size[0] > 0.0 { panel.size[0] } else { 1280.0 };
    let size = if edge.is_side() { [panel.thick(edge), 1000.0] } else { [long, panel.size[1]] };
    painter.resize((size[0] * scale) as i32, (size[1] * scale) as i32)?;
    let pins = separators(&pinned);
    let mut elements =
        if skin.is_bar() { panel.laid_out(size[0], true) } else { panel.arranged(edge, size, true, &pins) };
    let joined = panel::joined(&elements);
    let (open, tasks) = if joined { (tasks.map(Some).to_vec(), &[][..]) } else { (vec![], &tasks[..]) };
    pack(&mut elements, edge, &pins, tray.len());
    painter.paint(&skin, &elements, &View { open: &open, tasks, ..view }, scale)?;
    write_png(&painter, file)
}

/// The calendar and the volume, as they open over the panel.
pub fn shot_popups(skin: &str, file: &Path) -> Outcome<()> {
    let skin = match skin.strip_prefix("bar:") {
        Some(id) => skin::load_bar(id, &Tweak::default())?,
        None => skin::load(skin)?,
    };
    let style = &skin.panel.as_ref().ok_or("this skin has no panel")?.popup;
    let program = |file: &str, level, muted| sound::Program { file: file.into(), level, muted };
    let device = |name: &str, used| sound::Device { id: name.into(), name: name.into(), used };
    let sound = sound::Sound {
        level: 0.6,
        muted: false,
        devices: vec![device("Speakers", true), device("Headphones", false)],
        programs: vec![program("Music.exe", 0.8, false), program("Game.exe", 0.3, true)],
    };
    let lights = [Light { id: 0, name: "Brightness".into(), level: 0.7 }];
    let all = [Flyout::of_month(Month::from_now(0)), Flyout::of_sound(&sound, &[], &lights)];
    const GAP: f32 = 12.0;
    let (mut elements, mut left, mut high) = (Vec::new(), 0.0, 0.0f32);
    for f in all {
        let [w, h] = f.size();
        let frame = skin::Element { kind: Kind::Shape, rect: [0.0, 0.0, w, h], hover: None, ..style.clone() };
        for mut e in [frame].into_iter().chain(f.elements(style)) {
            e.rect[0] += left;
            elements.push(e);
        }
        (left, high) = (left + w + GAP, high.max(h));
    }
    let scale = 2.0;
    let mut painter = Painter::new()?;
    painter.resize(((left - GAP) * scale) as i32, (high * scale) as i32)?;
    // The mouse is on a device.
    let view = View { mouse: Some((400.0, 180.0)), ..Default::default() };
    painter.paint(&skin, &elements, &view, scale)?;
    write_png(&painter, file)
}

pub fn write_png(painter: &Painter, file: &Path) -> Outcome<()> {
    let out = std::io::BufWriter::new(std::fs::File::create(file)?);
    Ok(crate::paint::encode_png(painter.pixels(), painter.width as u32, painter.height as u32, out)?)
}

/// "ctrl+alt+space", "win+f1", "alt+`".
fn hotkey(text: &str) -> Option<(HOT_KEY_MODIFIERS, VIRTUAL_KEY)> {
    let mut keys = HOT_KEY_MODIFIERS(0);
    let mut key = None;
    for part in text.split('+').map(|p| p.trim().to_lowercase()) {
        match &*part {
            "ctrl" => keys |= MOD_CONTROL,
            "alt" => keys |= MOD_ALT,
            "shift" => keys |= MOD_SHIFT,
            "win" => keys |= MOD_WIN,
            "space" => key = Some(VK_SPACE),
            "`" => key = Some(VK_OEM_3),
            p if p.len() == 1 && p.as_bytes()[0].is_ascii_alphanumeric() => {
                key = Some(VIRTUAL_KEY(p.as_bytes()[0].to_ascii_uppercase() as u16))
            }
            p => {
                let n: u16 = p.strip_prefix('f')?.parse().ok().filter(|n| (1..=24).contains(n))?;
                key = Some(VIRTUAL_KEY(VK_F1.0 + n - 1));
            }
        }
    }
    // A key alone could not be typed anymore.
    key.filter(|_| keys.0 != 0).map(|k| (keys, k))
}

fn icon_reader(post: Post) -> Sender<String> {
    let (sender, wanted) = channel::<String>();
    thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        for of in wanted {
            let icon = match of.split_once(':') {
                Some(("window", _)) => panel::window_icon(&of),
                Some(("place", name)) => picture_of_place(name),
                Some(("in", place)) => place.rsplit_once(',').and_then(|(file, number)| {
                    apps::icon_in(&HSTRING::from(file), number.parse().ok()?, ICON).or_else(|| apps::icon(file, ICON))
                }),
                _ => apps::icon(&of, ICON),
            };
            post.send(Event::Icon(of, icon));
        }
    });
    sender
}

fn file_finder(post: Post) -> Sender<(u64, String)> {
    let (sender, wanted) = channel::<(u64, String)>();
    thread::spawn(move || {
        let mut issai = issai::Issai::default();
        // Takes a moment the first time.
        issai::takes_text();
        while let Ok(mut last) = wanted.recv() {
            // Only the last of what is typed quickly.
            while let Ok(newer) = wanted.recv_timeout(issai.patience()) {
                last = newer;
            }
            post.send(Event::Files(last.0, results::files(&last.1, &mut issai)));
        }
    });
    sender
}

/// A while after the start, and then once a day.
fn look_for_updates(post: Post) {
    // For tests.
    let first = if cfg!(debug_assertions) && std::env::var_os("WALNUT_RELEASES").is_some() { 8 } else { 90 };
    if cfg!(debug_assertions) && first == 90 {
        return;
    }
    thread::spawn(move || {
        update::clean();
        thread::sleep(Duration::from_secs(first));
        loop {
            if Config::load().updates
                && let Ok(Some(release)) = update::check()
                && let Ok(installer) = update::download(&release)
            {
                // It stays until it is installed.
                return post.send(Event::Update(installer, release.summary(4), false));
            }
            thread::sleep(Duration::from_secs(24 * 3600));
        }
    });
}

/// Because someone asked for it.
fn update_now(post: Post) {
    thread::spawn(move || {
        let found = update::check().and_then(|r| r.map(|r| update::download(&r).map(|i| (i, r))).transpose());
        post.send(match found {
            Ok(Some((installer, release))) => Event::Update(installer, release.summary(4), true),
            Ok(None) => Event::Tell(format!("Turbo Walnut {} is up to date.", update::CURRENT)),
            Err(e) => Event::Tell(e),
        });
    });
}

impl Window {
    pub fn toggle_flyout(&mut self, about: About, panel: usize, over: panel::Hit) {
        self.opened += 1;
        if self.panels.toggle_flyout(about, panel, over) {
            self.month = 0;
            if about == About::Sound {
                self.read_lights();
            }
            self.read_flyout();
        }
    }

    /// What the one that is open shows, or is about to.
    pub fn read_flyout(&mut self) {
        let Some(about) = self.panels.flyout_about() else { return };
        if about == About::Calendar {
            return self.panels.show_flyout(&self.menu.skin, Flyout::of_month(Month::from_now(self.month)));
        }
        if !matches!(about, About::Sound | About::Network) {
            return;
        }
        // One after the other, however slow they are.
        if std::mem::replace(&mut self.reading[(about == About::Network) as usize], true) {
            self.read_again = true;
            return;
        }
        let post = self.post.clone();
        thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            match about {
                About::Sound => {
                    // Without any device there is nothing to turn.
                    let none = sound::Sound { level: 0.0, muted: true, devices: vec![], programs: vec![] };
                    post.send(Event::Sound(sound::read().unwrap_or(none)));
                }
                _ => post.send(Event::Network(network::read())),
            }
            unsafe { CoUninitialize() };
        });
    }

    fn was_read(&mut self, about: About) {
        self.reading[(about == About::Network) as usize] = false;
        if std::mem::take(&mut self.read_again) {
            self.read_flyout();
        }
    }

    /// Only once for each time the pop-up opens: some screens take long to answer.
    fn read_lights(&mut self) {
        if !std::mem::replace(&mut self.asking_lights, true) {
            let (post, asked) = (self.post.clone(), Instant::now());
            thread::spawn(move || post.send(Event::Lights(light::read(), asked)));
        }
    }

    fn show_sound(&mut self) {
        if let Some(s) = self.sound.as_ref().filter(|_| self.panels.flyout_about() == Some(About::Sound)) {
            let new = Flyout::of_sound(s, &self.menu.apps, &self.lights);
            self.panels.show_flyout(&self.menu.skin, new);
        }
    }

    fn read_sounds(&self) {
        let post = self.post.clone();
        thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            post.send(Event::Sounds(sound::programs().unwrap_or_default()));
            unsafe { CoUninitialize() };
        });
    }

    /// Once there is a panel to show it over.
    fn announce_update(&mut self) {
        if let (Some(newer), Some(news)) = (&self.newer, &self.news)
            && self.panels.announce(&self.menu.skin, Flyout::of_update(&newer.version, news))
        {
            self.news = None;
        }
    }

    fn build_panels(&mut self) {
        self.load_bar();
        let config = &self.menu.config;
        let taskbar = config.panel && self.menu.skin.panel.is_some();
        (self.panels.taskbar, self.panels.gap, self.panels.bar_size) =
            (taskbar, config.window_gap, config.top_bar_scale);
        if !taskbar && self.panels.bar.is_none() && self.panels.gap == 0.0 {
            return self.give_back();
        }
        if !taskbar {
            self.bring_back();
        } else if self.hid_itself.is_none() {
            let hid_itself = takeover::hid_itself();
            // Before anything changes, so that there is always a way back.
            if takeover::start_guard().is_err() {
                return;
            }
            if !hid_itself {
                takeover::set_hides_itself(true);
            }
            self.hid_itself = Some(hid_itself);
        }
        if self.host.is_none() {
            let post = self.post.clone();
            self.host = tray::Host::start(move || post.send(Event::Tray));
            self.compare_trays();
            let post = self.post.clone();
            self.player = Some(Player::start(move |all| post.send(Event::Media(all))));
            let (post, all) = (self.post.clone(), &self.menu.config.widgets);
            self.panels.set_widgets(all, false);
            self.widgets = Some(Runner::start(all, move |n, says| post.send(Event::Widget(n, says))));
        }
        if taskbar {
            takeover::put_away();
        }
        let hides = self.hides();
        self.panels.build(&self.menu.skin, hides, self.menu.config.edge);
        self.panels.set_programs(&self.menu.apps);
        winkey::set_numbers(taskbar);
        self.run_panels();
        self.refresh_panels();
    }

    /// Reads the bar again if it is another one now, or its file was changed. True if it did.
    fn load_bar(&mut self) -> bool {
        let id = self.menu.config.top_bar.clone();
        let of = (id.clone(), skin::bar_version(&id), self.menu.tweak_of(&bar_key(&id)));
        if id.is_empty() {
            self.bar_of = None;
            return self.panels.bar.take().is_some();
        }
        if self.bar_of.as_ref() == Some(&of) {
            return false;
        }
        let new = skin::load_bar(&id, &of.2);
        self.bar_of = Some(of);
        match new {
            Ok(bar) => self.panels.bar = Some(Rc::new(bar)),
            // Someone is in the middle of editing it. The one before stays.
            Err(e) => self.menu.note = e.lines().next().unwrap_or_default().into(),
        }
        true
    }

    fn next_skin(&mut self) {
        self.menu.next_skin();
        let _ = self.menu.config.save();
        // Among skins, that is the one that is selected now.
        if *self.menu.wanted_skin() != self.menu.config.skin {
            self.menu.own_skin_first();
            let own = |i: &Item| matches!(&i.action, Action::Skin(id) if *id == self.menu.config.skin);
            self.menu.selected = self.menu.items.iter().position(own).unwrap_or(0);
        }
        self.change_clothes();
    }

    /// The panels get the skin of the menu, if they have another one.
    fn dress(&mut self, settle: bool) {
        if !std::mem::take(&mut self.menu.skin_changed) {
            return;
        }
        // Only the menu is another one, if the taskbar is not in its look.
        if self.panels.taskbar == (self.menu.skin.panel.is_some() && self.menu.config.panel) && self.host.is_some() {
            self.panels.wear(&self.menu.skin);
            // Windows do not have to move for one that is only tried on.
            if settle && self.menu.worn == self.menu.config.skin {
                self.panels.settle();
            }
            self.ask_for_icons();
            self.run_panels();
        } else {
            self.build_panels();
        }
    }

    /// Everything has the skin that is wanted, and the menu is in its place.
    fn change_clothes(&mut self) {
        let _ = unsafe { KillTimer(Some(self.hwnd), SKIN_TIMER) };
        let wanted = self.menu.wanted_skin().to_string();
        if self.visible && wanted != self.menu.worn {
            self.menu.wear(&wanted);
        }
        self.dress(true);
        if self.visible {
            self.place_menu();
            self.set_timer();
            self.refresh();
        }
    }

    /// Whether the panels hide while nobody uses them.
    pub fn hides(&self) -> Hides {
        let before = if self.hid_itself == Some(true) { Hides::Always } else { Hides::Never };
        self.menu.config.autohide.unwrap_or(before)
    }

    pub fn turns_volume(&self) -> bool {
        self.menu.config.wheel_volume
    }

    pub fn closes_on_middle_click(&self) -> bool {
        self.menu.config.middle_click_closes
    }

    /// Something else is pinned, or in another order.
    pub fn pins_changed(&mut self) {
        self.panels.set_programs(&self.menu.apps);
        self.refresh_panels();
    }

    /// Whether the panels stay at their edge.
    pub fn locked(&self) -> bool {
        self.menu.config.locked
    }

    /// The panels were moved to another edge.
    pub fn settle_panels(&mut self) {
        self.panels.settle();
        self.menu.config.edge = self.panels.edge;
        let _ = self.menu.config.save();
        self.refresh_panels();
    }

    /// The taskbar is as it was before.
    fn give_back(&mut self) {
        winkey::set_numbers(false);
        self.panels.clear();
        (self.host, self.player, self.widgets) = (None, None, None);
        self.bring_back();
    }

    fn bring_back(&mut self) {
        if let Some(hid_itself) = self.hid_itself.take() {
            takeover::bring_back(hid_itself);
        }
    }

    fn compare_trays(&mut self) {
        self.tray_changed = false;
        let post = self.post.clone();
        thread::spawn(move || {
            if tray::compare_with_explorer() {
                post.send(Event::Tray);
            }
        });
    }

    pub fn refresh_panels(&mut self) {
        self.panels.refresh(&self.menu.skin);
        self.ask_for_icons();
        // Such as one that was away because of a film, or one that is in the way now.
        self.run_panels();
    }

    pub fn reveal_panel(&mut self, monitor: isize) {
        self.panels.reveal(monitor);
        self.refresh_panels();
        self.run_panels();
    }

    /// The timers only run while they are needed. One that runs is left alone, as it would start over.
    pub fn run_panels(&mut self) {
        let wanted =
            [(WATCH_TIMER, panel::WATCH, self.panels.watches()), (SLIDE_TIMER, panel::SLIDE, self.panels.moves())];
        for ((id, every, on), runs) in wanted.into_iter().zip(&mut self.running) {
            if *runs != on {
                *runs = on;
                unsafe {
                    if on {
                        SetTimer(Some(self.hwnd), id, every, None);
                    } else {
                        let _ = KillTimer(Some(self.hwnd), id);
                    }
                }
            }
        }
    }

    pub fn drag_over(&mut self, hwnd: HWND, at: Option<POINT>) -> panel::Hit {
        let hit = self.panels.drag_over(hwnd, at, &self.menu.skin);
        self.run_panels();
        hit
    }

    /// Once a second, for the clock and what Windows says nothing about.
    fn panel_tick(&mut self) {
        self.panels.meter.look();
        if !self.reading.contains(&true) {
            self.read_flyout();
        }
        self.announce_update();
        self.menu.reload_skin();
        // For a moment there may be no screen at all, such as while they wake up.
        let other_bar = self.load_bar();
        if self.host.is_some() && self.panels.outdated() {
            self.menu.skin_changed = false;
            return self.build_panels();
        }
        if other_bar {
            self.panels.dress_bars(&self.menu.skin);
            self.panels.settle();
        }
        self.dress(true);
        // Not while somebody still goes through skins.
        if self.menu.changes - self.renewed >= 3 && !self.visible && !settings::is_open() && self.panels.rests() {
            self.start_over();
        }
        if self.panels.look_at_pins() {
            self.panels.set_programs(&self.menu.apps);
        }
        if self.host.is_some() {
            if self.hid_itself.is_some() {
                takeover::put_away();
            }
            if let Some(h) = &self.host {
                h.stay_first();
            }
            let bar = takeover::main_bar();
            if bar != self.bar {
                (self.bar, self.settling) = (bar, 15);
                // Explorer started again, and knows nothing of the room that is kept for the panel.
                if bar.is_some() && std::mem::replace(&mut self.last_bar, bar).is_some_and(|l| Some(l) != bar) {
                    if self.hid_itself == Some(false) {
                        takeover::set_hides_itself(true);
                    }
                    return self.build_panels();
                }
            }
            self.settling = self.settling.saturating_sub(1);
            // By now Explorer has decided where a new one goes.
            if self.tray_changed || self.settling > 0 {
                self.compare_trays();
            }
        }
        self.refresh_panels();
    }

    /// Lets go of what was only needed for the skins somebody tried.
    fn start_over(&mut self) {
        self.renewed = self.menu.changes;
        crate::paint::start_over();
        if let Ok(new) = Painter::new() {
            self.menu.painter = new;
            self.panels.renew();
            self.asked.clear();
            crate::preview::give_back();
        }
    }

    pub fn ask_for_icons(&mut self) {
        for of in self.panels.missing() {
            if self.asked.insert(of.clone()) {
                let _ = self.icons.send(of);
            }
        }
    }

    fn read_apps(&self) {
        let post = self.post.clone();
        thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            post.send(Event::Apps(apps::list()));
        });
    }

    fn show(&mut self) {
        unsafe {
            let mut mouse = POINT::default();
            let _ = GetCursorPos(&mut mouse);
            let monitor = MonitorFromPoint(mouse, MONITOR_DEFAULTTONEAREST);
            self.monitor = monitor;
            self.menu.line.clear();
            (self.menu.all, self.menu.selecting) = (false, false);
            self.menu.open_groups.clear();
            self.menu.mouse = None;
            self.menu.painter.unlight();
            self.menu.reload_skin();
            self.menu.search();
            self.dress(true);
            self.place_menu();
            self.visible = true;
            self.panels.close_popup();
            self.panels.set_menu_on(Some(monitor.0 as isize));
            self.reveal_panel(monitor.0 as isize);
            self.refresh();
            self.set_timer();
        }
        self.read_apps();
    }

    /// By the start button of its screen, or in the middle.
    fn place_menu(&mut self) {
        unsafe {
            let monitor = self.monitor;
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut info);
            let (mut dpi, mut dpi_y) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
            self.scale = dpi as f32 / 96.0 * self.menu.config.scale;
            let [w, h] = self.menu.skin.size.map(|s| (s * self.scale).round() as i32);
            let mut area = info.rcWork;
            // It is not one of the windows that stay away from the edges.
            let (gap, all) = ((self.panels.gap * dpi as f32 / 96.0).round() as i32, info.rcMonitor);
            (area.left, area.top) = ((area.left - gap).max(all.left), (area.top - gap).max(all.top));
            (area.right, area.bottom) = ((area.right + gap).min(all.right), (area.bottom + gap).min(all.bottom));
            // Out of the panel, where there is one.
            let (panel, edge) = self.panels.place_on(monitor.0 as isize).unzip();
            let edge = edge.unwrap_or(Edge::Bottom);
            // Right above the start of a panel, unless the skin says something else.
            let along = if panel.is_some() && !edge.is_side() { 0.0 } else { 8.0 };
            let [along, away] = self.menu.skin.gap.unwrap_or([along, 8.0]).map(|g| (g * self.scale) as i32);
            if let Some(panel) = panel {
                match edge {
                    Edge::Bottom => area.bottom = area.bottom.min(panel.top),
                    Edge::Top => area.top = area.top.max(panel.bottom),
                    Edge::Left => area.left = area.left.max(panel.right),
                    Edge::Right => area.right = area.right.min(panel.left),
                }
                if !edge.is_side() {
                    area.left = area.left.max(panel.left);
                }
            }
            let (x, y) = match self.menu.config.place {
                // By the start button.
                Place::Corner => match edge {
                    Edge::Bottom => (area.left + along, area.bottom - h - away),
                    Edge::Top => (area.left + along, area.top + away),
                    Edge::Left => (area.left + away, area.top + along),
                    Edge::Right => (area.right - w - away, area.top + along),
                },
                Place::Center => ((area.left + area.right - w) / 2, (area.top + area.bottom - h) / 2),
            };
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y.max(area.top), w, h, SWP_NOACTIVATE);
        }
    }

    fn set_timer(&self) {
        let sound = self.visible && self.menu.skin.has_visualizer();
        self.audio.listen(sound);
        unsafe {
            if self.visible {
                SetTimer(Some(self.hwnd), TIMER, if sound { FAST } else { SLOW }, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER);
            }
        }
    }

    /// Paints, and asks for what is missing.
    fn refresh(&mut self) {
        // Not at once, for those who hurry past.
        let wanted = self.menu.wanted_skin();
        if wanted == self.menu.worn {
            self.trying.clear();
        } else if wanted != self.trying {
            self.trying = wanted.to_string();
            unsafe { SetTimer(Some(self.hwnd), SKIN_TIMER, TRY_AFTER, None) };
        }
        for of in self.menu.missing() {
            if self.asked.insert(of.clone()) {
                let _ = self.icons.send(of);
            }
        }
        if self.menu.paint(self.scale).is_err() {
            return;
        }
        if self.menu.painter.fades() && self.visible {
            unsafe { SetTimer(Some(self.hwnd), FADE_TIMER, panel::SLIDE, None) };
        } else {
            let _ = unsafe { KillTimer(Some(self.hwnd), FADE_TIMER) };
        }
        let all = RECT { left: 0, top: 0, right: self.menu.painter.width, bottom: self.menu.painter.height };
        transfer(self.hwnd, &self.menu.painter, all, None);
        glass::blur(self.hwnd, &self.menu.painter, all, self.menu.skin.blur);
    }

    fn typed(&mut self) {
        if self.menu.config.files && self.menu.line.text.len() >= FILES_FROM {
            let _ = self.files.send((self.menu.turn, self.menu.typed()));
        }
        self.refresh();
    }

    fn tick(&mut self) {
        self.ticks += 1;
        let sound = self.menu.skin.has_visualizer();
        let slow = !sound || self.ticks.is_multiple_of(SLOW / FAST);
        if slow {
            self.menu.reload_skin();
            self.dress(true);
            self.set_timer();
        }
        let before = (self.menu.levels, self.menu.peaks);
        self.menu.levels = self.audio.levels();
        for (peak, level) in self.menu.peaks.iter_mut().zip(self.menu.levels) {
            *peak = (*peak - 0.012).max(level);
        }
        // While nothing plays, only the clock changes.
        if slow || before != (self.menu.levels, self.menu.peaks) {
            self.refresh();
        }
    }

    /// Something to tell may come out of it. Other messages can come in while it is read.
    fn take_events(&mut self) -> Option<String> {
        let mut panels = false;
        let mut tell = None;
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Apps(apps) => {
                    if !self.menu.memory.imported {
                        self.menu.memory.imported = true;
                        apps::import_counts(&apps, &mut self.menu.memory);
                        let _ = self.menu.memory.save();
                    }
                    self.panels.set_programs(&apps);
                    self.menu.set_apps(apps);
                    panels = true;
                }
                Event::Files(turn, files) if turn == self.menu.turn => self.menu.add_files(files),
                Event::Files(..) => {}
                Event::Sound(s) => {
                    self.sound = Some(s);
                    self.show_sound();
                    self.was_read(About::Sound);
                }
                Event::Lights(mut all, asked) => {
                    self.asking_lights = false;
                    if self.turned.is_some_and(|t| t > asked) {
                        // What someone has set since then is right.
                        for l in &mut all {
                            l.level = self.lights.iter().find(|o| o.id == l.id).map_or(l.level, |o| o.level);
                        }
                    }
                    self.lights = all;
                    self.show_sound();
                }
                Event::Widget(n, says) => panels |= self.panels.set_says(&self.menu.skin, n, says),
                Event::Folder(_, _, _, turn) if turn != self.opened => {}
                Event::Folder(f, panel, over, _) => {
                    self.panels.show_folder(&self.menu.skin, f, panel, &over);
                    self.ask_for_icons();
                }
                Event::Jumps(_, _, _, turn) if turn != self.opened => {}
                Event::Jumps(lists, late, offer, _) => {
                    self.panels.show_jumps(&self.menu.skin, lists, late, offer);
                    self.ask_for_icons();
                }
                Event::Media(all) => {
                    self.panels.set_media(&self.menu.skin, all);
                    panels = true;
                }
                Event::Sounds(all) => self.panels.set_sounds(all),
                Event::Network(n) => {
                    self.panels.show_flyout(&self.menu.skin, Flyout::of_network(&n));
                    self.was_read(About::Network);
                }
                Event::Update(newer, news, now) => {
                    self.menu.note = format!("Turbo Walnut {} is available", newer.version);
                    if now && let Err(e) = newer.run() {
                        tell = Some(e.to_string());
                    }
                    (self.newer, self.news) = (Some(newer), (!now).then_some(news));
                }
                Event::Tell(text) => tell = Some(text),
                Event::Tray => {
                    self.tray_changed = true;
                    panels = true;
                }
                Event::Icon(of, icon) => {
                    self.asked.remove(&of);
                    self.panels.add_icon(&of, &icon);
                    if !of.starts_with("window:") {
                        self.menu.painter.add_icon(of, icon);
                    }
                    panels = true;
                }
            }
        }
        if panels {
            self.refresh_panels();
        }
        if self.visible {
            self.refresh();
        }
        tell
    }
}

/// Shows a part of what was painted. With `part`, nothing else has changed.
pub fn transfer(hwnd: HWND, painter: &Painter, shown: RECT, part: Option<RECT>) {
    let size = SIZE { cx: shown.right - shown.left, cy: shown.bottom - shown.top };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
        ..Default::default()
    };
    let from = POINT { x: shown.left, y: shown.top };
    unsafe {
        let (size, from, blend) = (&size as *const _, &from as *const _, &blend as *const _);
        let info = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            psize: size,
            hdcSrc: painter.dc(),
            pptSrc: from,
            pblend: blend,
            dwFlags: ULW_ALPHA,
            prcDirty: part.as_ref().map_or(std::ptr::null(), |p| p),
            ..Default::default()
        };
        let _ = UpdateLayeredWindowIndirect(hwnd, &info);
    }
}

/// How something was picked.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Open,
    ShowInFolder,
    AsAdmin,
}

fn hide() {
    let hwnd = with(|w| {
        w.visible = false;
        w.set_timer();
        if w.menu.worn != w.menu.config.skin {
            w.menu.wear(&w.menu.config.skin.clone());
        }
        w.trying.clear();
        w.dress(true);
        w.panels.set_menu_on(None);
        w.refresh_panels();
        (w.hwnd, w.before)
    });
    if let Some((hwnd, before)) = hwnd {
        unsafe {
            // Windows would often pick the taskbar, which then does not hide itself anymore.
            if GetForegroundWindow() == hwnd {
                let usable =
                    IsWindowVisible(before).as_bool() && !IsIconic(before).as_bool() && !panel::is_taskbar(before);
                let _ = SetForegroundWindow(if usable { before } else { GetShellWindow() });
            }
        }
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
}

fn show() {
    let Some(hwnd) = with(|w| {
        let front = unsafe { GetForegroundWindow() };
        if front != w.hwnd {
            w.before = front;
        }
        w.opened += 1;
        w.show();
        w.hwnd
    }) else {
        return;
    };
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Windows is only called once the menu is not in use, as it may send messages meanwhile.
fn pick(at: usize, how: How) {
    let picked = with(|w| {
        if w.menu.toggle_group(at, None) {
            w.refresh();
            return None;
        }
        let item = w.menu.items.get(at)?.clone();
        if item.action.asks_first() && w.menu.sure.as_ref() != Some(&item.action) {
            w.menu.select(at as isize);
            w.menu.sure = Some(item.action.clone());
            w.menu.note = format!("{}: again to confirm", item.title);
            w.menu.items[at].about = "Press Enter again to confirm".into();
            w.refresh();
            return None;
        }
        if w.menu.config.learn {
            w.menu.memory.picked(&w.menu.typed(), &item, now());
            let _ = w.menu.memory.save();
        }
        if let Action::Skin(id) = &item.action {
            w.menu.set_skin(id);
            let _ = w.menu.config.save();
            // The windows make room for it, also if it was tried on already.
            w.menu.skin_changed = true;
            w.dress(true);
        }
        Some(item.action)
    });
    if let Some(Some(action)) = picked {
        hide();
        if let Err(e) = perform(action, how) {
            complain(&e.to_string());
        }
    }
}

/// What else there is to do with a result.
fn offer(hwnd: HWND, at: usize) {
    let Some(Some(item)) = with(|w| w.menu.items.get(at).cloned()) else { return };
    let path = match &item.action {
        Action::App(_, target) => target.clone(),
        Action::File(path) => path.clone(),
        _ => return,
    };
    let is_app = matches!(item.action, Action::App(..));
    let there = Path::new(&path).is_absolute();
    let is_folder = Path::new(&path).is_dir();
    let pinned = match &item.action {
        Action::App(id, _) => format!(r"shell:AppsFolder\{id}"),
        _ => path.clone(),
    };
    let place = with(|w| {
        let app = w.menu.apps.iter().find(|a| matches!(&item.action, Action::App(id, _) if *id == a.id));
        w.panels.place_of(&pinned, app).and_then(|i| w.panels.pinned(i))
    })
    .flatten();
    let issai = there && issai::is_there();
    let folder = if is_folder { Some(&*path) } else { Path::new(&path).parent().and_then(Path::to_str) };
    let all = [
        (true, 1, w!("Open")),
        (is_app && path.to_lowercase().ends_with(".exe"), 2, w!("Run as administrator")),
        (there, 3, w!("Open file location")),
        (issai, 4, w!("Show in issai")),
        (issai && folder.is_some(), 5, w!("Show folder disk usage")),
        (issai, 6, w!("Show what's using this")),
        (issai && is_folder, 8, w!("Show recent changes")),
        (place.is_none() && !item.private, 9, w!("Pin to taskbar")),
        (place.is_some(), 10, w!("Unpin from taskbar")),
        (true, 7, w!("Remove from search history")),
    ];
    let entries: Vec<_> = all.into_iter().filter(|e| e.0).map(|(_, id, text)| (id, text)).collect();
    let part = |part, about: &str| {
        hide();
        if let Err(e) = issai::open(part, about) {
            complain(&e.to_string());
        }
    };
    match panel::choose(hwnd, &entries) {
        Some(1) => pick(at, How::Open),
        Some(2) => pick(at, How::AsAdmin),
        Some(3) => pick(at, How::ShowInFolder),
        Some(4) => part(issai::Part::Browse, &path),
        Some(5) => part(issai::Part::Usage, folder.unwrap_or_default()),
        Some(6) => part(issai::Part::Using, &path),
        Some(8) => part(issai::Part::Changes, &path),
        Some(9) => pin(&pinned, true),
        Some(10) => pin(&place.unwrap_or_default(), false),
        Some(7) => {
            with(|w| {
                w.menu.memory.forget(&item);
                let _ = w.menu.memory.save();
                w.menu.note = format!("{}: forgotten", item.title);
                w.refresh();
            });
        }
        _ => {}
    }
}

/// Pins something to the panel, or takes it away.
pub fn pin(item: &str, on: bool) {
    with(|w| {
        w.panels.pin(item, on);
        w.panels.set_programs(&w.menu.apps);
        w.refresh_panels();
    });
}

/// What to pin for a window, if that is not there yet.
pub fn pin_of_window(window: isize) -> Option<String> {
    with(|w| {
        let app = apps::app_of(HWND(window as _), &w.menu.apps)?;
        let item = format!(r"shell:AppsFolder\{}", app.id);
        let program = app.program();
        let there = w.panels.place_of(&item, Some(app)).is_some() || w.panels.shows(&program);
        (!there).then_some(item)
    })
    .flatten()
}

/// Hands it to the Turbo Walnut that runs, or else writes it down for the next one.
pub fn pin_from_outside(what: &str, on: bool) -> Outcome<()> {
    let item = if what.starts_with("shell:") {
        what.to_string()
    } else {
        let path = std::path::absolute(what)?;
        if on && !path.exists() {
            return Err(format!("There is no {}", path.display()).into());
        }
        path.to_string_lossy().into_owned()
    };
    if let Some(done) = tell_running(if on { PIN } else { PIN + 1 }, &item) {
        return done;
    }
    std::fs::create_dir_all(home())?;
    let mut pins = crate::pins::Pins::load();
    if on {
        pins.add(&item)
    } else {
        pins.remove(&item)
    }
    Ok(())
}

/// Something of `WM_COPYDATA`. `None` if no Turbo Walnut runs.
fn tell_running(what: usize, text: &str) -> Option<Outcome<()>> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let data = COPYDATASTRUCT { dwData: what, cbData: units.len() as u32 * 2, lpData: units.as_ptr() as *mut _ };
    unsafe {
        let other = FindWindowW(CLASS, None).ok()?;
        // Whoever opened the file is in front, and lets the menu come before it.
        let mut process = 0;
        GetWindowThreadProcessId(other, Some(&mut process));
        let _ = AllowSetForegroundWindow(process);
        let mut took = 0;
        let data = LPARAM(&data as *const _ as isize);
        for _ in 0..20 {
            let sent =
                SendMessageTimeoutW(other, WM_COPYDATA, WPARAM(0), data, SMTO_ABORTIFHUNG, 3000, Some(&mut took));
            if sent.0 == 0 || took == 1 {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        Some(if took == 1 { Ok(()) } else { Err("Turbo Walnut did not answer".into()) })
    }
}

/// Someone opened the file of a skin: it is added, and used right away.
pub fn add_skin(file: &Path) -> Outcome<()> {
    let skins = home().join("skins");
    std::fs::create_dir_all(&skins)?;
    let id = crate::share::unpack(file, &skins, try_skin)?;
    if let Some(done) = tell_running(USE_SKIN, &id) {
        return done;
    }
    // One that is just starting looks at the settings.
    Config { skin: id, ..Config::load() }.save()?;
    run(true)
}

/// Draws one that somebody else made in this process, before the one with the panel does.
fn try_skin(skin: Skin) -> std::result::Result<(), String> {
    let (done, wait) = channel();
    thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let paint = |elements: &[skin::Element], [w, h]: [f32; 2]| -> windows::core::Result<()> {
            let view = View { levels: [1.0; BANDS], peaks: [1.0; BANDS], busy: &[0.5; 60], ..Default::default() };
            let mut painter = Painter::new()?;
            painter.resize(w as i32, h as i32)?;
            painter.paint(&skin, elements, &view, 1.0)
        };
        let menu = paint(&skin.elements, skin.size);
        let panel = skin.panel.as_ref().map_or(Ok(()), |p| {
            let wide = if p.size[0] > 0.0 { p.size[0] } else { 1920.0 };
            let side = [p.thick(Edge::Left), 1080.0];
            paint(&p.laid_out(wide, true), [wide, p.size[1]])?;
            paint(&p.arranged(Edge::Left, side, true, &[false; 8]), side)
        });
        let _ = done.send(menu.and(panel).map_err(|e| e.message()));
    });
    // The first time takes longest. No skin that is any use comes near to it.
    wait.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| Err("This skin takes too long to draw.".into()))
}

fn use_skin(id: &str) {
    with(|w| {
        w.menu.set_skin(id);
        let _ = w.menu.config.save();
    });
    show();
}

/// What a flyout was told to do.
pub fn act(act: Act) {
    let done = match &act {
        Act::Level(of, level) => sound::set_level(of.as_deref(), *level),
        Act::Mute(of, on) => sound::mute(of.as_deref(), *on),
        Act::Device(id) => sound::use_device(id),
        Act::Month(by) => {
            with(|w| w.month += by);
            Ok(())
        }
        Act::ThisMonth => {
            with(|w| w.month = 0);
            Ok(())
        }
        Act::Calendar => {
            with(|w| w.panels.close_popup());
            return winkey::combine(&[VK_LWIN, VK_MENU], VK_D, 1);
        }
        Act::Press(app, button) => {
            with(|w| w.player.as_ref().map(|p| p.press(app, *button)));
            return;
        }
        Act::Join(to) => {
            network::join(to);
            Ok(())
        }
        Act::Light(id, level) => {
            light::set(*id, *level);
            with(|w| {
                w.turned = Some(Instant::now());
                w.lights.iter_mut().filter(|l| l.id == *id).for_each(|l| l.level = *level);
            });
            return;
        }
        Act::Bluetooth => {
            with(|w| {
                let post = w.post.clone();
                thread::spawn(move || {
                    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                    if let Err(e) = bluetooth::turn_on() {
                        post.send(Event::Tell(e.message()));
                    }
                    post.send(Event::Network(network::read()));
                    unsafe { CoUninitialize() };
                });
            });
            return;
        }
        Act::Open(what) => {
            with(|w| w.panels.close_popup());
            return open(what);
        }
        Act::Later => {
            with(|w| w.panels.close_popup());
            return;
        }
        Act::Update => {
            with(|w| w.panels.close_popup());
            if let Some(Some(Err(e))) = with(|w| w.newer.as_ref().map(update::Installer::run)) {
                complain(&e.to_string());
            }
            return;
        }
    };
    if let Err(e) = done {
        complain(&e.message());
    }
    if !matches!(act, Act::Level(..)) {
        with(|w| {
            w.read_flyout();
            w.read_sounds();
        });
    }
}

/// Whose jump list to show: its ids, the likeliest first, and its program.
pub struct AppOf {
    pub ids: Vec<String>,
    pub program: String,
    /// As in the list of apps, if it is there.
    pub title: Option<String>,
    /// What starts it, and has its icon.
    pub item: Option<String>,
}

/// Something of a jump list, with its app.
pub fn open_jump(jump: &crate::jumps::Jump, program: &str) {
    let (jump, program) = (jump.clone(), program.to_string());
    // Windows may look for a server that is not there.
    thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let done = crate::jumps::open(&jump, &program);
        unsafe { CoUninitialize() };
        if let Err(e) = done {
            complain(&e.message());
        }
    });
}

pub fn app_of_window(window: isize) -> Option<AppOf> {
    let hwnd = HWND(window as _);
    let own = apps::id_of_window(hwnd);
    let app =
        with(|w| apps::app_of(hwnd, &w.menu.apps).map(|a| (a.id.clone(), a.target.clone(), a.title.clone()))).flatten();
    let program = app.as_ref().map(|a| a.1.clone()).filter(|t| !t.is_empty()).or_else(|| apps::program_of_window(hwnd));
    let item = app.as_ref().map(|a| item_of(&a.0)).or_else(|| program.clone());
    let title = app.as_ref().map(|a| a.2.clone());
    let ids: Vec<String> = own.into_iter().chain(app.map(|a| a.0)).collect();
    (!ids.is_empty() || item.is_some()).then(|| AppOf { ids, program: program.unwrap_or_default(), title, item })
}

fn item_of(id: &str) -> String {
    format!(r"shell:AppsFolder\{id}")
}

pub fn app_of_pin(i: usize) -> Option<AppOf> {
    with(|w| {
        let app = w.panels.app_of_pin(i, &w.menu.apps)?;
        let (title, item) = (Some(app.title.clone()), Some(item_of(&app.id)));
        Some(AppOf { ids: vec![app.id.clone()], program: app.target.clone(), title, item })
    })
    .flatten()
}

/// That of issai if it is there.
pub fn task_manager() {
    if issai::open(issai::Part::Tasks, "").is_err() {
        open("taskmgr.exe");
    }
}

fn perform(action: Action, how: How) -> Outcome<()> {
    let open = |verb: PCWSTR, file: &str, args: Option<&str>| -> Outcome<()> {
        let args = args.map(HSTRING::from);
        let args = args.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr()));
        let folder = Path::new(file).parent().filter(|p| p.is_absolute()).map(HSTRING::from);
        let folder = folder.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr()));
        let code = unsafe { ShellExecuteW(None, verb, &HSTRING::from(file), args, folder, SW_SHOWNORMAL) }.0 as isize;
        // 5 is also when someone says no to running it as administrator.
        if code > 32 || code == 5 { Ok(()) } else { Err(format!("Windows could not open {file} ({code})").into()) }
    };
    match action {
        Action::App(_, target) if how == How::ShowInFolder && !target.is_empty() => {
            open(w!("open"), "explorer.exe", Some(&format!("/select,\"{target}\"")))
        }
        Action::App(_, target) if how == How::AsAdmin && target.to_lowercase().ends_with(".exe") => {
            open(w!("runas"), &target, None)
        }
        Action::App(id, _) => open(w!("open"), &format!(r"shell:AppsFolder\{id}"), None),
        Action::File(path) if how == How::ShowInFolder => {
            open(w!("open"), "explorer.exe", Some(&format!("/select,\"{}\"", path.trim_end_matches('\\'))))
        }
        Action::File(path) => open(w!("open"), &path, None),
        Action::Copy(text) => copy(&text),
        // The list itself deals with it.
        Action::Group(_) => Ok(()),
        Action::More(text) => Ok(issai::open(issai::Part::Find, &text)?),
        Action::Skin(_) => Ok(()),
        Action::Page(id) => open(w!("open"), &format!("ms-settings:{id}"), None),
        Action::End(program) => {
            if running::end(&program) {
                Ok(())
            } else {
                Err(format!("Windows could not end {program}").into())
            }
        }
        Action::Command(c) => match c {
            Command::Lock => unsafe { LockWorkStation() }.map_err(Into::into),
            Command::Sleep => open(w!("open"), "rundll32.exe", Some("powrprof.dll,SetSuspendState 0,1,0")),
            Command::Restart => open(w!("open"), "shutdown.exe", Some("/r /t 0")),
            Command::ShutDown => open(w!("open"), "shutdown.exe", Some("/s /t 0")),
            Command::OpenSkins => open(w!("open"), &home().join("skins").to_string_lossy(), None),
            Command::Share => {
                let (id, tweak) =
                    with(|w| (w.menu.config.skin.clone(), w.menu.tweak_of(&w.menu.config.skin))).unwrap_or_default();
                let file = crate::share::pack(&id, &tweak, &crate::setup::known(&FOLDERID_Downloads)?)?;
                open(w!("open"), "explorer.exe", Some(&format!("/select,\"{}\"", file.display())))
            }
            Command::Panel => {
                toggle_panel();
                Ok(())
            }
            Command::Autohide => {
                toggle_autohide();
                Ok(())
            }
            Command::WindowsKey => {
                with(|w| {
                    w.menu.config.windows_key = !w.menu.config.windows_key;
                    winkey::set(w.menu.config.windows_key);
                    let _ = w.menu.config.save();
                });
                Ok(())
            }
            Command::Autostart => {
                let on = !apps::starts_with_windows();
                let program = std::env::current_exe()?;
                apps::start_with_windows(on.then_some(&*program))?;
                let text = if on {
                    w!("Turbo Walnut will start with Windows.")
                } else {
                    w!("Turbo Walnut will no longer start with Windows.")
                };
                unsafe { MessageBoxW(None, text, w!("Turbo Walnut"), MB_ICONINFORMATION) };
                Ok(())
            }
            Command::Update => try_update(),
            Command::Settings => {
                settings::open(None);
                Ok(())
            }
            Command::Updates => {
                let on = with(|w| {
                    w.menu.config.updates = !w.menu.config.updates;
                    let _ = w.menu.config.save();
                    w.menu.config.updates
                });
                let text = if on == Some(true) {
                    w!("Turbo Walnut will check for updates once a day.")
                } else {
                    w!("Turbo Walnut will no longer check for updates automatically.")
                };
                unsafe { MessageBoxW(None, text, w!("Turbo Walnut"), MB_ICONINFORMATION) };
                Ok(())
            }
            Command::Quit => {
                unsafe { PostQuitMessage(0) };
                Ok(())
            }
        },
    }
}

fn try_update() -> Outcome<()> {
    // Already there, from today's look.
    match with(|w| w.newer.as_ref().map(update::Installer::run)).flatten() {
        Some(done) => done?,
        None => {
            with(|w| update_now(w.post.clone()));
        }
    }
    Ok(())
}

pub fn update_now_or_look() {
    if let Err(e) = try_update() {
        complain(&e.to_string());
    }
}

/// What was changed about a bar is kept beside that of skins, which may have the same name.
pub fn bar_key(id: &str) -> String {
    format!("bar:{id}")
}

/// All settings as a file beside other downloads, and says where.
pub fn back_up() -> Outcome<PathBuf> {
    // What was learned since is only written now and then.
    with(|w| w.menu.memory.save());
    let folder = crate::setup::known(&FOLDERID_Downloads)?;
    Ok(crate::backup::make(&home(), &folder, &today())?)
}

fn today() -> String {
    let now = unsafe { GetLocalTime() };
    format!("{}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay)
}

/// Asks for a backup, and starts again with what is in it.
pub fn restore(owner: HWND) -> Outcome<()> {
    let Some(file) = ask_for_backup(owner)? else { return Ok(()) };
    let files = crate::backup::read(&file)?;
    let mut text = "This replaces your current settings and restarts Turbo Walnut. Your current settings are backed \
                    up first, to the \"backups\" folder beside config.toml."
        .to_string();
    let commands = crate::backup::commands(&files);
    if !commands.is_empty() {
        text += "\n\nThe widgets in this backup run commands on your computer. Only continue if you trust it:\n";
        for c in commands.iter().take(8) {
            text += &format!("\n{}", c.chars().take(120).collect::<String>());
        }
        if commands.len() > 8 {
            text += &format!("\n(and {} more)", commands.len() - 8);
        }
    }
    let look = MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2;
    if unsafe { MessageBoxW(Some(owner), &HSTRING::from(text), w!("Restore settings"), look) } != IDOK {
        return Ok(());
    }
    crate::backup::make(&home(), &home().join("backups"), &today())?;
    let done = crate::backup::restore(&files, &home());
    // Also if only some of it is there now: what is in memory is not to be written over it.
    crate::store::close();
    AGAIN.store(true, Ordering::Relaxed);
    if let Err(e) = done {
        complain(&e);
    }
    unsafe { PostQuitMessage(0) };
    Ok(())
}

fn ask_for_backup(owner: HWND) -> Outcome<Option<PathBuf>> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Settings backup"), pszSpec: w!("*.zip") }])?;
        dialog.SetTitle(w!("Restore settings"))?;
        // Where backups are saved.
        let folder = crate::setup::known(&FOLDERID_Downloads)?;
        if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(&*folder), None) {
            let _ = dialog.SetDefaultFolder(&folder);
        }
        if dialog.Show(Some(owner)).is_err() {
            return Ok(None);
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(name.to_string()?);
        CoTaskMemFree(Some(name.0 as *const _));
        Ok(Some(path))
    }
}

pub fn share_skin() {
    if let Err(e) = perform(Action::Command(Command::Share), How::Open) {
        complain(&e.to_string());
    }
}

/// Forgets what is opened how often.
pub fn forget_all() {
    with(|w| {
        w.menu.memory.forget_all();
        let _ = w.menu.memory.save();
    });
}

/// From where it can be taken back.
pub fn into_the_bin(what: &Path) -> Outcome<()> {
    let mut from: Vec<u16> = what.as_os_str().encode_wide().collect();
    from.extend([0, 0]);
    let mut job = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    match unsafe { SHFileOperationW(&mut job) } {
        0 if !job.fAnyOperationsAborted.as_bool() => Ok(()),
        code => Err(format!("Windows could not delete it ({code}).").into()),
    }
}

/// Another hotkey for the menu. The one before stays if it is taken.
pub fn set_hotkey(text: &str) -> std::result::Result<(), String> {
    let (keys, key) = hotkey(text).ok_or_else(|| format!("{text:?} cannot be a hotkey."))?;
    let (hwnd, before) = with(|w| (w.hwnd, w.menu.config.hotkey.clone())).ok_or("Turbo Walnut is busy.")?;
    let register = |(keys, key): (HOT_KEY_MODIFIERS, VIRTUAL_KEY)| unsafe {
        let _ = UnregisterHotKey(Some(hwnd), HOTKEY);
        RegisterHotKey(Some(hwnd), HOTKEY, keys | MOD_NOREPEAT, key.0 as u32)
    };
    if register((keys, key)).is_err() {
        let _ = hotkey(&before).map(register);
        return Err(format!("{text} is already used by another program."));
    }
    change(true, |c, _| c.hotkey = text.into());
    Ok(())
}

pub fn show_menu() {
    show();
}

/// Opens the settings in the Turbo Walnut that runs, or in a new one.
pub fn open_settings() -> Outcome<()> {
    match tell_running(SHOW_SETTINGS, "") {
        Some(done) => done,
        None => run_with(false, true),
    }
}

/// Changes the settings, or something about the skin. Everything follows at once, and with `keep`
/// it is written down.
pub fn change(keep: bool, f: impl FnOnce(&mut Config, &mut Tweak)) {
    with(|w| {
        let before = w.menu.config.clone();
        let key = w.menu.tweaked();
        let old = w.menu.tweak_of(&key);
        let mut tweak = old.clone();
        f(&mut w.menu.config, &mut tweak);
        w.menu.config.keep_in_bounds();
        if tweak != old {
            w.menu.tweaks.insert(key.clone(), tweak.clone());
        }
        let now = w.menu.config.clone();
        if now.skin != before.skin {
            // Unless it cannot be read.
            w.menu.config.skin = before.skin.clone();
            w.menu.set_skin(&now.skin);
        } else if tweak != old && key == before.skin || now.shape() != before.shape() {
            w.menu.wear(&now.skin);
        }
        set_clock(&now);
        winkey::set(now.windows_key);
        w.panels.size = now.taskbar_scale;
        if now.widgets != before.widgets && w.host.is_some() {
            // Only their size is another one while somebody drags it.
            let same = |a: &Widget, b: &Widget| Widget { wide: b.wide, ..a.clone() } == *b;
            let runs = now.widgets.len() == before.widgets.len()
                && now.widgets.iter().zip(&before.widgets).all(|(a, b)| same(a, b));
            w.panels.set_widgets(&now.widgets, runs);
            if !runs {
                let post = w.post.clone();
                w.widgets = Some(Runner::start(&now.widgets, move |n, says| post.send(Event::Widget(n, says))));
            }
            w.menu.skin_changed = true;
        }
        let had_bar = w.panels.bar.is_some();
        if w.load_bar() | (now.top_bar_scale != w.panels.bar_size) && had_bar && w.panels.bar.is_some() {
            w.panels.bar_size = now.top_bar_scale;
            w.panels.dress_bars(&w.menu.skin);
        }
        if now.panel != before.panel
            || now.autohide != before.autohide
            || w.panels.bar.is_some() != had_bar
            || keep && now.window_gap != w.panels.gap
        {
            w.menu.skin_changed = false;
            w.build_panels();
        } else if now.edge != before.edge && w.hid_itself.is_some() {
            w.panels.move_to(&w.menu.skin, now.edge);
        }
        if now.taskbar_scale != before.taskbar_scale {
            w.menu.skin_changed = true;
        }
        // Windows make room once somebody lets go.
        w.dress(keep);
        if keep {
            w.panels.settle();
            let _ = w.menu.config.save();
            let _ = tweak::save(&w.menu.tweaks);
        }
        if w.visible {
            w.place_menu();
            w.refresh();
        }
        w.refresh_panels();
    });
}

pub fn copy(text: &str) -> Outcome<()> {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        OpenClipboard(None)?;
        let done = (|| {
            EmptyClipboard()?;
            let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2)?;
            let to = GlobalLock(memory) as *mut u16;
            if to.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(text.as_ptr(), to, text.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(memory.0)))
        })();
        let _ = CloseClipboard();
        done?;
    }
    Ok(())
}

pub fn pasted() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let text = (|| {
            let data = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let memory = HGLOBAL(data.0);
            let from = GlobalLock(memory) as *const u16;
            if from.is_null() {
                return None;
            }
            let most = GlobalSize(memory) / 2;
            let text = std::slice::from_raw_parts(from, most);
            let end = text.iter().position(|&c| c == 0).unwrap_or(most);
            let out = String::from_utf16_lossy(&text[..end]);
            let _ = GlobalUnlock(memory);
            Some(out)
        })();
        let _ = CloseClipboard();
        text
    }
}

fn key(key: VIRTUAL_KEY) {
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    // Both together are AltGr, which types letters.
    let (ctrl, shift) = (down(VK_CONTROL) && !down(VK_MENU), down(VK_SHIFT));
    match key {
        VK_ESCAPE => {
            // First the text, then the menu.
            let closes = with(|w| {
                let empty = w.menu.line.text.is_empty();
                if !empty || w.menu.all {
                    w.menu.list_all(false);
                    w.refresh();
                    return false;
                }
                true
            });
            if closes == Some(true) {
                hide();
            }
        }
        VK_RETURN => {
            let how = match (ctrl, shift) {
                (true, true) => How::AsAdmin,
                (true, false) => How::ShowInFolder,
                _ => How::Open,
            };
            if let Some(at) = with(|w| w.menu.selected) {
                pick(at, how);
            }
        }
        VK_OEM_COMMA if ctrl => {
            hide();
            settings::open(None);
        }
        VK_C | VK_X if ctrl => {
            let marked = with(|w| {
                let text = w.menu.line.marked_text();
                if key == VK_X && !text.is_empty() {
                    let (from, to) = w.menu.line.marked();
                    w.menu.line.erase(from, to);
                    w.menu.changed();
                    w.typed();
                }
                text
            });
            if let Some(text) = marked.filter(|t| !t.is_empty()) {
                let _ = copy(&text);
            }
        }
        VK_V if ctrl => {
            if let Some(text) = pasted() {
                with(|w| {
                    w.menu.put(&text);
                    w.typed();
                });
            }
        }
        _ => {
            with(|w| {
                let m = &mut w.menu;
                let rows = m.skin.list().rows() as isize;
                let at = m.selected as isize;
                match key {
                    VK_RIGHT if m.typed().is_empty() && m.toggle_group(m.selected, Some(true)) => {}
                    VK_LEFT if m.typed().is_empty() && m.toggle_group(m.selected, Some(false)) => {}
                    VK_DOWN => m.select(at + 1),
                    VK_UP => m.select(at - 1),
                    VK_NEXT => m.select(at + rows),
                    VK_PRIOR => m.select(at - rows),
                    VK_T if ctrl => return w.next_skin(),
                    _ => match m.line.key(key, ctrl, shift) {
                        Did::Nothing => return,
                        Did::Moved => {}
                        Did::Changed => {
                            m.changed();
                            return w.typed();
                        }
                    },
                }
                w.refresh();
            });
        }
    }
}

enum Hit {
    Row(usize),
    Button(String),
    Text,
    Drag(HWND),
}

fn hit(x: f32, y: f32) -> Option<Hit> {
    with(|w| {
        let m = &w.menu;
        let e = m
            .skin
            .elements
            .iter()
            .rev()
            .find(|e| e.contains(x, y) && (matches!(e.kind, Kind::List | Kind::Search) || !e.action.is_empty()));
        match e {
            Some(e) if e.kind == Kind::List => Hit::Row(m.scroll + ((y - e.rect[1]) / e.row.max(8.0)) as usize),
            Some(e) if e.kind == Kind::Search => Hit::Text,
            Some(e) if !e.action.is_empty() => Hit::Button(e.action.clone()),
            _ => Hit::Drag(w.hwnd),
        }
    })
}

fn click(x: f32, y: f32) {
    match hit(x, y) {
        Some(Hit::Row(at)) => pick(at, How::Open),
        Some(Hit::Button(action)) => match &*action {
            "close" => hide(),
            "next-skin" => key_skin(),
            "settings" => {
                hide();
                settings::open(None);
            }
            // Whatever can be typed: a button "Shut down" is `type:shut down`.
            other => {
                if let Some(place) = other.strip_prefix("open:") {
                    hide();
                    open_place(place);
                } else if let Some(text) = other.strip_prefix("type:") {
                    with(|w| {
                        // Again, it is the way back.
                        if text == ALL {
                            w.menu.list_all(!w.menu.lists_all());
                            return w.refresh();
                        }
                        w.menu.line.clear();
                        w.menu.put(text);
                        w.typed();
                    });
                }
            }
        },
        Some(Hit::Text) => {
            let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
            let hwnd = with(|w| {
                let at = w.menu.letter_at(x);
                w.menu.line.go(at, shift);
                w.menu.selecting = true;
                w.refresh();
                w.hwnd
            });
            if let Some(hwnd) = hwnd {
                unsafe { SetCapture(hwnd) };
            }
        }
        Some(Hit::Drag(hwnd)) => unsafe {
            let _ = ReleaseCapture();
            SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
        },
        None => {}
    }
}

/// What buttons of a skin can open. Only these, as a skin may come from anybody.
const PLACES: [(&str, &str); 21] = [
    ("user", "shell:Profile"),
    ("desktop", "shell:Desktop"),
    ("documents", "shell:Personal"),
    ("pictures", "shell:My Pictures"),
    ("music", "shell:My Music"),
    ("videos", "shell:My Video"),
    ("downloads", "shell:Downloads"),
    ("games", "shell:::{ED228FDF-9EA8-4870-83B1-96B02CFE0D52}"),
    ("recent", "shell:Recent"),
    ("favorites", "shell:Favorites"),
    ("computer", "shell:MyComputerFolder"),
    ("network", "shell:NetworkPlacesFolder"),
    ("connections", "shell:ConnectionsFolder"),
    ("trash", "shell:RecycleBinFolder"),
    ("printers", "shell:PrintersFolder"),
    ("programs", "shell:AppsFolder"),
    ("control", "shell:ControlPanelFolder"),
    ("defaults", "ms-settings:defaultapps"),
    ("settings", "ms-settings:"),
    ("run", "shell:::{2559a1f3-21d7-11d4-bdaf-00c04f60b9f0}"),
    ("help", "https://support.microsoft.com/windows"),
];

/// Its icon. Some places are pages, and have the icon of what they were in the Control Panel.
fn picture_of_place(name: &str) -> Option<apps::Picture> {
    let (_, place) = PLACES.iter().find(|p| p.0 == name)?;
    let of = match name {
        "defaults" => "shell:::{17cd9488-1228-4b2f-88ce-4298e93e0966}",
        "help" => return apps::icon_in(&HSTRING::from("imageres.dll"), -99, 96),
        "settings" => "shell:::{26EE0668-A00A-44D7-9371-BEB064C98683}",
        _ => place,
    };
    apps::icon(of, 96)
}

fn open_place(name: &str) {
    let Some((_, place)) = PLACES.iter().find(|p| p.0 == name) else { return };
    if place.starts_with("shell:::") {
        // Only Explorer knows what to do with these.
        let _ = std::process::Command::new("explorer.exe").arg(place).spawn();
    } else {
        open(place);
    }
}

pub fn open(what: &str) {
    if let Err(e) = perform(Action::File(what.into()), How::Open) {
        complain(&e.to_string());
    }
}

pub fn toggle_panel() {
    with(|w| {
        w.menu.config.panel = !w.menu.config.panel;
        let _ = w.menu.config.save();
        w.build_panels();
    });
}

/// Whether the panel can be dragged to another edge.
pub fn toggle_lock() {
    with(|w| {
        w.menu.config.locked = !w.menu.config.locked;
        let _ = w.menu.config.save();
    });
}

pub fn hide_menu() {
    if with(|w| w.visible) == Some(true) {
        hide();
    }
}

pub fn toggle_autohide() {
    with(|w| {
        w.menu.config.autohide = Some(if w.hides() == Hides::Never { Hides::Always } else { Hides::Never });
        let _ = w.menu.config.save();
        w.build_panels();
    });
}

/// The Windows key and a number: the app at that place of the panel, or another window of it.
fn number(i: usize, another: bool) {
    let Some((item, window)) = with(|w| w.panels.numbered(i)) else { return };
    match (window, item) {
        (Some((window, active)), _) if !another => panel::switch_to(window, active),
        (_, Some(item)) => open(&item),
        (Some((window, _)), None) => {
            let id = with(|w| apps::app_of(HWND(window as _), &w.menu.apps).map(|a| a.id.clone())).flatten();
            if let Some(id) = id {
                open(&format!(r"shell:AppsFolder\{id}"));
            }
        }
        (None, None) => {}
    }
}

/// What a button of the panel does.
pub fn panel_action(action: &str) {
    match action {
        "menu" => match with(|w| w.visible) {
            Some(true) => hide(),
            _ => show(),
        },
        "notifications" => winkey::combine(&[VK_LWIN], VK_A, 1),
        "language" => winkey::combine(&[VK_LWIN], VK_SPACE, 1),
        "show-desktop" => winkey::combine(&[VK_LWIN], VK_D, 1),
        "next-skin" => key_skin(),
        "tasks" => task_manager(),
        a if a.starts_with("widget:") => {
            let open_it = with(|w| {
                let n: usize = a["widget:".len()..].parse().ok()?;
                let open = w.menu.config.widgets.get(n)?.open.clone();
                if open.is_empty() {
                    w.widgets.as_ref()?.again(n);
                }
                Some(open)
            });
            if let Some(what) = open_it.flatten().filter(|o| !o.is_empty()) {
                open(&what);
            }
        }
        "media:open" => {
            if let Some(Some(window)) = with(|w| w.panels.window_that_plays()) {
                panel::switch_to(window, false);
            }
        }
        "media:toggle" | "media:next" | "media:previous" => {
            let button = match action {
                "media:toggle" => Button::Toggle,
                "media:next" => Button::Next,
                _ => Button::Previous,
            };
            with(|w| {
                if let (Some(player), Some(media)) = (&w.player, w.panels.plays()) {
                    player.press(&media.app, button);
                }
            });
        }
        _ => {
            if let Some(n) = action.strip_prefix("desktop:").and_then(|n| n.parse().ok()) {
                desktops::go_to(n);
                with(Window::refresh_panels);
            } else if let Some(place) = action.strip_prefix("open:") {
                open_place(place);
            } else if let Some(text) = action.strip_prefix("type:") {
                show();
                with(|w| {
                    w.menu.put(text);
                    w.typed();
                });
            }
        }
    }
}

/// Opens something, or shows what is in it over its button if it is a folder.
pub fn open_or_show(path: &str, root: &str, panel: usize, over: panel::Hit) {
    let end = path.rsplit('.').next().unwrap_or_default().to_lowercase();
    if path.starts_with("shell:") || matches!(&*end, "lnk" | "exe" | "url") {
        return open(path);
    }
    open_or_show_folder(path, root.to_string(), panel, over);
}

/// From one folder to another.
pub fn go_to_folder(path: &str) {
    if let Some(Some((root, panel, over))) = with(|w| w.panels.folder()) {
        open_or_show_folder(path, root, panel, over);
    }
}

fn open_or_show_folder(path: &str, root: String, panel: usize, over: panel::Hit) {
    let path = path.to_string();
    with(|w| {
        w.opened += 1;
        let (post, turn) = (w.post.clone(), w.opened);
        thread::spawn(move || {
            match folder::read(&path, &root) {
                Some(f) => post.send(Event::Folder(f, panel, over, turn)),
                // Windows knows better what to do with it. That may take as long, so it is done here.
                None => {
                    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                    open(&path);
                    unsafe { CoUninitialize() };
                }
            }
        });
    });
}

/// Reads the jump list of an app and shows it, if nothing else was opened meanwhile.
pub fn read_jumps(ids: Vec<String>, offer: panel::Offer) {
    with(|w| {
        w.opened += 1;
        let (post, turn) = (w.post.clone(), w.opened);
        crate::jumps::read_for(ids, move |lists, late| post.send(Event::Jumps(lists, late, offer.clone(), turn)));
    });
}

/// Whatever is still being read comes too late.
pub fn read_no_more() {
    with(|w| w.opened += 1);
}

/// Asks for a WM_MOUSELEAVE.
pub fn track_leaving(hwnd: HWND) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    let _ = unsafe { TrackMouseEvent(&mut track) };
}

pub fn key_skin() {
    with(|w| {
        w.next_skin();
    });
}

extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let point = || {
        let (x, y) = (lparam.0 as i16 as f32, (lparam.0 >> 16) as i16 as f32);
        with(|w| (x / w.scale, y / w.scale))
    };
    match msg {
        WM_HOTKEY if wparam.0 as i32 >= NUMBERS => number(winkey::number(), wparam.0 as i32 > NUMBERS),
        WM_HOTKEY | WM_SHOW => match with(|w| w.visible) {
            Some(true) if msg == WM_HOTKEY => hide(),
            _ => show(),
        },
        WM_EVENT => {
            if let Some(text) = with(Window::take_events).flatten() {
                unsafe {
                    MessageBoxW(None, &HSTRING::from(text), w!("Turbo Walnut"), MB_ICONINFORMATION | MB_SETFOREGROUND)
                };
            }
        }
        WM_TIMER if wparam.0 == PANEL_TIMER => {
            with(Window::panel_tick);
        }
        WM_TIMER if wparam.0 == SKIN_TIMER => {
            with(Window::change_clothes);
        }
        WM_READY => return LRESULT(with(|_| ()).is_some() as isize),
        WM_TIMER if wparam.0 == FADE_TIMER => {
            with(Window::refresh);
        }
        WM_TIMER if wparam.0 == WATCH_TIMER => {
            with(|w| {
                w.panels.watch(&w.menu.skin);
                if w.panels.listens() {
                    w.read_sounds();
                }
                w.run_panels();
            });
        }
        WM_TIMER if wparam.0 == SLIDE_TIMER => {
            with(|w| {
                w.panels.slide(&w.menu.skin);
                w.run_panels();
            });
        }
        WM_WTSSESSION_CHANGE
            if [WTS_SESSION_UNLOCK, WTS_CONSOLE_CONNECT, WTS_REMOTE_CONNECT].contains(&(wparam.0 as u32)) =>
        {
            winkey::listen_again();
        }
        WM_POWERBROADCAST if wparam.0 as u32 == PBT_APMRESUMEAUTOMATIC => {
            winkey::listen_again();
            return LRESULT(1);
        }
        // Windows shuts down, and keeps the settings of the taskbar as they are now.
        WM_ENDSESSION if wparam.0 != 0 => {
            with(Window::give_back);
        }
        WM_TIMER => {
            with(Window::tick);
        }
        WM_ACTIVATE if wparam.0 as u32 & 0xffff == WA_INACTIVE => hide(),
        WM_KEYDOWN => key(VIRTUAL_KEY(wparam.0 as u16)),
        WM_CHAR => {
            let units = [wparam.0 as u16];
            // Characters beyond the first plane come in two halves, which are left out.
            if let Some(Ok(c)) = char::decode_utf16(units).next()
                && !c.is_control()
            {
                with(|w| {
                    w.menu.put(c.encode_utf8(&mut [0; 4]));
                    w.typed();
                });
            }
        }
        WM_MOUSEMOVE => {
            // Hovering lights things up, and never changes what Enter opens.
            let at = point();
            with(|w| {
                let on = |menu: &Menu| under(&menu.skin.elements, menu.mouse, |_| vec![]);
                let before = on(&w.menu);
                w.menu.mouse = at;
                if let Some((x, _)) = at.filter(|_| w.menu.selecting) {
                    let to = w.menu.letter_at(x);
                    w.menu.line.go(to, true);
                }
                if w.menu.selecting || on(&w.menu) != before {
                    // Not more often than anybody can see. What fades is painted soon in any case.
                    if !w.menu.painter.painted_within(panel::SLIDE) {
                        w.refresh();
                    } else if !w.menu.painter.fades() {
                        unsafe { SetTimer(Some(hwnd), FADE_TIMER, panel::SLIDE, None) };
                    }
                }
            });
            track_leaving(hwnd);
        }
        WM_MOUSELEAVE if panel::NO_MOUSE.get() && wparam.0 == 0 => {}
        WM_MOUSELEAVE => {
            with(|w| {
                if under(&w.menu.skin.elements, w.menu.mouse, |_| vec![]).is_empty() {
                    return w.menu.mouse = None;
                }
                w.menu.mouse = None;
                w.refresh();
            });
        }
        WM_MOUSEWHEEL => {
            let lines = (wparam.0 >> 16) as i16 as isize / 40;
            with(|w| {
                let most = w.menu.items.len().saturating_sub(w.menu.skin.list().rows()) as isize;
                w.menu.scroll = (w.menu.scroll as isize - lines).clamp(0, most.max(0)) as usize;
                w.refresh();
            });
        }
        WM_LBUTTONDOWN => {
            if let Some((x, y)) = point() {
                click(x, y);
            }
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if with(|w| std::mem::take(&mut w.menu.selecting)) == Some(true) && msg == WM_LBUTTONUP {
                let _ = unsafe { ReleaseCapture() };
            }
        }
        WM_LBUTTONDBLCLK => {
            if let Some((x, y)) = point() {
                match hit(x, y) {
                    Some(Hit::Text) => {
                        with(|w| {
                            w.menu.line.mark_all();
                            w.refresh();
                        });
                    }
                    _ => click(x, y),
                }
            }
        }
        // From another Turbo Walnut that was started with --pin.
        WM_COPYDATA => {
            let sent = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
            // While it is in use, nothing would happen. The other one asks again then.
            let free = with(|_| ()).is_some();
            if free && (PIN..=SHOW_SETTINGS).contains(&sent.dwData) && !sent.lpData.is_null() && sent.cbData < 1 << 16 {
                let units: Vec<u16> = (0..sent.cbData as usize / 2)
                    .map(|i| unsafe { (sent.lpData as *const u16).add(i).read_unaligned() })
                    .collect();
                let text = String::from_utf16_lossy(&units);
                match sent.dwData {
                    USE_SKIN => use_skin(&text),
                    SHOW_SETTINGS => settings::open(None),
                    what => pin(&text, what == PIN),
                }
                return LRESULT(1);
            }
        }
        WM_RBUTTONUP => {
            if let Some((x, y)) = point()
                && let Some(Hit::Row(at)) = hit(x, y)
                && with(|w| at < w.menu.items.len()) == Some(true)
            {
                with(|w| {
                    w.menu.select(at as isize);
                    w.refresh();
                });
                offer(hwnd, at);
            }
        }
        // By its key. The mouse was dealt with.
        WM_CONTEXTMENU if lparam.0 == -1 => {
            if let Some(at) = with(|w| w.menu.selected) {
                offer(hwnd, at);
            }
        }
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        // Registered by its name, so it has no constant.
        m if m >= 0xC000 && with(|w| w.shell_hook) == Some(m) => {
            with(|w| {
                if wparam.0 as u32 == HSHELL_WINDOWCREATED
                    && w.menu.config.learn
                    && let Some(app) = apps::started(HWND(lparam.0 as _), &w.menu.apps)
                    && w.menu.memory.opened(&app.id, now())
                {
                    let _ = w.menu.memory.save();
                }
                if wparam.0 as u32 == HSHELL_REDRAW | HSHELL_HIGHBIT {
                    w.panels.flash(lparam.0);
                }
                w.refresh_panels();
            });
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(title: &str) -> Item {
        Item {
            title: title.into(),
            marks: vec![],
            about: String::new(),
            action: Action::File(title.into()),
            private: true,
            depth: 0,
        }
    }

    fn menu(items: &[&str]) -> Menu {
        let mut m = Menu::new(Config::default()).unwrap();
        m.items = items.iter().map(|i| item(i)).collect();
        m.own = m.items.len();
        m
    }

    #[test]
    fn reads_hotkeys() {
        assert_eq!(hotkey("Ctrl + Alt+Space"), Some((MOD_CONTROL | MOD_ALT, VK_SPACE)));
        assert_eq!(hotkey("win+f12"), Some((MOD_WIN, VK_F12)));
        for bad in ["", "a", "ctrl", "ctrl+f25", "ctrl+nope"] {
            assert_eq!(hotkey(bad), None, "{bad}");
        }
    }

    /// The reason for all this.
    #[test]
    fn late_files_leave_the_selection_alone() {
        let mut m = menu(&["a", "a", "b", "c"]);
        m.select(1);
        m.add_files((0..12).map(|i| item(&i.to_string())).collect());
        assert_eq!((m.selected, m.items.len()), (1, 16));
        assert_eq!(m.items[3].title, "c");
        m.select(15);
        m.add_files(vec![]);
        assert_eq!(m.selected, 3);
    }

    #[test]
    fn the_selection_is_always_in_view() {
        let names: Vec<String> = (0..50).map(|i| i.to_string()).collect();
        let mut m = menu(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let rows = m.skin.list().rows();
        for to in [0, 49, 20, 3, 1000, -5] {
            m.select(to);
            assert!(m.scroll <= m.selected && m.selected < m.scroll + rows);
        }
    }

    #[test]
    fn finds_the_letter_under_the_mouse() {
        let mut m = menu(&[]);
        m.put("a😀b wide");
        let x = m.skin.elements.iter().find(|e| e.kind == Kind::Search).unwrap().rect[0];
        assert_eq!((m.letter_at(x - 5.0), m.letter_at(x + 5000.0)), (0, m.line.text.len()));
        let all: Vec<usize> = (0..60).map(|i| m.letter_at(x + i as f32)).collect();
        assert!(all.is_sorted() && all.contains(&1) && all.contains(&2));
    }
}
