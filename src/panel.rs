//! The panel of a skin, in place of the taskbar: one on each screen.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{GetLocaleInfoW, LOCALE_SISO639LANGNAME};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Registry::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::apps::{self, App, Picture};
use crate::flyout::{self, Act, Flyout, Strip};
use crate::folder::{self, Folder};
use crate::jumplist::{Does, JumpList, Row, entry};
use crate::jumps::{Jump, Lists};
use crate::media::Media;
use crate::meter::Meter;
use crate::paint::{Painter, Task, View, busy_part, cells, separators, slots, under};
use crate::pins::{Pins, SEPARATOR};
use crate::results::Item;
use crate::side::{Edge, pack};
use crate::skin::{Align, Element, Fill, Kind, Skin};
use crate::sound::Program;
use crate::tray::{self, Icon};
use crate::widget::{self, Widget};
use crate::window::{self, WM_MOUSELEAVE, clock, track_leaving, transfer, with};
use crate::{desktops, drop, glass, issai, takeover};

const CLASS: PCWSTR = w!("TurboWalnut-panel");
/// One line at the edge of the screen that brings a hidden panel back.
const EDGE: PCWSTR = w!("TurboWalnut-edge");
/// Bars are made to have all in its place on a screen this wide.
const BAR_LONG: f32 = 1280.0;
const SPACE: PCWSTR = w!("TurboWalnut-space");
const POPUP: PCWSTR = w!("TurboWalnut-popup");
/// Between two looks at where the mouse is, and between two steps of sliding.
pub const WATCH: u32 = 100;
pub const SLIDE: u32 = 15;
const STEP: f32 = 0.14;
/// How long the mouse may be away before a panel hides.
const PATIENCE: Duration = Duration::from_millis(450);
/// How long it has to rest on something to be told about it.
const REST: Duration = Duration::from_millis(350);
/// On the way from what is pinned up to its previews are the buttons of windows. They only count
/// once the mouse stops there.
const CROSSING: Duration = Duration::from_millis(250);
/// How long tips and previews stay after the mouse left, which is the time to get to them.
const GRACE: Duration = Duration::from_millis(400);
/// How long the mouse has to be on a preview until the window is shown in its place.
const PEEK: Duration = Duration::from_millis(200);
const PEEK_AT_DESKTOP: Duration = Duration::from_millis(500);
/// How long the volume is shown after the wheel.
const TOLD: Duration = Duration::from_millis(1200);
/// How long one that hides comes out for when a window wants attention.
const CALL: Duration = Duration::from_secs(4);
/// How old what is known of the volume of programs may be.
const HEARD: Duration = Duration::from_secs(1);
/// Of previews, in units of the skin, and the least they are wide.
const PREVIEW: [f32; 2] = [230.0, 140.0];
const NARROW: f32 = 110.0;
const MARGIN: f32 = 4.0;
/// The least a window button is wide before those of an app become one.
const CRAMPED: f32 = 84.0;
/// The same for how high it is, where they are one below the other.
const FLAT: f32 = 22.0;
/// The button that closes a window.
const CROSS: f32 = 20.0;

thread_local! {
    /// Tests send the mouse without there being one.
    pub static NO_MOUSE: Cell<bool> =
        Cell::new(cfg!(debug_assertions) && std::env::var_os("WALNUT_NO_MOUSE").is_some());
}

#[derive(Clone, Copy, PartialEq)]
struct Screen {
    monitor: isize,
    rect: RECT,
    dpi: u32,
}

struct Panel {
    hwnd: HWND,
    /// Of a bar, which looks like something else than the taskbar.
    skin: Option<Rc<Skin>>,
    edge: HWND,
    screen: Screen,
    at: Edge,
    /// The side and the place that windows keep free.
    room: Cell<Option<(u32, RECT)>>,
    /// Where it is when all of it is there.
    rect: RECT,
    painter: Painter,
    elements: Vec<Element>,
    scale: f32,
    /// How much of its height is over the windows, in pixels, and whether what is behind it is blurred.
    over: i32,
    blur: bool,
    /// How much of it is there, from 0 to 1, and whether it is to be.
    there: f32,
    wanted: bool,
    /// Something fills the screen.
    covered: bool,
    /// Another window reaches into its place.
    crowded: bool,
    mouse: Option<(f32, f32)>,
    pressed: bool,
    left_at: Option<Instant>,
    /// A window wants attention, so it is there until then.
    called: Option<Instant>,
    /// Serials of the pictures its painter has.
    pictures: HashMap<String, u64>,
}

/// What the mouse can be on.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Action(String),
    Pinned(usize),
    /// The window, and whether it is the active one.
    Window(isize, bool),
    Tray(String),
    Nothing,
}

impl Hit {
    /// The same place, even if the window there became the active one.
    pub fn same(&self, other: &Hit) -> bool {
        matches!((self, other), (Hit::Window(a, _), Hit::Window(b, _)) if a == b) || self == other
    }
}

/// What the mouse is on in the drawer or the previews.
enum Inside {
    Tray(String),
    Window(isize),
    Close(isize),
    /// Of a flyout, and only while the button is let go.
    Act(Act),
    /// Of a jump list.
    Offer(Does),
    Folder(folder::Inside),
}

#[derive(Clone, PartialEq)]
enum What {
    Tip(String),
    Previews(Vec<Task>, Strip),
    Drawer,
    Flyout(Flyout),
    Folder(Folder),
    Jumps(JumpList),
}

struct Popup {
    hwnd: HWND,
    painter: Painter,
    what: Option<What>,
    panel: usize,
    rect: RECT,
    /// How it looks, before anything was left out for the frame.
    style: Option<Element>,
    elements: Vec<Element>,
    mouse: Option<(f32, f32)>,
    pressed: bool,
    /// What it tells about, and when the mouse left both.
    over: Hit,
    left: Instant,
    /// The window of the preview the mouse is on, and since when.
    on: Option<(isize, Instant)>,
    peeking: Option<isize>,
    /// The slider that is being moved.
    grabbed: Option<usize>,
    /// Its painter has pictures of a bar.
    of_bar: bool,
    /// Where what is below the previews is.
    strip: [f32; 4],
    /// The first row of a folder, and how high the screen is in units of the skin.
    scroll: usize,
    room: f32,
    /// What it is over, on the screen.
    anchor: RECT,
    thumbnails: Vec<isize>,
    /// Previews there is room for.
    fitting: usize,
    pictures: HashMap<String, u64>,
}

/// Room that windows leave free along an edge of a screen, with nothing in it.
struct Space {
    hwnd: HWND,
    edge: Edge,
    room: RECT,
}

impl Space {
    fn new(edge: Edge, room: RECT) -> Result<Self> {
        let space = Self { hwnd: make(SPACE, WINDOW_EX_STYLE(0))?, edge, room };
        let mut data = space.data();
        unsafe {
            SHAppBarMessage(ABM_NEW, &mut data);
            SHAppBarMessage(ABM_SETPOS, &mut data);
        }
        Ok(space)
    }

    fn data(&self) -> APPBARDATA {
        let size = size_of::<APPBARDATA>() as u32;
        APPBARDATA { cbSize: size, hWnd: self.hwnd, uEdge: side_of(self.edge), rc: self.room, ..Default::default() }
    }
}

impl Drop for Space {
    fn drop(&mut self) {
        unsafe {
            SHAppBarMessage(ABM_REMOVE, &mut self.data());
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn side_of(edge: Edge) -> u32 {
    match edge {
        Edge::Bottom => ABE_BOTTOM,
        Edge::Top => ABE_TOP,
        Edge::Left => ABE_LEFT,
        Edge::Right => ABE_RIGHT,
    }
}

/// The part of a screen along an edge.
fn strip(all: RECT, edge: Edge, thick: i32) -> RECT {
    match edge {
        Edge::Bottom => RECT { top: all.bottom - thick, ..all },
        Edge::Top => RECT { bottom: all.top + thick, ..all },
        Edge::Left => RECT { right: all.left + thick, ..all },
        Edge::Right => RECT { left: all.right - thick, ..all },
    }
}

#[derive(Default)]
pub struct Panels {
    /// Those in place of the taskbar first, and then bars.
    list: Vec<Panel>,
    /// How the bar at the top looks, if there is one, and how large somebody wants it.
    pub bar: Option<Rc<Skin>>,
    pub bar_size: f32,
    /// Whether the taskbar is replaced too.
    pub taskbar: bool,
    /// How far windows stay away from the edges, in pixels at 100 %, and what does that.
    pub gap: f32,
    /// The menu was opened with the button of a bar, and is there.
    pub menu_of_bar: bool,
    spaces: Vec<Space>,
    popup: Option<Popup>,
    /// Where all of them are.
    pub edge: Edge,
    /// The button is down where there is nothing, and where they were then.
    gripped: Option<Edge>,
    /// The windows that are shown, with the screen each is on.
    tasks: Vec<(Task, isize)>,
    /// The place of all windows, also of those on other desktops, by their keys.
    order: Vec<(isize, String)>,
    /// Whether the first ones were put into the order of what is pinned.
    arranged: bool,
    pins: Pins,
    /// For how many of them, and icons of the tray, there is room.
    laid_out: (Vec<bool>, usize),
    /// When the volume was shown.
    told: Option<Instant>,
    /// The names of what is pinned, and which app each is, or empty.
    names: Vec<String>,
    targets: Vec<String>,
    /// The app of each window, by its key.
    programs: HashMap<String, String>,
    /// What programs are called, for those that were asked about, and apps of the Store.
    called: HashMap<String, String>,
    flashing: HashSet<isize>,
    icons: Vec<Icon>,
    marks: HashMap<isize, tray::Mark>,
    desktop: usize,
    language: String,
    hooks: Vec<HWINEVENTHOOK>,
    /// How large somebody wants them.
    pub size: f32,
    /// The screen the menu is on.
    menu_on: Option<isize>,
    /// A menu of a panel is open, so the mouse may be elsewhere.
    pub busy: bool,
    hides: Hides,
    resting: Option<(usize, Hit, Instant)>,
    /// It was clicked, so there is nothing more to tell about it.
    quiet: bool,
    /// The desktop is seen through all windows.
    peeks: bool,
    dragged: Option<isize>,
    /// The same for what is pinned, by its place.
    pulled: Option<usize>,
    /// An icon of the tray, on its way into the drawer or out of it.
    carried: Option<String>,
    /// It was put elsewhere, so letting go is not a click.
    moved: bool,
    /// Counts the icons that were read.
    pictures: usize,
    /// Of the jump list that is open.
    offer: Option<Offer>,
    /// Those of them that panels show, for new painters.
    kept: HashMap<String, Option<Picture>>,
    pub meter: Meter,
    /// The flyout that is open or on its way, and where it goes.
    wants: Option<(flyout::About, usize, Hit)>,
    /// All that plays, what is likely meant first.
    media: Vec<Media>,
    /// Programs that can be heard, and when that was asked for.
    sounds: Vec<Program>,
    asked: Option<Instant>,
    /// Commands of the user, and what they said last.
    widgets: Vec<Widget>,
    says: Vec<String>,
    /// What was painted last.
    painted: Option<Seen>,
}

/// Whether it is there, what the mouse is on, where a light follows it, and its button.
type SeenPanel = (bool, Vec<(usize, Option<usize>)>, Option<i32>, bool);

/// All that a picture depends on.
#[derive(PartialEq)]
struct Seen {
    now: crate::paint::Now,
    panels: Vec<SeenPanel>,
    tasks: Vec<(Task, isize)>,
    icons: Vec<(String, u64, bool)>,
    badges: Vec<u64>,
    running: Vec<bool>,
    menu_on: Option<isize>,
    desktop: usize,
    language: String,
    drawer: bool,
    dragging: bool,
    pictures: usize,
    busy: Vec<f32>,
    memory: f32,
    media: Option<Media>,
    says: Vec<String>,
}

pub fn register() -> Result<()> {
    type Procedure = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    let all: [(PCWSTR, Procedure); 4] =
        [(CLASS, procedure), (EDGE, edge_procedure), (POPUP, popup_procedure), (SPACE, space_procedure)];
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        for (name, procedure) in all {
            RegisterClassW(&WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: name,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            });
        }
    }
    Ok(())
}

fn make(class: PCWSTR, style: WINDOW_EX_STYLE) -> Result<HWND> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let style = style | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(style, class, w!(""), WS_POPUP, 0, 0, 1, 1, None, None, Some(instance), None)?;
        // Stays when a window is shown in place of all others.
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_EXCLUDED_FROM_PEEK, &TRUE as *const _ as *const c_void, 4);
        Ok(hwnd)
    }
}

impl Panels {
    pub fn of_size(size: f32) -> Self {
        Self { size, bar_size: 1.0, ..Self::default() }
    }

    /// Makes one for each screen.
    pub fn build(&mut self, skin: &Skin, hides: Hides, edge: Edge) {
        self.clear();
        self.edge = edge;
        self.hides = hides;
        if self.pins.items.is_empty() {
            self.pins = Pins::load();
        }
        self.pins.look();
        let taskbars = screens().into_iter().filter(|_| self.taskbar && skin.panel.is_some()).map(|s| (s, None));
        let bars = screens().into_iter().filter_map(|s| Some((s, Some(self.bar.clone()?))));
        for (screen, own) in taskbars.chain(bars) {
            if let Ok(p) = Panel::new(screen) {
                self.list.push(Panel { skin: own, ..p });
            }
        }
        self.fit(skin);
        self.settle();
        self.lay_out(skin);
        self.popup = Popup::new().ok();
        let mut events = vec![EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_SHOW];
        if hides == Hides::Overlapped {
            events.extend([EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND]);
        }
        for event_id in events {
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            self.hooks.push(unsafe { SetWinEventHook(event_id, event_id, None, Some(event), 0, 0, flags) });
        }
        self.decide();
        self.refresh(skin);
    }

    pub fn clear(&mut self) {
        if std::mem::take(&mut self.peeks) {
            live_preview(None, HWND::default());
        }
        for hook in self.hooks.drain(..) {
            let _ = unsafe { UnhookWinEvent(hook) };
        }
        for p in self.list.drain(..) {
            p.give_room_back();
            drop::refuse(p.hwnd);
            drop::refuse(p.edge);
            unsafe {
                let _ = DestroyWindow(p.hwnd);
                let _ = DestroyWindow(p.edge);
            }
        }
        if let Some(p) = self.popup.take() {
            let _ = unsafe { DestroyWindow(p.hwnd) };
        }
        self.spaces.clear();
        (self.resting, self.dragged, self.busy, self.painted) = (None, None, false, None);
        (self.pulled, self.carried, self.wants, self.gripped) = (None, None, None, None);
    }

    /// Puts all of them to another edge. Windows get out of the way once they stay there.
    pub fn move_to(&mut self, skin: &Skin, edge: Edge) {
        self.edge = edge;
        self.arrange(skin);
    }

    /// The same panels in another skin.
    pub fn wear(&mut self, skin: &Skin) {
        for painter in self.list.iter_mut().map(|p| &mut p.painter).chain(self.popup.iter_mut().map(|p| &mut p.painter))
        {
            painter.skin_changed();
        }
        self.arrange(skin);
    }

    fn arrange(&mut self, skin: &Skin) {
        self.close_popup();
        (self.painted, self.resting) = (None, None);
        self.fit(skin);
        for p in &mut self.list {
            (p.mouse, p.pressed) = (None, false);
            if p.there > 0.0 {
                p.there = 1.0;
            }
            p.put_edge();
        }
        self.lay_out(skin);
        self.paint(skin);
    }

    /// Gives each its place. A bar is at the top, or at the bottom if the taskbar is there. One at the side
    /// begins below it.
    fn fit(&mut self, skin: &Skin) {
        let pins = separators(&self.pins.items);
        let bar_edge = if self.taskbar && self.edge == Edge::Top { Edge::Bottom } else { Edge::Top };
        let mut taken: Vec<(isize, i32)> = Vec::new();
        for p in self.list.iter_mut().rev() {
            let own = p.skin.clone();
            let Some(panel) = &own.as_deref().unwrap_or(skin).panel else { continue };
            let mut room = p.screen.rect;
            if own.is_some() {
                p.arrange(panel, bar_edge, &pins, self.bar_size, room);
                let r = p.bar();
                taken.push((p.screen.monitor, r.bottom - r.top));
                continue;
            }
            if self.edge.is_side() {
                room.top += taken.iter().find(|t| t.0 == p.screen.monitor).map_or(0, |t| t.1);
            }
            p.arrange(panel, self.edge, &pins, self.size, room);
        }
    }

    /// Bars look like something else now.
    pub fn dress_bars(&mut self, skin: &Skin) {
        for p in self.list.iter_mut().filter(|p| p.skin.is_some()) {
            p.skin = self.bar.clone();
            p.painter.skin_changed();
        }
        if let Some(p) = self.popup.as_mut().filter(|p| p.of_bar) {
            p.painter.skin_changed();
        }
        self.arrange(skin);
    }

    /// The skin of a panel, which is that of the taskbar if it has none of its own.
    fn skin_of(&self, n: usize) -> Option<Rc<Skin>> {
        self.list.get(n)?.skin.clone()
    }

    fn is_bar(&self, n: usize) -> bool {
        self.list.get(n).is_some_and(|p| p.skin.is_some())
    }

    /// Whether it is on the main screen, or the first one of its kind.
    fn is_main(&self, n: usize) -> bool {
        n == 0 || self.is_bar(n) && !self.is_bar(n - 1)
    }

    /// Windows stay away from the edges of the screen, and from what is there.
    pub fn space_out(&mut self) {
        let mut wanted: Vec<(Edge, RECT)> = Vec::new();
        for screen in screens().into_iter().filter(|_| self.gap > 0.0) {
            let gap = (self.gap * screen.dpi as f32 / 96.0).round() as i32;
            for edge in Edge::ALL {
                let there = |p: &&Panel| p.screen.monitor == screen.monitor && p.at == edge && p.room.get().is_some();
                let mine = self.list.iter().filter(there).map(|p| {
                    let r = p.bar();
                    if edge.is_side() { r.right - r.left } else { r.bottom - r.top }
                });
                let theirs = if self.taskbar { 0 } else { takeover::thick(screen.monitor, edge) };
                wanted.push((edge, strip(screen.rect, edge, mine.fold(theirs, i32::max) + gap)));
            }
        }
        // All windows are told about it, which takes a while.
        if self.spaces.iter().map(|s| (s.edge, s.room)).ne(wanted.iter().copied()) {
            self.spaces.clear();
            self.spaces = wanted.into_iter().filter_map(|(edge, room)| Space::new(edge, room).ok()).collect();
        }
    }

    /// They stay where they are now.
    pub fn settle(&mut self) {
        for p in &self.list {
            if self.hides == Hides::Never || p.skin.is_some() { p.keep_room() } else { p.give_room_back() }
        }
        self.space_out();
    }

    /// The edge somebody drags them to, if it is another one.
    fn dragged_to(&self, n: usize, mouse: POINT) -> Option<Edge> {
        self.gripped?;
        let own = self.list.get(n)?;
        let screen = self.list.iter().map(|p| p.screen.rect).find(|r| inside(r, mouse)).unwrap_or(own.screen.rect);
        let [w, h] = own.size();
        edge_at(mouse, screen, self.edge, if self.edge.is_side() { w } else { h })
    }

    /// A screen came, went or changed.
    pub fn outdated(&self) -> bool {
        let there = |bar: bool| self.list.iter().filter(move |p| p.skin.is_some() == bar).map(|p| p.screen);
        let all = screens();
        self.taskbar && there(false).ne(all.iter().copied()) || self.bar.is_some() && there(true).ne(all)
    }

    /// Something plays, or no longer does.
    pub fn set_media(&mut self, skin: &Skin, media: Vec<Media>) {
        let other = self.media.is_empty() != media.is_empty();
        self.media = media;
        if other {
            self.lay_out(skin);
        }
    }

    fn lay_out(&mut self, skin: &Skin) {
        self.laid_out = (separators(&self.pins.items), self.keys(true).len());
        for p in &mut self.list {
            let own = p.skin.clone();
            let Some(panel) = &own.as_deref().unwrap_or(skin).panel else { continue };
            let size = p.size().map(|v| v as f32 / p.scale);
            // Those that are only bars are made for the top already.
            p.elements = match own.as_deref().filter(|s| s.is_bar()) {
                Some(_) => panel.laid_out(size[0], !self.media.is_empty()),
                None => panel.arranged(p.at, size, !self.media.is_empty(), &self.laid_out.0),
            };
            pack(&mut p.elements, p.at, &self.laid_out.0, self.laid_out.1);
            widget::place(&mut p.elements, &self.widgets, &self.says);
        }
    }

    /// With `same`, they still say what they did.
    pub fn set_widgets(&mut self, all: &[Widget], same: bool) {
        self.widgets = all.to_vec();
        if !same {
            self.says = vec![String::new(); all.len()];
        }
    }

    /// A command said something. True if it is something new.
    pub fn set_says(&mut self, skin: &Skin, n: usize, text: String) -> bool {
        let Some(says) = self.says.get_mut(n).filter(|s| **s != text) else { return false };
        *says = text;
        self.lay_out(skin);
        true
    }

    /// The app whose buttons a panel has.
    pub fn plays(&self) -> Option<&Media> {
        self.media.first()
    }

    /// Of what plays, one after the other.
    pub fn window_that_plays(&self) -> Option<isize> {
        let first = self.media.first()?;
        self.tasks.iter().map(|t| &t.0).find(|t| self.is_playing(first, t)).map(|t| t.window)
    }

    fn is_playing(&self, media: &Media, t: &Task) -> bool {
        let own = |id: String| id.eq_ignore_ascii_case(&media.app);
        self.programs.get(&t.icon).is_some_and(|p| media.is_of(p))
            || apps::id_of_window(HWND(t.window as _)).is_some_and(own)
    }

    /// Whether to ask who can be heard, which is known by the time the previews open.
    pub fn listens(&mut self) -> bool {
        let popup = self.popup.as_ref();
        let open = popup.is_some_and(|p| matches!(p.what, Some(What::Previews(..))) && p.grabbed.is_none());
        let soon = self.resting.as_ref().is_some_and(|(_, hit, _)| match hit {
            Hit::Window(..) => true,
            Hit::Pinned(i) => self.windows_of(*i).next().is_some(),
            _ => false,
        });
        let old = self.asked.is_none_or(|a| a.elapsed() >= HEARD);
        let ask = (open || soon && !self.quiet) && old;
        if ask {
            self.asked = Some(Instant::now());
        }
        ask
    }

    pub fn set_sounds(&mut self, sounds: Vec<Program>) {
        if self.popup.as_ref().is_none_or(|p| p.grabbed.is_none()) {
            self.sounds = sounds;
        }
    }

    /// What there is below the previews of an app.
    fn strip_of(&self, t: &Task) -> Strip {
        let program = self.programs.get(&t.icon).filter(|p| !p.is_empty());
        let heard = |s: &&Program| Some(&apps::app_of_program(&s.file)) == program;
        Strip {
            media: self.media.iter().find(|m| self.is_playing(m, t)).cloned(),
            sound: self.sounds.iter().find(heard).cloned(),
        }
    }

    pub fn set_menu_on(&mut self, monitor: Option<isize>) {
        self.menu_on = monitor;
        self.menu_of_bar &= monitor.is_some();
    }

    /// A window wants attention. One that hides comes out for it, but only the first time.
    pub fn flash(&mut self, window: isize) {
        let hwnd = HWND(window as _);
        if unsafe { GetForegroundWindow() } == hwnd || !self.flashing.insert(window) || !is_task(hwnd) {
            return;
        }
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }.0 as isize;
        let mode = tasks_on();
        let mains: Vec<bool> = (0..self.list.len()).map(|n| self.is_main(n)).collect();
        for (n, p) in self.list.iter_mut().enumerate() {
            if p.hides(self.hides) && !p.covered && shows_all(mode, mains[n]) | (p.screen.monitor == monitor) {
                (p.wanted, p.called, p.there) = (true, Some(Instant::now() + CALL), p.there.max(STEP / 2.0));
            }
        }
    }

    /// Where the panel of a screen is once it is there, without what is over the windows.
    pub fn place_on(&self, monitor: isize) -> Option<(RECT, Edge)> {
        let right = |p: &&Panel| p.screen.monitor == monitor && p.skin.is_some() == self.menu_of_bar;
        self.list.iter().find(right).map(|p| (p.bar(), p.at))
    }

    /// Finds the program of what is pinned.
    pub fn set_programs(&mut self, apps: &[App]) {
        let store = |item: &String| item.strip_prefix(r"shell:AppsFolder\").map(str::to_string);
        let name = |item: &String| match store(item) {
            _ if item == SEPARATOR => None,
            Some(id) => apps.iter().find(|a| a.id == id).map(|a| a.title.clone()),
            None => Path::new(item).file_stem().map(|n| n.to_string_lossy().into_owned()),
        };
        self.called = apps
            .iter()
            .filter(|a| !a.program().contains('\\'))
            .map(|a| (a.program().to_lowercase(), a.title.clone()))
            .collect();
        self.names = self.pins.items.iter().map(|p| name(p).unwrap_or_default()).collect();
        let target = |file: &String| {
            if let Some(id) = store(file) {
                let app = apps.iter().find(|a| a.id == id);
                return Some(app.map_or_else(|| apps::package_of_id(&id), App::program));
            }
            if file.to_lowercase().ends_with(".exe") {
                return Some(file.clone());
            }
            let name = Path::new(file).file_stem()?.to_string_lossy().to_lowercase();
            let app = apps.iter().find(|a| a.title.to_lowercase() == name)?;
            Some(app.program())
        };
        self.targets = self.pins.items.iter().map(|f| target(f).unwrap_or_default().to_lowercase()).collect();
    }

    /// The windows of what is pinned at a place.
    fn windows_of(&self, pinned: usize) -> impl Iterator<Item = &Task> {
        let target = self.targets.get(pinned).filter(|t| !t.is_empty());
        self.tasks.iter().map(|t| &t.0).filter(move |t| target.is_some() && self.programs.get(&t.icon) == target)
    }

    /// Reads what is open, and paints. Costs nothing while no panel is there.
    pub fn refresh(&mut self, skin: &Skin) {
        self.cover();
        // Nobody watches one that is always there, and it has to go too.
        self.decide();
        // Seen, also while no panel is there.
        self.flashing.remove(&(unsafe { GetForegroundWindow() }.0 as isize));
        if !self.list.iter().any(|p| p.there > 0.0) {
            return;
        }
        self.read_tasks();
        self.icons = tray::icons();
        self.desktop = desktops::current().unwrap_or_else(desktops_by_registry).0;
        self.language = language();
        // Some take as much room as they need.
        if self.laid_out != (separators(&self.pins.items), self.keys(true).len()) {
            self.lay_out(skin);
        }
        self.paint(skin);
        self.paint_popup(skin);
    }

    /// Nothing of a panel is to be seen where a window fills the screen.
    fn cover(&mut self) {
        let front = unsafe { GetForegroundWindow() };
        let mut open: Vec<HWND> = Vec::new();
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut open as *mut _ as isize)) };
        let hides = self.hides;
        for p in &mut self.list {
            // Also a film on one screen while something is done on another.
            let on = |h: HWND| unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }.0 as isize == p.screen.monitor;
            let first = open.iter().copied().find(|&h| on(h) && !unsafe { IsIconic(h) }.as_bool() && is_task(h));
            let covered = fills(front, &p.screen) || first.is_some_and(|h| fills(h, &p.screen));
            if covered != p.covered || !unsafe { IsWindowVisible(p.edge) }.as_bool() && !covered {
                p.covered = covered;
                // Nothing else brings back one that is always there.
                p.wanted |= !covered && !p.hides(hides);
                p.put_edge();
            }
            if hides == Hides::Overlapped {
                let bar = p.bar();
                p.crowded = open.iter().any(|&h| reaches_into(h, &bar));
            }
        }
    }

    fn read_tasks(&mut self) {
        let active = unsafe { GetForegroundWindow() }.0 as isize;
        let mut open: Vec<HWND> = Vec::new();
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut open as *mut _ as isize)) };
        open.retain(|&h| is_task(h));
        self.order.retain(|(w, key)| {
            let h = HWND(*w as _);
            unsafe { IsWindow(Some(h)) }.as_bool() && window_key(h) == *key
        });
        let order = &self.order;
        self.programs.retain(|key, _| order.iter().any(|o| o.1 == *key));
        // Those that are new, the oldest first. Windows come front to back.
        let known: HashSet<isize> = self.order.iter().map(|o| o.0).collect();
        let mut new: Vec<HWND> = open.iter().rev().copied().filter(|h| !known.contains(&(h.0 as isize))).collect();
        new.sort_by_cached_key(|&h| apps::start_of_window(h));
        for h in new {
            let (key, app) = (window_key(h), apps::app_of_window(h));
            let at = place_for(&app, self.order.iter().map(|o| self.programs.get(&o.1).map_or("", |a| a)));
            self.order.insert(at, (h.0 as isize, key.clone()));
            self.programs.insert(key, app);
        }
        if !self.arranged && !self.targets.is_empty() {
            self.arranged = true;
            let (programs, targets) = (&self.programs, &self.targets);
            self.order.sort_by_key(|o| {
                let app = programs.get(&o.1).filter(|a| !a.is_empty());
                targets.iter().position(|t| Some(t) == app).unwrap_or(usize::MAX)
            });
        }
        let place: HashMap<isize, usize> = self.order.iter().enumerate().map(|(i, o)| (o.0, i)).collect();
        open.sort_by_key(|h| place.get(&(h.0 as isize)).copied());
        let marks = tray::marks();
        self.tasks = open
            .into_iter()
            .map(|h| {
                let window = h.0 as isize;
                let task = Task {
                    window,
                    title: title(h),
                    icon: window_key(h),
                    active: window == active,
                    minimized: unsafe { IsIconic(h) }.as_bool(),
                    flashing: self.flashing.contains(&window),
                    progress: marks.get(&window).filter(|m| m.state != 0).map(|m| (m.progress, m.state)),
                    badge: marks.get(&window).filter(|m| m.badge.is_some()).map(|_| format!("badge:{window}")),
                    count: 1,
                };
                (task, unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }.0 as isize)
            })
            .collect();
        let all = &self.tasks;
        self.marks = marks;
        self.flashing.retain(|f| all.iter().any(|t| t.0.window == *f));
    }

    fn keys(&self, promoted: bool) -> Vec<String> {
        self.icons.iter().filter(|i| i.promoted == promoted).map(Icon::key).collect()
    }

    /// The app of what is pinned at a place.
    pub fn app_of_pin<'a>(&self, i: usize, apps: &'a [App]) -> Option<&'a App> {
        let (item, name, target) = (self.pins.items.get(i)?, self.names.get(i)?, self.targets.get(i)?);
        let id = item.strip_prefix(r"shell:AppsFolder\");
        let by_name = |a: &&App| id.map_or(a.title.eq_ignore_ascii_case(name), |id| a.id == id);
        apps.iter().find(by_name).or_else(|| apps.iter().find(|a| !target.is_empty() && a.program() == *target))
    }

    fn drawer_open(&self) -> bool {
        self.popup.as_ref().is_some_and(|p| p.what == Some(What::Drawer))
    }

    fn paint(&mut self, skin: &Skin) {
        let shows_app = self.list.iter().any(|p| p.elements.iter().any(|e| e.text.contains("{app}")));
        let program = self
            .tasks
            .iter()
            .map(|t| &t.0)
            .find(|t| t.active && shows_app)
            .and_then(|t| self.programs.get(&t.icon))
            .cloned();
        let app = program.map_or(String::new(), |p| self.called.entry(p).or_insert_with_key(|p| name_of(p)).clone());
        let mode = tasks_on();
        let running: Vec<bool> = (0..self.pins.items.len()).map(|i| self.windows_of(i).next().is_some()).collect();
        let (tray, drawer) = (self.keys(true), self.drawer_open());
        let of_pinned = self.pulled.is_some() && self.list.first().is_some_and(|p| joined(&p.elements));
        let dragging = self.dragged.is_some() || of_pinned;
        let mut badges: Vec<u64> = self.marks.values().map(|m| m.serial).collect();
        badges.sort();
        let count = |n: usize, e: &Element| match e.kind {
            Kind::Pinned => separators(&self.pins.items),
            Kind::Tray => vec![false; tray.len()],
            _ => vec![false; self.buttons_on(n).len()],
        };
        let mains: Vec<bool> = (0..self.list.len()).map(|n| self.is_main(n)).collect();
        let active = self.tasks.iter().map(|t| &t.0).find(|t| t.active);
        let window = active.map_or("", |t| &t.title);
        let panels = (self.list.iter().enumerate())
            .map(|(n, p)| {
                let on = under(&p.elements, p.mouse, |e| count(n, e));
                let glows = on.iter().any(|(e, part)| p.elements[*e].glow && part.is_some());
                (p.there > 0.0, on, p.mouse.filter(|_| glows).map(|m| m.0 as i32 / 2), p.pressed)
            })
            .collect();
        let seen = Seen {
            now: clock(),
            panels,
            tasks: self.tasks.clone(),
            icons: self.icons.iter().map(|i| (i.key(), i.serial, i.promoted)).collect(),
            badges,
            running: running.clone(),
            menu_on: self.menu_on,
            desktop: self.desktop,
            language: self.language.clone(),
            drawer,
            dragging,
            pictures: self.pictures,
            busy: self.meter.past.iter().copied().collect(),
            memory: self.meter.memory,
            media: self.media.first().cloned(),
            says: self.says.clone(),
        };
        if self.painted.as_ref() == Some(&seen) {
            return;
        }
        // Usually nothing but the meter is another one.
        let only_busy =
            self.painted.take().is_some_and(|old| Seen { busy: seen.busy.clone(), memory: seen.memory, ..old } == seen);
        self.painted = Some(seen);
        let busy: Vec<f32> = self.meter.past.iter().copied().collect();
        let on_popup = self.popup.as_ref().map_or(usize::MAX, |p| p.panel);
        let mut places = Vec::new();
        for (n, p) in self.list.iter_mut().enumerate().filter(|(_, p)| p.there > 0.0) {
            let own = p.skin.clone();
            let skin = own.as_deref().unwrap_or(skin);
            let shown = shown_on(&self.tasks, mode, mains[n], p.screen.monitor);
            let (open, rest) = share_out(shown, &self.programs, &self.targets, &p.elements);
            let tasks = buttons(rest, &self.programs, &p.elements);
            let dark = p.elements.iter().any(|e| e.kind == Kind::Tray && e.dark_icons);
            add_pictures(&mut p.painter, &mut p.pictures, &self.icons, dark);
            for (w, m) in self.marks.iter().filter(|(_, m)| m.badge.is_some()) {
                add_picture(&mut p.painter, &mut p.pictures, format!("badge:{w}"), m.serial, &m.badge);
            }
            let view = View {
                mouse: p.mouse,
                now: clock(),
                pressed: p.pressed,
                menu_open: self.menu_on == Some(p.screen.monitor) && p.skin.is_some() == self.menu_of_bar,
                desktop: self.desktop,
                pinned: &self.pins.items,
                running: &running,
                open: &open,
                tasks: &tasks,
                tray: &tray,
                drawer_open: drawer && on_popup == n,
                language: &self.language,
                dragging,
                busy: &busy,
                memory: self.meter.memory,
                media: self.media.first(),
                window,
                app: &app,
                ..Default::default()
            };
            let part = busy_part(&p.elements);
            if only_busy && part.is_none() {
                continue;
            }
            let part = part.filter(|_| only_busy);
            let (w, h) = (p.rect.right - p.rect.left, p.rect.bottom - p.rect.top);
            if p.painter.resize(w, h).is_ok() && p.painter.paint_part(skin, &p.elements, &view, p.scale, part).is_ok() {
                part.map_or_else(|| p.put(), |part| p.put_part(part));
            }
            if let Some(e) = p.elements.iter().find(|e| e.kind == Kind::Tray).filter(|_| places.is_empty()) {
                places = tray.iter().cloned().zip(cells(e, tray.len()).iter().map(|c| p.on_screen(c))).collect();
            }
        }
        // The icons are where they were.
        if !only_busy {
            tray::set_places(places);
        }
    }

    /// Icons that no panel has yet.
    pub fn missing(&self) -> Vec<String> {
        let wanted = self.pins.items.iter().filter(|i| *i != SEPARATOR).chain(self.tasks.iter().map(|t| &t.0.icon));
        let new = |of: &&String| self.list.iter().any(|p| p.there > 0.0 && !p.painter.has_icon(of));
        let mut out: Vec<String> = wanted.filter(new).cloned().collect();
        if let Some(p) = &self.popup
            && let Some(What::Folder(f)) = &p.what
        {
            // Those that are seen, and a few more.
            let icons = f.items.iter().skip(p.scroll).take(20).filter_map(Item::icon);
            out.extend(icons.filter(|i| !p.painter.has_icon(i)));
        }
        if let Some(p) = &self.popup
            && let Some(What::Jumps(list)) = &p.what
        {
            out.extend(list.icons().filter(|i| !p.painter.has_icon(i)));
        }
        out
    }

    pub fn add_icon(&mut self, of: &str, icon: &Option<Picture>) {
        self.pictures += 1;
        let shown = |of: &String| self.pins.items.contains(of) || self.tasks.iter().any(|t| t.0.icon == *of);
        self.kept.retain(|k, _| shown(k));
        if shown(&of.to_string()) {
            self.kept.insert(of.into(), icon.clone());
        }
        let popup = self.popup.iter_mut().map(|p| &mut p.painter);
        for painter in self.list.iter_mut().map(|p| &mut p.painter).chain(popup) {
            painter.add_icon(of.into(), icon.clone());
        }
    }

    /// Whether nothing is open or on its way.
    pub fn rests(&self) -> bool {
        !self.moves() && !self.pulls() && self.popup.as_ref().is_none_or(|p| p.what.is_none())
    }

    /// See `paint::start_over`. Nothing of it is to be seen.
    pub fn renew(&mut self) {
        let painters = self.list.iter_mut().map(|p| (&mut p.painter, &mut p.pictures));
        for (painter, pictures) in painters.chain(self.popup.iter_mut().map(|p| (&mut p.painter, &mut p.pictures))) {
            let Ok(new) = Painter::new() else { continue };
            *painter = new;
            pictures.clear();
            for (of, icon) in &self.kept {
                painter.add_icon(of.clone(), icon.clone());
            }
        }
        self.painted = None;
    }

    // ---- coming and going

    /// Brings the panel of a screen, and is true if it was not there.
    pub fn reveal(&mut self, monitor: isize) {
        for p in self.list.iter_mut().filter(|p| p.screen.monitor == monitor) {
            (p.wanted, p.left_at) = (true, None);
            // Only what is there gets painted, and that has to be before anybody sees it.
            p.there = p.there.max(STEP / 2.0);
        }
    }

    /// What each panel should do. Called again and again while one is there.
    fn decide(&mut self) {
        let mut mouse = POINT::default();
        let _ = unsafe { GetCursorPos(&mut mouse) };
        let popup = self.popup.as_ref().filter(|p| p.what.is_some()).map(|p| (p.panel, p.rect, p.mouse));
        let pulls = self.pulls();
        for (n, p) in self.list.iter_mut().enumerate() {
            let on_popup = popup.is_some_and(|(of, rect, on)| of == n && (on.is_some() || inside(&rect, mouse)));
            let near = inside(&p.rect, mouse) && p.wanted || on_popup;
            p.called = p.called.filter(|until| *until > Instant::now());
            let needed = near
                || self.busy
                || pulls
                || p.called.is_some()
                || self.menu_on == Some(p.screen.monitor) && !self.menu_of_bar;
            p.wanted = stays(p.wanted, p.hides(self.hides), p.covered, needed, &mut p.left_at, Instant::now());
        }
    }

    fn pulls(&self) -> bool {
        self.dragged.is_some() || self.pulled.is_some() || self.carried.is_some() || self.gripped.is_some()
    }

    /// True while anything still moves.
    pub fn slide(&mut self, skin: &Skin) -> bool {
        if self.list.iter().any(|p| p.painter.fades()) {
            self.painted = None;
            self.paint(skin);
        }
        if self.popup.as_ref().is_some_and(|p| p.what.is_some() && p.painter.fades()) {
            self.paint_popup(skin);
        }

        let mut moves = false;
        for p in &mut self.list {
            let to = if p.wanted { 1.0 } else { 0.0 };
            if p.there != to {
                p.there = if p.wanted { (p.there + STEP).min(1.0) } else { (p.there - STEP).max(0.0) };
                p.put();
                moves |= p.there != to;
            }
        }
        moves
    }

    pub fn moves(&self) -> bool {
        let popup = self.popup.as_ref().is_some_and(|p| p.what.is_some() && p.painter.fades());
        let slides = |p: &Panel| p.wanted != (p.there == 1.0) || p.there != 0.0 && p.there != 1.0;
        popup || self.list.iter().any(|p| slides(p) || p.there > 0.0 && p.painter.fades())
    }

    fn is_there(&self) -> bool {
        self.list.iter().any(|p| p.wanted || p.there > 0.0)
    }

    /// Whether the mouse has to be watched. Not for one that is always there while the mouse is elsewhere.
    pub fn watches(&self) -> bool {
        let open = self.popup.as_ref().is_some_and(|p| p.what.is_some());
        open || self.resting.is_some() || self.list.iter().any(|p| p.hides(self.hides) && (p.wanted || p.there > 0.0))
    }

    pub fn watch(&mut self, skin: &Skin) {
        self.decide();
        let gone =
            self.popup.as_ref().is_some_and(|p| p.what.is_some() && self.list.get(p.panel).is_none_or(|l| !l.wanted));
        if gone {
            self.close_popup();
        }
        let closed = |p: &Popup| match &p.what {
            Some(What::Previews(all, _)) => {
                all.iter().any(|t| !unsafe { IsWindowVisible(HWND(t.window as _)) }.as_bool())
            }
            _ => false,
        };
        if self.popup.as_ref().is_some_and(closed) {
            self.refresh(skin);
        }
        self.close_if_left();
        self.follow(skin);
    }

    // ---- tips, previews and the drawer

    /// The drawer or a flyout, which stay until something else is clicked.
    fn stays_open(&self) -> bool {
        self.popup
            .as_ref()
            .is_some_and(|p| matches!(p.what, Some(What::Drawer | What::Flyout(_) | What::Folder(_) | What::Jumps(_))))
    }

    /// Which flyout something opens.
    fn flyout_of(&self, hit: &Hit) -> Option<flyout::About> {
        match hit {
            Hit::Action(a) if a == "volume" => Some(flyout::About::Sound),
            Hit::Action(a) if a == "network" => Some(flyout::About::Network),
            Hit::Action(a) if a == "calendar" => Some(flyout::About::Calendar),
            Hit::Tray(key) => self.icons.iter().find(|i| i.key() == *key)?.about(),
            _ => None,
        }
    }

    /// Opens one as soon as it was read, or closes it. True if it has to be read.
    pub fn toggle_flyout(&mut self, about: flyout::About, panel: usize, over: Hit) -> bool {
        let was = self.wants.take().is_some_and(|w| w.0 == about);
        self.close_popup();
        if !was {
            self.quiet = true;
            self.wants = Some((about, panel, over));
        }
        !was
    }

    pub fn flyout_about(&self) -> Option<flyout::About> {
        let grabbed = self.popup.as_ref().is_some_and(|p| p.grabbed.is_some());
        self.wants.as_ref().filter(|_| !grabbed).map(|w| w.0)
    }

    /// It was read.
    pub fn show_flyout(&mut self, skin: &Skin, new: Flyout) {
        let Some((about, panel, over)) = self.wants.clone() else { return };
        let what = What::Flyout(new);
        let Some(popup) = self.popup.as_ref().filter(|p| p.grabbed.is_none()) else { return };
        if !matches!(&what, What::Flyout(f) if f.about == about) || popup.what.as_ref() == Some(&what) {
            return;
        }
        let mouse = popup.mouse;
        self.open_popup(skin, panel, what, &over);
        // What it belongs to may be gone.
        let Some(p) = self.popup.as_mut().filter(|p| p.what.is_some()) else { return };
        p.mouse = mouse;
        self.wants = Some((about, panel, over));
        self.paint_popup(skin);
    }

    /// The folder that is pinned and where, if one is open.
    pub fn folder(&self) -> Option<(String, usize, Hit)> {
        let p = self.popup.as_ref()?;
        let Some(What::Folder(f)) = &p.what else { return None };
        Some((f.root.clone(), p.panel, p.over.clone()))
    }

    /// Whether the folder that is open is of this button.
    fn folder_open_on(&self, hit: &Hit) -> bool {
        self.popup.as_ref().is_some_and(|p| matches!(p.what, Some(What::Folder(_))) && p.over == *hit)
    }

    /// Over the button it was opened from, or in place of the one before.
    pub fn show_folder(&mut self, skin: &Skin, new: Folder, panel: usize, over: &Hit) {
        let Some(popup) = &mut self.popup else { return };
        let same = matches!(&popup.what, Some(What::Folder(f)) if f.path == new.path);
        if !same {
            popup.scroll = 0;
        }
        self.wants = None;
        self.quiet = true;
        self.open_popup(skin, panel, What::Folder(new), over);
    }

    /// The wheel over what is open: further down in a folder, or another month.
    fn roll(&mut self, skin: &Skin, by: f32) -> Option<Act> {
        let own = self.skin_of(self.popup.as_ref()?.panel);
        let skin = own.as_deref().unwrap_or(skin);
        let popup = self.popup.as_mut()?;
        let style = &skin.panel.as_ref()?.popup;
        match &mut popup.what {
            Some(What::Flyout(f)) if f.about == flyout::About::Calendar => {
                Some(Act::Month(if by > 0.0 { -1 } else { 1 }))
            }
            Some(What::Flyout(f)) => {
                let (x, y) = popup.mouse?;
                let act = f.turn(x, y, by * 0.02)?;
                let frame = popup.elements.first().cloned()?;
                popup.elements = [frame].into_iter().chain(f.elements(style)).collect();
                self.paint_popup(skin);
                Some(act)
            }
            Some(What::Folder(f)) => {
                let last = f.last_scroll(style, popup.room);
                popup.scroll = if by > 0.0 { popup.scroll.saturating_sub(3) } else { (popup.scroll + 3).min(last) };
                let frame = popup.elements.first().cloned()?;
                popup.elements = [frame].into_iter().chain(f.elements(style, popup.room, popup.scroll)).collect();
                self.paint_popup(skin);
                None
            }
            _ => self.turn(skin, by * 0.02),
        }
    }

    /// Opens one by itself over the start button, if a panel is there and nothing else is open.
    pub fn announce(&mut self, skin: &Skin, new: Flyout) -> bool {
        let Some(panel) = self.list.iter().position(|p| p.there == 1.0) else { return false };
        if self.stays_open() || self.busy || self.menu_on.is_some() {
            return false;
        }
        self.wants = Some((new.about, panel, Hit::Action("menu".into())));
        self.show_flyout(skin, new);
        true
    }

    /// Moves the slider that was taken to where the mouse is.
    fn slide_level(&mut self, skin: &Skin) -> Option<Act> {
        let own = self.skin_of(self.popup.as_ref()?.panel);
        let skin = own.as_deref().unwrap_or(skin);
        let popup = self.popup.as_mut()?;
        let (row, x) = (popup.grabbed?, popup.mouse?.0);
        let rect = popup.strip;
        let style = &skin.panel.as_ref()?.popup;
        let act = match &mut popup.what {
            Some(What::Flyout(f)) => {
                let act = f.slide(row, x)?;
                let frame = popup.elements.first().cloned()?;
                popup.elements = [frame].into_iter().chain(f.elements(style)).collect();
                act
            }
            Some(What::Previews(_, strip)) => strip.slide(rect, x)?,
            _ => return None,
        };
        self.heard(style);
        self.paint_popup(skin);
        Some(act)
    }

    /// The volume below previews is another one now, which does not have to be read first.
    fn heard(&mut self, style: &Element) {
        let Some(popup) = &mut self.popup else { return };
        let Some(What::Previews(_, strip)) = &popup.what else { return };
        let new = strip.elements(style, popup.strip);
        let from = popup.elements.len().saturating_sub(new.len());
        popup.elements.splice(from.., new);
        if let Some(p) = &strip.sound
            && let Some(known) = self.sounds.iter_mut().find(|s| s.file == p.file)
        {
            *known = p.clone();
        }
    }

    /// The wheel over previews is for the volume of their app.
    fn turn(&mut self, skin: &Skin, by: f32) -> Option<Act> {
        let own = self.skin_of(self.popup.as_ref()?.panel);
        let skin = own.as_deref().unwrap_or(skin);
        let Some(What::Previews(_, strip)) = &mut self.popup.as_mut()?.what else { return None };
        let act = strip.change(by)?;
        self.heard(&skin.panel.as_ref()?.popup);
        self.paint_popup(skin);
        Some(act)
    }

    /// Clicks elsewhere close what stays open.
    fn close_if_left(&mut self) {
        let pressed = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(key.0 as i32) } != 0;
        // Both are asked, as each forgets about clicks once it was.
        let (left, right) = (pressed(VK_LBUTTON), pressed(VK_RBUTTON));
        if !self.stays_open() || !(left || right) {
            return;
        }
        let mut mouse = POINT::default();
        let _ = unsafe { GetCursorPos(&mut mouse) };
        let on_popup = self.carried.is_some()
            || self.popup.as_ref().is_some_and(|p| p.grabbed.is_some() || inside(&p.rect, mouse));
        if !on_popup && !self.list.iter().any(|p| inside(&p.rect, mouse)) {
            self.close_popup();
        }
    }

    /// What there is to tell about something.
    fn about(&self, panel: usize, hit: &Hit) -> Option<What> {
        let shown = |t: &Task| Task {
            active: false,
            minimized: false,
            flashing: false,
            progress: None,
            badge: None,
            ..t.clone()
        };
        match hit {
            Hit::Action(a) if a == "tasks" => Some(What::Tip(self.meter.about())),
            // All of it, if it does not fit.
            Hit::Action(a) if a.starts_with("widget:") => {
                let n: usize = a["widget:".len()..].parse().ok()?;
                self.says.get(n).filter(|s| !s.is_empty()).cloned().map(What::Tip)
            }
            Hit::Action(a) if a.starts_with("media:") => {
                self.media.first().map(Media::about).filter(|t| !t.is_empty()).map(What::Tip)
            }
            Hit::Window(w, _) => {
                let windows: Vec<Task> = self.group_of(panel, *w).into_iter().map(shown).collect();
                let strip = self.strip_of(windows.first()?);
                Some(What::Previews(windows, strip))
            }
            Hit::Pinned(i) => {
                let windows: Vec<Task> = self.windows_of(*i).map(shown).collect();
                let name = || self.names.get(*i).filter(|n| !n.is_empty()).cloned().map(What::Tip);
                match windows.first().map(|t| self.strip_of(t)) {
                    Some(strip) => Some(What::Previews(windows, strip)),
                    None => name(),
                }
            }
            Hit::Tray(key) => {
                self.icons.iter().find(|i| i.key() == *key && !i.tip.is_empty()).map(|i| What::Tip(i.tip.clone()))
            }
            _ => None,
        }
    }

    /// Tips and previews go where the mouse goes.
    /// How loud it is now, where the mouse is. Not over something that is open.
    fn say_volume(&mut self, skin: &Skin, hwnd: HWND, level: f32) {
        let Some(n) = self.list.iter().position(|p| p.hwnd == hwnd) else { return };
        let open = self.popup.as_ref().and_then(|p| p.what.as_ref());
        if open.is_some_and(|w| !matches!(w, What::Tip(_))) {
            return;
        }
        let tip = What::Tip(format!("Volume: {} %", (level * 100.0).round()));
        let hit = self.hit(n);
        self.open_popup(skin, n, tip, &hit);
        self.told = Some(Instant::now());
    }

    /// The windows a button stands for: those of its app, if it has them.
    fn windows_on(&self, n: usize, hit: &Hit) -> Vec<isize> {
        match hit {
            Hit::Window(window, _) => self.windows_at(n, *window),
            Hit::Pinned(i) if self.list.get(n).is_some_and(|p| joined(&p.elements)) => {
                self.windows_of(*i).map(|t| t.window).collect()
            }
            _ => vec![],
        }
    }

    fn follow(&mut self, skin: &Skin) {
        self.peek_at_desktop();
        // The volume stays there for a moment.
        if let Some(told) = self.told {
            if told.elapsed() < TOLD {
                return;
            }
            self.told = None;
            return self.close_popup();
        }
        if self.stays_open() || self.busy || self.pulls() || self.menu_on.is_some() {
            return;
        }
        let Some(popup) = &mut self.popup else { return };
        let over = popup.what.is_some().then(|| (popup.panel, popup.over.clone()));
        if over.is_some() && popup.mouse.is_some() {
            popup.look();
            return self.keep_up(skin);
        }
        let Some((panel, hit, since)) = self.resting.clone() else {
            if over.is_some() && popup.left.elapsed() >= GRACE {
                popup.close();
            }
            return;
        };
        if self.quiet {
            return;
        }
        if over.as_ref().is_some_and(|(n, h)| *n == panel && h.same(&hit)) {
            return self.keep_up(skin);
        }
        if since.elapsed() < rest(over.as_ref().map(|o| &o.1), &hit) {
            return;
        }
        match self.about(panel, &hit) {
            Some(what) => self.open_popup(skin, panel, what, &hit),
            None => self.close_popup(),
        }
    }

    /// While the mouse rests on what shows the desktop.
    fn peek_at_desktop(&mut self) {
        let on = |(_, hit, since): &(usize, Hit, Instant)| {
            *hit == Hit::Action("show-desktop".into()) && since.elapsed() >= PEEK_AT_DESKTOP
        };
        let wanted = !self.quiet && self.resting.as_ref().is_some_and(on);
        if wanted != self.peeks {
            self.peeks = wanted;
            let below = self.list.first().map_or(HWND::default(), |p| p.hwnd);
            live_preview(wanted.then_some(Peek::Desktop), below);
        }
    }

    /// Windows come and go, and change their titles.
    fn keep_up(&mut self, skin: &Skin) {
        let Some(popup) = self.popup.as_ref().filter(|p| p.grabbed.is_none()) else { return };
        let (panel, over, mouse) = (popup.panel, popup.over.clone(), popup.mouse);
        let new = self.about(panel, &over);
        if popup.what == new {
            return;
        }
        match new {
            // The last window was closed.
            Some(What::Tip(_)) | None if mouse.is_some() => self.close_popup(),
            Some(what) => {
                self.open_popup(skin, panel, what, &over);
                if let Some(p) = &mut self.popup {
                    p.mouse = mouse;
                }
                self.paint_popup(skin);
            }
            None => self.close_popup(),
        }
    }

    pub fn close_popup(&mut self) {
        self.wants = None;
        if let Some(p) = &mut self.popup {
            p.close();
        }
    }

    /// Until the mouse goes to something else.
    fn hush(&mut self) {
        self.close_popup();
        self.quiet = true;
    }

    fn rect_of(&self, panel: usize, hit: &Hit) -> Option<[f32; 4]> {
        let p = self.list.get(panel)?;
        let find = |kind: Kind| p.elements.iter().find(move |e| e.kind == kind);
        match hit {
            Hit::Action(a) => {
                // There may be several, and one of them was clicked.
                let on = |e: &&Element| p.mouse.is_some_and(|(x, y)| e.contains(x, y));
                let all = || p.elements.iter().filter(|e| e.action == *a);
                all().find(on).or_else(|| all().next()).map(|e| e.rect)
            }
            Hit::Pinned(i) => slots(find(Kind::Pinned)?, &separators(&self.pins.items)).get(*i).copied(),
            Hit::Window(w, _) => {
                let tasks = self.buttons_on(panel);
                let at = tasks.iter().position(|t| t.window == *w)?;
                slots(find(Kind::Windows)?, &vec![false; tasks.len()]).get(at).copied()
            }
            Hit::Tray(key) => {
                let keys = self.keys(true);
                cells(find(Kind::Tray)?, keys.len()).get(keys.iter().position(|k| k == key)?).copied()
            }
            // Where the mouse is.
            Hit::Nothing => p.mouse.map(|(x, y)| if p.at.is_side() { [0.0, y, 1.0, 1.0] } else { [x, 0.0, 1.0, 1.0] }),
        }
    }

    fn open_popup(&mut self, skin: &Skin, panel: usize, mut what: What, over: &Hit) {
        let own = self.skin_of(panel);
        let skin = own.as_deref().unwrap_or(skin);
        // Pictures of two skins may have the same names.
        if let Some(p) = self.popup.as_mut().filter(|p| p.of_bar != own.is_some()) {
            p.of_bar = own.is_some();
            p.painter.skin_changed();
        }
        let of = |p: &crate::skin::Panel| {
            let own = match what {
                What::Tip(_) => &p.tip,
                What::Previews(..) => &p.previews,
                What::Jumps(_) => &p.jumps,
                _ => &None,
            };
            own.clone().unwrap_or(p.popup.clone())
        };
        let Some(style) = skin.panel.as_ref().map(of) else { return };
        let Some(anchor) = self.rect_of(panel, over) else { return self.close_popup() };
        let drawer = self.keys(false).len();
        let Some(p) = self.list.get(panel) else { return };
        let mut anchor = p.on_screen(&anchor);
        let (scale, screen, bar, edge) = (p.scale, p.screen.rect, p.rect, p.at);
        let Some(popup) = &mut self.popup else { return };
        // It stays where it is while the mouse goes about in it.
        if popup.what.is_some() && popup.panel == panel && popup.over == *over && matches!(over, Hit::Action(_)) {
            anchor = popup.anchor;
        }
        let room = match edge {
            Edge::Bottom => bar.top - screen.top,
            Edge::Top => screen.bottom - bar.bottom,
            Edge::Left | Edge::Right => screen.bottom - screen.top,
        };
        (popup.anchor, popup.room) = (anchor, room as f32 / scale);
        popup.clear();
        let high = style.size * 1.9;
        let mut frame = Element { kind: Kind::Shape, text: String::new(), hover: None, ..style.clone() };
        (frame.hover_image, frame.mark_image, frame.selected_image) = (None, None, None);
        let mut inner =
            Element { image: None, hover_image: None, mark_image: None, selected_image: None, ..style.clone() };
        inner = Element { fill: None, bevel: None, inner_bevel: None, stroke: None, ..inner };
        let mut previews = vec![];
        let mut more = vec![];
        let size = match &mut what {
            What::Tip(text) => {
                // Programs put several lines in there.
                let lines = text.lines().count().max(1) as f32;
                let wide = text.lines().map(|l| popup.painter.measure(skin, &style, l)).fold(0.0, f32::max);
                let size = [(wide + 18.0).min(460.0), high + (lines - 1.0) * style.size * 1.35];
                (inner.kind, inner.text) = (Kind::Text, text.clone());
                inner.rect = [9.0, 0.0, size[0] - 14.0, size[1]];
                size
            }
            What::Previews(tasks, strip) => {
                let margin = style.inset.map_or(MARGIN, |i| i[0]);
                let beside = if edge.is_side() { bar.right - bar.left } else { 0 };
                let room = (screen.right - screen.left - beside) as f32 / scale;
                let (size, cells) = preview_cells(tasks.len(), room, high, margin);
                inner.kind = Kind::Windows;
                inner.rect = [margin, margin, size[0] - margin * 2.0, high];
                inner.inset = None;
                (inner.row, inner.gap, inner.icon) = (cells[0][2], CROSS, 16.0);
                (inner.hover, inner.mark) = (None, None);
                for &rect in &cells {
                    let hover = style.hover.clone();
                    let hover_image = style.hover_image.clone();
                    let cell = Element { kind: Kind::Shape, rect, hover, hover_image, ..inner.clone() };
                    more.push(Element { text: String::new(), ..cell });
                }
                more.push(inner.clone());
                for [x, y, w, _] in &cells {
                    if style.mark_image.is_some() {
                        let rect = [x + w - 22.0, y + (high - 17.0) / 2.0 + 1.0, 17.0, 17.0];
                        let (action, mark_image) = ("close".into(), style.mark_image.clone());
                        let hover_image = style.selected_image.clone();
                        let close = Element { kind: Kind::Button, rect, action, mark_image, ..inner.clone() };
                        more.push(Element { hover_image, slice: None, ..close });
                        continue;
                    }
                    more.push(Element {
                        kind: Kind::Button,
                        rect: [x + w - CROSS, *y, CROSS, high],
                        text: "\u{d7}".into(),
                        align: Align::Center,
                        hover: Some(Fill::One("#c03030".into())),
                        size: style.size * 1.3,
                        action: "close".into(),
                        ..inner.clone()
                    });
                }
                popup.fitting = cells.len();
                previews = tasks.iter().map(|t| t.window).zip(cells).collect();
                popup.strip = [margin, size[1] - margin, size[0] - margin * 2.0, strip.high()];
                more.extend(strip.elements(&style, popup.strip));
                [size[0], size[1] + strip.high()]
            }
            What::Drawer => {
                let columns = drawer.clamp(1, 6) as f32;
                let rows = drawer.max(1).div_ceil(6) as f32;
                inner = Element { bevel: style.bevel.clone(), bevel_width: 1.0, ..inner };
                inner.kind = Kind::Tray;
                inner.rect = [7.0, 7.0, columns * style.row, rows * style.row];
                [columns * style.row + 14.0, rows * style.row + 14.0]
            }
            What::Flyout(f) => {
                more = f.elements(&style);
                f.size()
            }
            What::Folder(f) => {
                popup.scroll = popup.scroll.min(f.last_scroll(&style, popup.room));
                more = f.elements(&style, popup.room, popup.scroll);
                f.size(&style, popup.room)
            }
            What::Jumps(list) => {
                // Not up to the edge of the screen.
                list.fit(&style, popup.room - 12.0);
                more = list.elements(&style, |e, text| popup.painter.measure(skin, e, text));
                frame.selected = None;
                list.size(&style)
            }
        };
        frame.rect = [0.0, 0.0, size[0], size[1]];
        popup.style = Some(style.clone());
        popup.elements = vec![frame];
        popup.elements.extend(if more.is_empty() { vec![inner] } else { more });
        let [w, h] = size.map(|s| (s * scale).round() as i32);
        let (x, y) = beside(edge, anchor, bar, screen, [w, h], (3.0 * scale) as i32);
        popup.rect = RECT { left: x, top: y, right: x + w, bottom: y + h };
        popup.panel = panel;
        popup.over = over.clone();
        popup.what = Some(what);
        self.paint_popup(skin);
        let Some(popup) = &mut self.popup else { return };
        glass::blur(popup.hwnd, &popup.painter, RECT { left: 0, top: 0, right: w, bottom: h }, style.blur);
        unsafe {
            let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
            let _ = SetWindowPos(popup.hwnd, Some(HWND_TOPMOST), x, y, w, h, flags);
            // At once, or what it showed before would be seen for a moment.
            let dc = GetDC(Some(popup.hwnd));
            let _ = BitBlt(dc, 0, 0, w, h, Some(popup.painter.dc()), 0, 0, SRCCOPY);
            ReleaseDC(Some(popup.hwnd), dc);
            for (window, cell) in previews {
                popup.show_preview(HWND(window as _), &cell, scale, high);
            }
        }
    }

    fn paint_popup(&mut self, skin: &Skin) {
        let own = self.popup.as_ref().and_then(|p| self.skin_of(p.panel));
        let skin = own.as_deref().unwrap_or(skin);
        let keys = self.keys(false);
        let Some(popup) = self.popup.as_mut().filter(|p| p.what.is_some()) else { return };
        let Some(scale) = self.list.get(popup.panel).map(|p| p.scale) else { return };
        // With dark letters, what is behind them is light.
        let color = popup.style.as_ref().and_then(|s| s.color.as_deref()).and_then(crate::tweak::rgba);
        let dark = color.is_some_and(|[r, g, b, _]| r as u32 + g as u32 + b as u32 <= 3 * 110);
        add_pictures(&mut popup.painter, &mut popup.pictures, &self.icons, dark);
        let tasks = match &popup.what {
            // Only so many fit.
            Some(What::Previews(t, _)) => &t[..t.len().min(popup.fitting)],
            _ => &[],
        };
        let (items, selected) = match &popup.what {
            Some(What::Folder(f)) => (&f.items[..], usize::MAX),
            _ => (&[][..], 0),
        };
        let view = View {
            mouse: popup.mouse,
            pressed: popup.pressed,
            tray: &keys,
            tasks,
            items,
            selected,
            scroll: popup.scroll,
            ..Default::default()
        };
        // What closes a window is only there with the mouse on its preview.
        let on = popup.on.map(|o| o.0);
        for (n, e) in popup.elements.iter_mut().filter(|e| e.action == "close" && e.mark_image.is_some()).enumerate() {
            e.image = e.mark_image.clone().filter(|_| on.is_some() && tasks.get(n).map(|t| t.window) == on);
        }
        let (w, h) = (popup.rect.right - popup.rect.left, popup.rect.bottom - popup.rect.top);
        if popup.painter.resize(w, h).is_ok() {
            let _ = popup.painter.paint(skin, &popup.elements, &view, scale);
            let _ = unsafe { InvalidateRect(Some(popup.hwnd), None, false) };
        }
    }

    pub fn toggle_drawer(&mut self, skin: &Skin, panel: usize) {
        if self.drawer_open() {
            self.close_popup();
        } else {
            self.open_popup(skin, panel, What::Drawer, &Hit::Action("drawer".into()));
        }
        self.paint(skin);
    }

    /// The jump list of an app over its button.
    pub fn show_jumps(&mut self, skin: &Skin, lists: Lists, late: bool, offer: Offer) {
        // Somebody closed it meanwhile.
        if late && !self.popup.as_ref().is_some_and(|p| matches!(p.what, Some(What::Jumps(_)))) {
            return;
        }
        let (list, jumps) = JumpList::new(lists, offer.item.as_deref(), offer.lower.clone());
        (self.wants, self.quiet) = (None, true);
        self.open_popup(skin, offer.panel, What::Jumps(list), &offer.hit);
        self.offer = Some(Offer { jumps, ..offer });
    }

    // ---- the mouse

    fn point(&mut self, hwnd: HWND, at: Option<(i32, i32)>, pressed: bool) -> Option<usize> {
        let n = self.list.iter().position(|p| p.hwnd == hwnd)?;
        let p = &mut self.list[n];
        // Its beginning may still be out of the screen.
        let (left, top) = (p.shown().left, p.shown().top);
        p.mouse = at.map(|(x, y)| ((x + left) as f32 / p.scale, (y + top) as f32 / p.scale));
        p.pressed = pressed;
        let hit = self.hit(n);
        let over = self.popup.as_ref().filter(|p| p.what.is_some()).map(|p| &p.over);
        match &mut self.resting {
            Some((of, was, since)) if *of == n && was.same(&hit) => {
                if rest(over, &hit) == CROSSING {
                    *since = Instant::now();
                }
            }
            None if hit == Hit::Nothing => {}
            resting => {
                *resting = (hit != Hit::Nothing).then(|| (n, hit, Instant::now()));
                self.quiet = false;
                if let Some(p) = &mut self.popup {
                    p.left = Instant::now();
                }
            }
        }
        Some(n)
    }

    fn hit(&self, n: usize) -> Hit {
        let p = &self.list[n];
        let Some((x, y)) = p.mouse else { return Hit::Nothing };
        let live = |e: &&Element| {
            e.contains(x, y) && (matches!(e.kind, Kind::Pinned | Kind::Windows | Kind::Tray) || !e.action.is_empty())
        };
        let Some(e) = p.elements.iter().rev().find(live) else { return Hit::Nothing };
        let on =
            |rects: Vec<[f32; 4]>| rects.iter().position(|[l, t, w, h]| x >= *l && x < l + w && y >= *t && y < t + h);
        let hit = match e.kind {
            Kind::Pinned => on(slots(e, &separators(&self.pins.items))).map(Hit::Pinned),
            Kind::Windows => {
                let tasks = self.buttons_on(n);
                on(slots(e, &vec![false; tasks.len()])).map(|i| Hit::Window(tasks[i].window, tasks[i].active))
            }
            Kind::Tray => {
                let keys = self.keys(true);
                on(cells(e, keys.len())).map(|i| Hit::Tray(keys[i].clone()))
            }
            _ => Some(Hit::Action(e.action.clone())),
        };
        hit.unwrap_or(Hit::Nothing)
    }

    /// The window buttons of a panel.
    fn buttons_on(&self, n: usize) -> Vec<Task> {
        let Some(p) = self.list.get(n) else { return vec![] };
        buttons(self.apart(n, p), &self.programs, &p.elements)
    }

    /// The windows on a panel that are not of what is pinned, if those are one button.
    fn apart(&self, n: usize, p: &Panel) -> Vec<Task> {
        let shown = shown_on(&self.tasks, tasks_on(), self.is_main(n), p.screen.monitor);
        share_out(shown, &self.programs, &self.targets, &p.elements).1
    }

    /// The windows of a button, which are all of an app where there is little room.
    fn group_of(&self, n: usize, window: isize) -> Vec<&Task> {
        let Some(p) = self.list.get(n) else { return vec![] };
        let all = || self.tasks.iter().map(|t| &t.0);
        let Some(one) = all().find(|t| t.window == window) else { return vec![] };
        let shown = self.apart(n, p);
        let program = self.programs.get(&one.icon).filter(|p| !p.is_empty());
        if program.is_none() || !cramped(shown.len(), &p.elements) {
            return vec![one];
        }
        let here = |t: &&Task| shown.iter().any(|s| s.window == t.window);
        all().filter(here).filter(|t| self.programs.get(&t.icon) == program).collect()
    }

    /// Moves what is being dragged to where the mouse is.
    fn pull(&mut self, n: usize, to: &Hit) {
        fn shift<T>(all: &mut Vec<T>, from: usize, to: usize) {
            if from < all.len() && to < all.len() {
                let one = all.remove(from);
                all.insert(to, one);
            }
        }
        match (self.pulled, self.dragged, to) {
            (Some(from), _, &Hit::Pinned(to)) if from != to => {
                shift(&mut self.pins.items, from, to);
                shift(&mut self.names, from, to);
                shift(&mut self.targets, from, to);
                (self.pulled, self.moved) = (Some(to), true);
            }
            (_, Some(window), &Hit::Window(other, _)) if window != other => {
                let group = |w| self.group_of(n, w).iter().map(|t| t.window).collect::<Vec<_>>();
                let (from, to) = (group(window), group(other));
                if !from.contains(&other) && shift_all(&mut self.order, &from, &to) {
                    self.moved = true;
                    self.read_tasks();
                }
            }
            _ => {}
        }
    }

    /// What was pinned to the taskbar of Windows may be other things now.
    pub fn look_at_pins(&mut self) -> bool {
        self.is_there() && self.pins.look()
    }

    /// The place of what is pinned already, by its item, or the app it is of.
    pub fn place_of(&self, item: &str, app: Option<&App>) -> Option<usize> {
        let program = app.map(App::program).filter(|p| !p.is_empty());
        let of_app = |i: usize| {
            program.is_some()
                && self.targets.get(i) == program.as_ref()
                && app.map(|a| a.title.to_lowercase()) == self.names.get(i).map(|n| n.to_lowercase())
        };
        (0..self.pins.items.len()).find(|&i| self.pins.items[i].eq_ignore_ascii_case(item) || of_app(i))
    }

    /// Whether an app is pinned, by its program.
    pub fn shows(&self, program: &str) -> bool {
        !program.is_empty() && self.targets.iter().any(|t| t == program)
    }

    pub fn pin(&mut self, item: &str, on: bool) {
        if on { self.pins.add(item) } else { self.pins.remove(item) }
    }

    fn is_separator(&self, i: usize) -> bool {
        self.pins.items.get(i).is_some_and(|i| i == SEPARATOR)
    }

    pub fn pinned(&self, i: usize) -> Option<String> {
        self.pins.items.get(i).cloned()
    }

    /// What is pinned at a place, and the window a click goes to if it has one already.
    fn pinned_at(&self, i: usize) -> Option<(String, Option<(isize, bool)>)> {
        let item = self.pins.items.get(i).filter(|i| *i != SEPARATOR)?;
        Some((item.clone(), next_of(self.windows_of(i))))
    }

    /// What the Windows key and a number are for: first what is pinned, then the other apps in
    /// their order. What to open it by, unless only its windows are known, and which of those is next.
    pub fn numbered(&mut self, i: usize) -> (Option<String>, Option<(isize, bool)>) {
        self.read_tasks();
        self.of_number(i)
    }

    fn of_number(&self, i: usize) -> (Option<String>, Option<(isize, bool)>) {
        let mut pinned = (0..self.pins.items.len()).filter_map(|i| self.pinned_at(i));
        if let Some((item, window)) = pinned.nth(i) {
            return (Some(item), window);
        }
        let i = i - (0..self.pins.items.len()).filter(|&i| self.pins.items[i] != SEPARATOR).count();
        let program = |t: &Task| self.programs.get(&t.icon).filter(|p| !p.is_empty());
        let mut others: Vec<Vec<&Task>> = Vec::new();
        for t in self.tasks.iter().map(|t| &t.0) {
            let own = program(t);
            if own.is_some_and(|p| self.targets.contains(p)) {
                continue;
            }
            match others.iter_mut().find(|o| own.is_some() && program(o[0]) == own) {
                Some(same) => same.push(t),
                None => others.push(vec![t]),
            }
        }
        (None, others.get(i).and_then(|o| next_of(o.iter().copied())))
    }

    /// Something from elsewhere is held over a panel, or left it.
    pub fn drag_over(&mut self, hwnd: HWND, at: Option<POINT>, skin: &Skin) -> Hit {
        // As it is now, since it may still be sliding.
        let inside = at.map(|mut p| {
            let _ = unsafe { ScreenToClient(hwnd, &mut p) };
            (p.x, p.y)
        });
        let Some(n) = self.point(hwnd, inside, false) else { return Hit::Nothing };
        // Previews would only be in the way.
        self.quiet = true;
        self.close_popup();
        self.paint(skin);
        self.hit(n)
    }

    fn windows_at(&self, n: usize, window: isize) -> Vec<isize> {
        self.group_of(n, window).iter().map(|t| t.window).collect()
    }

    /// Whether a place in one of our windows is on what is open, or on a panel.
    fn on_popup(&self, hwnd: HWND, at: (i32, i32)) -> bool {
        let at = on_screen(hwnd, at);
        self.popup.as_ref().is_some_and(|p| p.what.is_some() && inside(&p.rect, at))
    }

    fn on_panel(&self, hwnd: HWND, at: (i32, i32)) -> bool {
        let at = on_screen(hwnd, at);
        self.list.iter().any(|p| p.there > 0.0 && inside(&p.rect, at))
    }

    fn popup_hit(&self) -> Option<Inside> {
        let p = self.popup.as_ref()?;
        let (x, y) = p.mouse?;
        match &p.what {
            Some(What::Drawer) => {
                let keys = self.keys(false);
                let rects = cells(p.elements.get(1)?, keys.len());
                let at = rects.iter().position(|[l, t, w, h]| x >= *l && x < l + w && y >= *t && y < t + h)?;
                Some(Inside::Tray(keys[at].clone()))
            }
            Some(What::Flyout(f)) => f.act_at(x, y).map(Inside::Act),
            Some(What::Folder(f)) => f.at(p.elements.first()?, p.room, p.scroll, x, y).map(Inside::Folder),
            Some(What::Jumps(list)) => list.at(p.style.as_ref()?, x, y).map(Inside::Offer),
            Some(What::Previews(_, strip)) => {
                if let Some(act) = strip.act_at(p.strip, x, y) {
                    return Some(Inside::Act(act));
                }
                let window = p.window_at(x, y)?;
                let close = p.elements.iter().any(|e| e.action == "close" && e.contains(x, y));
                Some(if close { Inside::Close(window) } else { Inside::Window(window) })
            }
            _ => None,
        }
    }
}

/// Whether what is pinned and its windows are one button.
pub fn joined(elements: &[Element]) -> bool {
    elements.iter().any(|e| e.kind == Kind::Pinned && e.joined)
}

/// The windows of each of what is pinned as one, and the others. If they are not joined, that is all.
fn share_out(
    tasks: Vec<Task>,
    programs: &HashMap<String, String>,
    targets: &[String],
    elements: &[Element],
) -> (Vec<Option<Task>>, Vec<Task>) {
    if !joined(elements) {
        return (vec![], tasks);
    }
    let mut open: Vec<Option<Task>> = vec![None; targets.len()];
    let mut others = Vec::new();
    for t in tasks {
        let program = programs.get(&t.icon).filter(|p| !p.is_empty());
        match targets.iter().position(|p| Some(p) == program).map(|i| &mut open[i]) {
            Some(Some(first)) => add_to(first, t),
            Some(none) => *none = Some(t),
            None => others.push(t),
        }
    }
    (open, others)
}

/// Makes one button of two.
fn add_to(first: &mut Task, t: Task) {
    first.count += t.count;
    if t.active {
        first.title = t.title;
    }
    first.active |= t.active;
    first.minimized &= t.minimized;
    first.flashing |= t.flashing;
    first.progress = first.progress.or(t.progress);
    first.badge = first.badge.take().or(t.badge);
}

/// Whether the windows of an app share a button. Without titles nobody could tell them apart.
fn cramped(count: usize, elements: &[Element]) -> bool {
    let e = elements.iter().find(|e| e.kind == Kind::Windows);
    e.is_some_and(|e| {
        if e.align == Align::Center {
            return true;
        }
        let (room, least) = if e.column { (e.rect[3], FLAT) } else { (e.rect[2], CRAMPED) };
        room / (count.max(1) as f32) < least.min(e.row)
    })
}

/// One for each window, or for each app if they would get too small. Those are known by the first
/// window of the app.
fn buttons(tasks: Vec<Task>, programs: &HashMap<String, String>, elements: &[Element]) -> Vec<Task> {
    if !cramped(tasks.len(), elements) {
        return tasks;
    }
    let mut out: Vec<(Option<&String>, Task)> = Vec::new();
    for t in tasks {
        let program = programs.get(&t.icon).filter(|p| !p.is_empty());
        match out.iter_mut().find(|o| program.is_some() && o.0 == program) {
            Some((_, first)) => add_to(first, t),
            None => out.push((program, t)),
        }
    }
    let named = |(_, t): (_, Task)| match t.count {
        1 => t,
        count => Task { title: format!("{count} \u{b7} {}", t.title), ..t },
    };
    out.into_iter().map(named).collect()
}

/// Moves some windows to where others are: before them on the way to the left, and after them to
/// the right.
fn shift_all(order: &mut Vec<(isize, String)>, from: &[isize], to: &[isize]) -> bool {
    let places = |of: &[isize]| {
        let at = order.iter().enumerate().filter(|(_, o)| of.contains(&o.0)).map(|(i, _)| i);
        at.fold(None, |all: Option<(usize, usize)>, i| Some(all.map_or((i, i), |a| (a.0, i))))
    };
    let (Some(a), Some(b)) = (places(from), places(to)) else { return false };
    let target = if a.0 > b.0 { order[b.0].0 } else { order[b.1].0 };
    let moving: Vec<_> = order.iter().filter(|o| from.contains(&o.0)).cloned().collect();
    order.retain(|o| !from.contains(&o.0));
    let Some(at) = order.iter().position(|o| o.0 == target) else { return false };
    let at = if a.0 > b.0 { at } else { at + 1 };
    order.splice(at..at, moving);
    true
}

/// The one after the active one, so that more clicks go through all of them.
fn next_of<'a>(windows: impl Iterator<Item = &'a Task>) -> Option<(isize, bool)> {
    let all: Vec<_> = windows.map(|t| (t.window, t.active)).collect();
    let next = all.iter().position(|w| w.1).map_or(0, |at| (at + 1) % all.len());
    all.get(next).copied()
}

/// How long the mouse has to be on something until it is told about, while a tip or preview of
/// something else is there, or none.
fn rest(over: Option<&Hit>, hit: &Hit) -> Duration {
    match (over, hit) {
        (None, _) => REST,
        (Some(Hit::Pinned(_)), Hit::Window(..)) => CROSSING,
        _ => Duration::ZERO,
    }
}

/// The size of all previews, and where each is. Many get narrower, and then some are left out.
fn preview_cells(count: usize, room: f32, title: f32, margin: f32) -> ([f32; 2], Vec<[f32; 4]>) {
    let room = room - margin * 2.0;
    let count = count.min((room / NARROW) as usize).max(1);
    let wide = PREVIEW[0].min(room / count as f32);
    let high = title + PREVIEW[1];
    let cells = (0..count).map(|i| [margin + i as f32 * wide, margin, wide, high]).collect();
    ([count as f32 * wide + margin * 2.0, high + margin * 2.0], cells)
}

/// What is shown while all windows, or all others, are glass.
#[derive(Clone, Copy, PartialEq)]
pub enum Peek {
    Window(isize),
    Desktop,
}

/// Shows it, as the taskbar does. `None` ends it.
pub fn live_preview(peek: Option<Peek>, below: HWND) {
    type Activate = unsafe extern "system" fn(BOOL, HWND, HWND, u32, *const RECT) -> HRESULT;
    const DESKTOP: u32 = 1;
    const TASKBAR: u32 = 3;
    unsafe {
        // It has no name.
        let Ok(dwm) = GetModuleHandleW(w!("dwmapi.dll")) else { return };
        if let Some(f) = GetProcAddress(dwm, PCSTR(113 as _)) {
            let activate: Activate = std::mem::transmute(f);
            let (of, below, why) = match peek {
                // Only the panel stays.
                Some(Peek::Desktop) => (below, HWND::default(), DESKTOP),
                Some(Peek::Window(w)) => (HWND(w as _), below, TASKBAR),
                None => (HWND::default(), below, TASKBAR),
            };
            let _ = activate(peek.is_some().into(), of, below, why, std::ptr::null());
        }
    }
}

/// Whether a panel is to be there. `needed` is all that keeps it once it is.
fn stays(is: bool, hides: bool, covered: bool, needed: bool, left_at: &mut Option<Instant>, now: Instant) -> bool {
    if covered {
        *left_at = None;
        return false;
    }
    if !hides || needed {
        *left_at = None;
        return is || !hides;
    }
    is && now.duration_since(*left_at.get_or_insert(now)) < PATIENCE
}

fn add_pictures(painter: &mut Painter, had: &mut HashMap<String, u64>, icons: &[Icon], dark: bool) {
    for i in icons {
        // The same one in the other color is another one.
        let serial = i.serial * 2 + dark as u64;
        let key = i.key();
        if had.get(&key) != Some(&serial) || !painter.has_icon(&key) {
            had.insert(key.clone(), serial);
            let mut picture = i.picture.as_deref().cloned();
            if let Some(p) = picture.as_mut().filter(|_| dark) {
                darken(p);
            }
            painter.add_icon(key, picture);
        }
    }
}

/// White icons are made for the dark taskbar of Windows, and can't be seen on something light. What is white in
/// the middle of another color stays, as in a logo or a small mark.
fn darken(picture: &mut Picture) {
    let (w, h) = (picture.width as i32, picture.height as i32);
    let at = |x: i32, y: i32| (y * w + x) as usize;
    let around = |n: usize| {
        let (x, y) = (n as i32 % w, n as i32 / w);
        (-1..=1).flat_map(move |dy| (-1..=1).map(move |dx| (x + dx, y + dy))).filter(move |p| *p != (x, y))
    };
    let inside = |&(x, y): &(i32, i32)| x >= 0 && y >= 0 && x < w && y < h;
    let pixels: Vec<[u8; 4]> = picture.pixels.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect();
    let white = |p: [u8; 4]| p[3] > 0 && p[0].min(p[1]).min(p[2]) as u32 * 10 >= p[3] as u32 * 8;
    let clear = |n: usize| pixels[n][3] < 32;
    let border = |&n: &usize| !clear(n) && around(n).any(|p| !inside(&p) || clear(at(p.0, p.1)));
    let borders: Vec<usize> = (0..pixels.len()).filter(border).collect();
    let mut next: Vec<usize> = borders.iter().copied().filter(|&n| white(pixels[n])).collect();
    if next.len() * 10 < borders.len() * 4 {
        return;
    }
    // Thin edges of it are nearly clear.
    next.extend((0..pixels.len()).filter(|&n| clear(n) && white(pixels[n])));
    let mut dark = vec![false; pixels.len()];
    while let Some(n) = next.pop() {
        if !std::mem::replace(&mut dark[n], true) {
            next.extend(around(n).filter(inside).map(|p| at(p.0, p.1)).filter(|&o| !dark[o] && white(pixels[o])));
        }
    }
    for (p, _) in picture.pixels.chunks_exact_mut(4).zip(dark).filter(|p| p.1) {
        let v = (p[3] as u32 * 30 / 255) as u8;
        p[..3].fill(v);
    }
}

/// Only if the painter has another one.
fn add_picture(
    painter: &mut Painter,
    had: &mut HashMap<String, u64>,
    key: String,
    serial: u64,
    picture: &Option<Arc<Picture>>,
) {
    if had.get(&key) != Some(&serial) || !painter.has_icon(&key) {
        had.insert(key.clone(), serial);
        painter.add_icon(key, picture.as_ref().map(|p| (**p).clone()));
    }
}

/// As the taskbar settings say: 0 is every window everywhere, 1 also all of them on the first.
fn shows_all(mode: u32, first: bool) -> bool {
    mode == 0 || mode == 1 && first
}

fn shown_on(tasks: &[(Task, isize)], mode: u32, first: bool, monitor: isize) -> Vec<Task> {
    let all = shows_all(mode, first);
    tasks.iter().filter(|t| all || t.1 == monitor).map(|t| t.0.clone()).collect()
}

fn on_screen(hwnd: HWND, (x, y): (i32, i32)) -> POINT {
    let mut at = POINT { x, y };
    let _ = unsafe { ClientToScreen(hwnd, &mut at) };
    at
}

fn inside(r: &RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

/// Which edge of a screen the mouse drags the panel to. Close to where it is, it stays there.
fn edge_at(mouse: POINT, screen: RECT, now: Edge, thick: i32) -> Option<Edge> {
    let far = |edge| match edge {
        Edge::Bottom => screen.bottom - mouse.y,
        Edge::Top => mouse.y - screen.top,
        Edge::Left => mouse.x - screen.left,
        Edge::Right => screen.right - mouse.x,
    };
    if far(now) < thick * 3 / 2 {
        return None;
    }
    // As a part of the screen, so that its corners are where the edges meet.
    let part = |edge: &Edge| {
        let all = if edge.is_side() { screen.right - screen.left } else { screen.bottom - screen.top };
        far(*edge) as f32 / all.max(1) as f32
    };
    let nearest = Edge::ALL.into_iter().min_by(|a, b| part(a).total_cmp(&part(b)))?;
    (nearest != now).then_some(nearest)
}

/// Where something of a size opens that belongs to a place on the panel.
fn beside(edge: Edge, of: RECT, bar: RECT, screen: RECT, [w, h]: [i32; 2], gap: i32) -> (i32, i32) {
    // Not past the ends of the panel, unless it is larger than that.
    let middle = |from: i32, to: i32, size: i32, bar: (i32, i32), screen: (i32, i32)| {
        let (first, last) = if size <= bar.1 - bar.0 { bar } else { screen };
        ((from + to - size) / 2).clamp(first, (last - size).max(first))
    };
    let x = || middle(of.left, of.right, w, (bar.left, bar.right), (screen.left, screen.right));
    let y = || middle(of.top, of.bottom, h, (bar.top, bar.bottom), (screen.top, screen.bottom));
    match edge {
        Edge::Bottom => (x(), bar.top - h - gap),
        Edge::Top => (x(), bar.bottom + gap),
        Edge::Left => (bar.right + gap, y()),
        Edge::Right => (bar.left - w - gap, y()),
    }
}

/// When the taskbar goes away by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "Written", into = "Written")]
pub enum Hides {
    #[default]
    Never,
    Overlapped,
    Always,
}

/// As it is in config.toml.
#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum Written {
    Flag(bool),
    Word(String),
}

const OVERLAPPED: &str = "overlapped";

impl TryFrom<Written> for Hides {
    type Error = String;

    fn try_from(of: Written) -> std::result::Result<Self, String> {
        match of {
            Written::Flag(on) => Ok(if on { Self::Always } else { Self::Never }),
            Written::Word(w) if w == OVERLAPPED => Ok(Self::Overlapped),
            Written::Word(w) => Err(format!("autohide can be true, false or \"{OVERLAPPED}\", not \"{w}\"")),
        }
    }
}

impl From<Hides> for Written {
    fn from(of: Hides) -> Self {
        match of {
            Hides::Overlapped => Self::Word(OVERLAPPED.into()),
            of => Self::Flag(of == Hides::Always),
        }
    }
}

/// Whether a window is over a part of the screen, without the frame around it that is not seen.
fn reaches_into(hwnd: HWND, place: &RECT) -> bool {
    let meets = |r: &RECT| r.left < place.right && r.right > place.left && r.top < place.bottom && r.bottom > place.top;
    let mut r = RECT::default();
    unsafe {
        if GetWindowRect(hwnd, &mut r).is_err() || !meets(&r) || IsIconic(hwnd).as_bool() || !is_task(hwnd) {
            return false;
        }
        let to = &mut r as *mut _ as *mut c_void;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, to, size_of::<RECT>() as u32);
    }
    meets(&r)
}

impl Panel {
    /// Whether it goes away while nobody needs it, as things are now.
    fn hides(&self, how: Hides) -> bool {
        self.skin.is_none() && (how == Hides::Always || how == Hides::Overlapped && self.crowded)
    }

    fn new(screen: Screen) -> Result<Self> {
        let (hwnd, edge) = (make(CLASS, WS_EX_LAYERED)?, make(EDGE, WS_EX_LAYERED)?);
        drop::accept(hwnd, false);
        drop::accept(edge, true);
        Ok(Self {
            hwnd,
            skin: None,
            edge,
            screen,
            at: Edge::Bottom,
            room: Cell::new(None),
            rect: RECT::default(),
            painter: Painter::new()?,
            elements: vec![],
            scale: 1.0,
            over: 0,
            blur: false,
            there: 0.0,
            wanted: false,
            covered: false,
            crowded: false,
            mouse: None,
            pressed: false,
            left_at: None,
            called: None,
            pictures: HashMap::new(),
        })
    }

    /// Where it is, and how large all of it is.
    fn arrange(&mut self, panel: &crate::skin::Panel, edge: Edge, pins: &[bool], size: f32, r: RECT) {
        let (across, down) = (r.right - r.left, r.bottom - r.top);
        let mut scale = self.screen.dpi as f32 / 96.0 * size;
        let long = panel.size[0];
        // On a small screen, all of it is smaller rather than cut off.
        if edge.is_side() {
            scale = scale.min(down as f32 / panel.needs(pins));
        } else if long > 0.0 || self.skin.as_ref().is_some_and(|s| s.is_bar()) {
            scale = scale.min(across as f32 / if long > 0.0 { long } else { BAR_LONG });
        }
        let thick = (panel.thick(edge) * scale).round() as i32;
        let [w, h] = match edge {
            Edge::Left | Edge::Right => [thick, down],
            _ if long > 0.0 => [(long * scale).round() as i32, thick],
            _ => [across, thick],
        };
        let (left, top) = match edge {
            Edge::Left => (r.left, r.top),
            Edge::Right => (r.right - w, r.top),
            Edge::Top => (r.left + (across - w) / 2, r.top),
            Edge::Bottom => place_for_tests().unwrap_or((r.left + (across - w) / 2, r.bottom - h)),
        };
        (self.at, self.scale, self.blur) = (edge, scale, panel.blur);
        self.over = if edge.is_side() { 0 } else { (panel.over * scale).round() as i32 };
        self.rect = RECT { left, top, right: left + w, bottom: top + h };
    }

    fn size(&self) -> [i32; 2] {
        [self.rect.right - self.rect.left, self.rect.bottom - self.rect.top]
    }

    /// The part of it that is there while it slides in from its edge.
    fn shown(&self) -> RECT {
        let [w, h] = self.size();
        // Quick at first, then slower.
        let so_far = 1.0 - (1.0 - self.there).powi(2);
        let away = |all: i32| all - (all as f32 * so_far).round() as i32;
        match self.at {
            Edge::Bottom => RECT { left: 0, top: 0, right: w, bottom: h - away(h) },
            Edge::Top => RECT { left: 0, top: away(h), right: w, bottom: h },
            Edge::Left => RECT { left: away(w), top: 0, right: w, bottom: h },
            Edge::Right => RECT { left: 0, top: 0, right: w - away(w), bottom: h },
        }
    }

    /// The line at the edge of the screen.
    fn put_edge(&self) {
        let r = self.screen.rect;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let (x, y, w, h) = match self.at {
            Edge::Bottom => (r.left, r.bottom - 1, w, 1),
            Edge::Top => (r.left, r.top, w, 1),
            Edge::Left => (r.left, r.top, 1, h),
            Edge::Right => (r.right - 1, r.top, 1, h),
        };
        let flags = SWP_NOACTIVATE | if self.covered { SWP_HIDEWINDOW } else { SWP_SHOWWINDOW };
        unsafe {
            let _ = SetLayeredWindowAttributes(self.edge, COLORREF(0), 1, LWA_ALPHA);
            let _ = SetWindowPos(self.edge, Some(HWND_TOPMOST), x, y, w, h, flags);
        }
    }

    fn on_screen(&self, [x, y, w, h]: &[f32; 4]) -> RECT {
        let at = |v: f32| (v * self.scale).round() as i32;
        let (left, top) = (self.rect.left + at(*x), self.rect.top + at(*y));
        RECT { left, top, right: left + at(*w), bottom: top + at(*h) }
    }

    /// Shows as much of it as is there.
    fn put(&self) {
        let shown = self.shown();
        unsafe {
            if shown.left >= shown.right || shown.top >= shown.bottom {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                return;
            }
            let [w, h] = self.size();
            if [self.painter.width, self.painter.height] != [w, h] {
                // Not painted yet.
                return;
            }
            let mut flags = SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW;
            // To the front only when it comes. Later, menus of programs may be over it.
            if IsWindowVisible(self.hwnd).as_bool() {
                flags |= SWP_NOZORDER;
            }
            transfer(self.hwnd, &self.painter, shown, None);
            let x = if self.at == Edge::Right { self.rect.right - shown.right } else { self.rect.left };
            let y = if self.at == Edge::Bottom { self.rect.bottom - shown.bottom } else { self.rect.top };
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, 0, 0, flags);
            glass::blur(self.hwnd, &self.painter, shown, self.blur);
        }
    }

    /// The same if only a part of the picture is another one.
    fn put_part(&self, [x, y, w, h]: [f32; 4]) {
        if self.there < 1.0 {
            return self.put();
        }
        let [left, top] = [x, y].map(|v| (v * self.scale).floor() as i32);
        let (right, bottom) = (((x + w) * self.scale).ceil() as i32, ((y + h) * self.scale).ceil() as i32);
        let part = RECT {
            left: left.max(0),
            top: top.max(0),
            right: right.min(self.painter.width),
            bottom: bottom.min(self.painter.height),
        };
        transfer(self.hwnd, &self.painter, self.shown(), Some(part));
    }

    /// Without what is over the windows.
    fn bar(&self) -> RECT {
        match self.at {
            Edge::Bottom => RECT { top: self.rect.top + self.over, ..self.rect },
            Edge::Top => RECT { bottom: self.rect.bottom - self.over, ..self.rect },
            _ => self.rect,
        }
    }

    fn bar_data(&self) -> APPBARDATA {
        let r = self.bar();
        let thick = if self.at.is_side() { r.right - r.left } else { r.bottom - r.top };
        let (size, rc) = (size_of::<APPBARDATA>() as u32, strip(self.screen.rect, self.at, thick));
        APPBARDATA { cbSize: size, hWnd: self.hwnd, uEdge: side_of(self.at), rc, ..Default::default() }
    }

    /// So that windows filling the screen end where it begins.
    fn keep_room(&self) {
        let mut data = self.bar_data();
        // All windows are told about it, which takes a while.
        let before = self.room.replace(Some((data.uEdge, data.rc)));
        if before == self.room.get() {
            return;
        }
        unsafe {
            if before.is_none() {
                SHAppBarMessage(ABM_NEW, &mut data);
            }
            SHAppBarMessage(ABM_SETPOS, &mut data);
        }
    }

    fn give_room_back(&self) {
        if self.room.take().is_some() {
            unsafe { SHAppBarMessage(ABM_REMOVE, &mut self.bar_data()) };
        }
    }
}

impl Popup {
    fn new() -> Result<Self> {
        let hwnd = make(POPUP, WINDOW_EX_STYLE(0))?;
        // Or else there would be black beside round corners.
        glass::see_through(hwnd);
        Ok(Self {
            hwnd,
            painter: Painter::new()?,
            what: None,
            panel: 0,
            rect: RECT::default(),
            style: None,
            elements: vec![],
            mouse: None,
            pressed: false,
            over: Hit::Nothing,
            left: Instant::now(),
            on: None,
            peeking: None,
            grabbed: None,
            of_bar: false,
            strip: [0.0; 4],
            scroll: 0,
            room: 0.0,
            anchor: RECT::default(),
            thumbnails: vec![],
            fitting: 0,
            pictures: HashMap::new(),
        })
    }

    fn close(&mut self) {
        self.clear();
        if self.what.take().is_some() {
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }

    /// For something else to be shown in it.
    fn clear(&mut self) {
        for t in self.thumbnails.drain(..) {
            let _ = unsafe { DwmUnregisterThumbnail(t) };
        }
        self.peek(None);
        (self.mouse, self.on, self.grabbed) = (None, None, None);
    }

    fn peek(&mut self, window: Option<isize>) {
        if self.peeking != window {
            self.peeking = window;
            live_preview(window.map(Peek::Window), self.hwnd);
        }
    }

    fn window_at(&self, x: f32, y: f32) -> Option<isize> {
        let Some(What::Previews(tasks, _)) = &self.what else { return None };
        // The first one is the frame, and the last ones may be a slider.
        let shown = self.elements.iter().skip(1).filter(|e| e.kind == Kind::Shape).take(self.fitting);
        let on = shown.into_iter().position(|e| e.contains(x, y))?;
        tasks.get(on).map(|t| t.window)
    }

    /// Shows the window whose preview the mouse is on. From one to the next that takes no time.
    fn look(&mut self) {
        let window = self.mouse.and_then(|(x, y)| self.window_at(x, y));
        if self.on.map(|o| o.0) != window {
            self.on = window.map(|w| (w, Instant::now()));
        }
        match self.on {
            Some((w, since)) if self.peeking.is_some() || since.elapsed() >= PEEK => self.peek(Some(w)),
            Some(_) => {}
            None => self.peek(None),
        }
    }

    /// Windows itself draws the window into the popup, and keeps it up to date.
    unsafe fn show_preview(&mut self, window: HWND, cell: &[f32; 4], scale: f32, title: f32) {
        unsafe {
            let Ok(thumbnail) = DwmRegisterThumbnail(self.hwnd, window) else { return };
            self.thumbnails.push(thumbnail);
            let size = DwmQueryThumbnailSourceSize(thumbnail).unwrap_or_default();
            let [x, y, w, h] = cell.map(|v| v * scale);
            let (edge, title) = (6.0 * scale, title * scale);
            let room = (w - edge * 2.0, h - title - edge);
            // Never larger than it is.
            let by = (room.0 / size.cx.max(1) as f32).min(room.1 / size.cy.max(1) as f32).min(1.0);
            let (w, h) = (size.cx as f32 * by, size.cy as f32 * by);
            let left = (x + edge + (room.0 - w) / 2.0) as i32;
            let top = (y + title + (room.1 - h) / 2.0) as i32;
            let properties = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE,
                rcDestination: RECT { left, top, right: left + w as i32, bottom: top + h as i32 },
                fVisible: TRUE,
                ..Default::default()
            };
            let _ = DwmUpdateThumbnailProperties(thumbnail, &properties);
        }
    }
}

/// Tests never move the mouse, so the panel is put to where it is.
fn place_for_tests() -> Option<(i32, i32)> {
    let at = std::env::var("WALNUT_PLACE").ok().filter(|_| cfg!(debug_assertions))?;
    let (x, y) = at.split_once(',')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

/// Tests cannot plug in screens, so a file says which there are: "left top right bottom dpi" in each line.
fn screens_for_tests() -> Option<Vec<Screen>> {
    let file = std::env::var_os("WALNUT_SCREENS").filter(|_| cfg!(debug_assertions))?;
    let one = |(n, line): (usize, &str)| {
        let all: Vec<i32> = line.split_whitespace().filter_map(|v| v.parse().ok()).collect();
        let &[left, top, right, bottom, dpi] = &all[..] else { return None };
        Some(Screen { monitor: n as isize + 1, rect: RECT { left, top, right, bottom }, dpi: dpi as u32 })
    };
    Some(std::fs::read_to_string(file).ok()?.lines().enumerate().filter_map(one).collect())
}

/// The main one first.
fn screens() -> Vec<Screen> {
    if let Some(all) = screens_for_tests() {
        return all;
    }
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        unsafe {
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let (mut dpi, mut dpi_y) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                let screen = Screen { monitor: monitor.0 as isize, rect: info.rcMonitor, dpi };
                (*(list.0 as *mut Vec<Screen>)).push(screen);
            }
        }
        TRUE
    }
    let mut out: Vec<Screen> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut out as *mut _ as isize)) };
    out.sort_by_key(|s| (s.rect.left != 0 || s.rect.top != 0, s.rect.left, s.rect.top));
    out
}

/// Whether a window takes all of a screen, as games and films do. One that is only maximized has a
/// title bar.
fn fills(hwnd: HWND, screen: &Screen) -> bool {
    let mut r = RECT::default();
    unsafe {
        if hwnd.is_invalid() || GetWindowRect(hwnd, &mut r).is_err() || !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        let s = screen.rect;
        let all = r.left <= s.left && r.top <= s.top && r.right >= s.right && r.bottom >= s.bottom;
        let framed = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
        let of_windows = ["Progman", "WorkerW", "Windows.UI.Core.CoreWindow", "XamlExplorerHostIslandWindow"];
        let mut process = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut process));
        all && !framed && process != std::process::id() && !of_windows.contains(&&*class(hwnd))
    }
}

fn language() -> String {
    unsafe {
        let layout = GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None)).0 as usize;
        let mut name = [0u16; 9];
        let n = GetLocaleInfoW((layout & 0xffff) as u32, LOCALE_SISO639LANGNAME, Some(&mut name));
        String::from_utf16_lossy(&name[..(n - 1).max(0) as usize]).to_uppercase()
    }
}

unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    unsafe { (*(list.0 as *mut Vec<HWND>)).push(hwnd) };
    TRUE
}

/// Where a new window goes: after the last one of the same app, or to the end.
fn place_for<'a>(app: &str, apps: impl ExactSizeIterator<Item = &'a str> + DoubleEndedIterator) -> usize {
    let end = apps.len();
    let last = apps.enumerate().rfind(|(_, a)| !app.is_empty() && *a == app);
    last.map_or(end, |(i, _)| i + 1)
}

/// Whether Windows would show it in the taskbar.
fn is_task(hwnd: HWND) -> bool {
    unsafe {
        let style = WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
        let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        let hidden = owned || style.contains(WS_EX_TOOLWINDOW) || style.contains(WS_EX_NOACTIVATE);
        if !IsWindowVisible(hwnd).as_bool() || hidden && !style.contains(WS_EX_APPWINDOW) {
            return false;
        }
        // Those on another desktop, and those of the Store that only wait.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut c_void, 4);
        cloaked == 0
            && GetPropW(hwnd, w!("ITaskList_Deleted")).0.is_null()
            && GetWindowTextLengthW(hwnd) > 0
            && class(hwnd) != "Progman"
    }
}

fn title(hwnd: HWND) -> String {
    let mut text = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, &mut text) };
    String::from_utf16_lossy(&text[..n.max(0) as usize])
}

fn class(hwnd: HWND) -> String {
    let mut text = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut text) };
    String::from_utf16_lossy(&text[..n.max(0) as usize])
}

pub fn is_taskbar(hwnd: HWND) -> bool {
    matches!(&*class(hwnd), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// What an app is called by its program: as it says itself, or else by its file.
fn name_of(program: &str) -> String {
    if let Some(name) = crate::apps::description(program) {
        return name;
    }
    let name = Path::new(program).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut letters = name.chars();
    letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// Handles are used again, so its process is part of it.
fn window_key(hwnd: HWND) -> String {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
    format!("window:{}:{process}", hwnd.0 as isize)
}

fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    let to = Some(&mut value as *mut u32 as *mut c_void);
    let err = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, to, Some(&mut size)) };
    err.is_ok().then_some(value)
}

fn tasks_on() -> u32 {
    number(w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"), w!("MMTaskbarMode")).unwrap_or(0)
}

/// The desktop that is shown, from 1, and how many there are.
pub fn desktops_by_registry() -> (usize, usize) {
    let read = |key: &str, name: PCWSTR| {
        let mut data = vec![0u8; 16 * 64];
        let mut size = data.len() as u32;
        let to = Some(data.as_mut_ptr() as *mut c_void);
        let key = HSTRING::from(key);
        let err = unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, name, RRF_RT_REG_BINARY, None, to, Some(&mut size)) };
        data.truncate(if err.is_ok() { size as usize } else { 0 });
        data
    };
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer";
    let all = read(&format!(r"{KEY}\VirtualDesktops"), w!("VirtualDesktopIDs"));
    let mut session = 0;
    let _ = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    let mut now = read(&format!(r"{KEY}\SessionInfo\{session}\VirtualDesktops"), w!("CurrentVirtualDesktop"));
    if now.len() != 16 {
        now = read(&format!(r"{KEY}\VirtualDesktops"), w!("CurrentVirtualDesktop"));
    }
    let at = all.chunks_exact(16).position(|d| d == now).unwrap_or(0);
    (at + 1, (all.len() / 16).max(1))
}

/// As a click in the taskbar does: to the front, or away if it is there already.
pub fn switch_to(window: isize, active: bool) {
    let hwnd = HWND(window as _);
    unsafe {
        if active && !IsIconic(hwnd).as_bool() {
            let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
            return;
        }
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(GetLastActivePopup(hwnd));
    }
}

/// Brings up what something from elsewhere is held over. Who drags it stays active, as the drag
/// would end otherwise, and only the active program could make another one active anyway.
pub fn bring_up(hit: &Hit) {
    let window = match hit {
        Hit::Window(window, _) => Some(*window),
        Hit::Pinned(i) => with(|w| w.panels.pinned_at(*i)).flatten().and_then(|p| p.1).map(|w| w.0),
        Hit::Action(a) if a.starts_with("desktop:") => return window::panel_action(a),
        _ => None,
    };
    let Some(hwnd) = window.map(|w| HWND(w as _)) else { return };
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
        }
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
            return;
        }
        // Over all others, the active one too, which is only allowed by way of the topmost ones.
        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_ASYNCWINDOWPOS;
        for place in [HWND_TOPMOST, HWND_NOTOPMOST] {
            let _ = SetWindowPos(hwnd, Some(place), 0, 0, 0, 0, flags);
        }
    }
}

/// What a right click offers. `None` if nothing was chosen.
pub fn choose(owner: HWND, entries: &[(usize, PCWSTR)]) -> Option<usize> {
    let text = |t: &PCWSTR| unsafe { t.to_hstring() };
    choose_from(owner, &entries.iter().map(|(id, t)| (*id, text(t))).collect::<Vec<_>>())
}

/// An id of 0 is a heading, or a line if it has no text.
fn choose_from(owner: HWND, entries: &[(usize, HSTRING)]) -> Option<usize> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (id, text) in entries {
            let kind = match id {
                0 if text.is_empty() => MF_SEPARATOR,
                0 => MF_STRING | MF_GRAYED,
                _ => MF_STRING,
            };
            let _ = AppendMenuW(menu, kind, *id, text);
        }
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Or else a click beside it would not close it.
        let _ = SetForegroundWindow(owner);
        // Into the screen, whichever edge it is at.
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut info);
        let upper = at.y < (info.rcMonitor.top + info.rcMonitor.bottom) / 2;
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | if upper { TPM_TOPALIGN } else { TPM_BOTTOMALIGN };
        with(|w| w.panels.busy = true);
        let chosen = TrackPopupMenu(menu, flags, at.x, at.y, None, owner, None).0 as usize;
        with(|w| w.panels.busy = false);
        let _ = DestroyMenu(menu);
        (chosen != 0).then_some(chosen)
    }
}

/// The icon of a window, of the app it belongs to, or of its program.
pub fn window_icon(key: &str) -> Option<Picture> {
    let hwnd = HWND(key.split(':').nth(1)?.parse::<isize>().ok()? as _);
    // Windows of the Store are all shown by one program, which has no icon.
    if class(hwnd) == "ApplicationFrameWindow"
        && let Some(id) = apps::id_of_window(hwnd)
        && let Some(icon) = apps::icon(&format!(r"shell:AppsFolder\{id}"), 48)
    {
        return Some(icon);
    }
    unsafe {
        for size in [ICON_BIG, ICON_SMALL2, ICON_SMALL] {
            let mut icon = 0usize;
            let wait = SMTO_ABORTIFHUNG | SMTO_BLOCK;
            SendMessageTimeoutW(hwnd, WM_GETICON, WPARAM(size as usize), LPARAM(0), wait, 200, Some(&mut icon));
            if icon != 0
                && let Some(p) = apps::picture_of(HICON(icon as _), 32)
            {
                return Some(p);
            }
        }
        for which in [GCLP_HICON, GCLP_HICONSM] {
            let icon = GetClassLongPtrW(hwnd, which);
            if icon != 0
                && let Some(p) = apps::picture_of(HICON(icon as _), 32)
            {
                return Some(p);
            }
        }
    }
    apps::icon(&apps::program_of_window(hwnd)?, 48)
}

fn right_click(hwnd: HWND, n: usize, hit: Hit) {
    // As in Windows, there is the menu of the window with Shift.
    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
    match hit {
        Hit::Window(window, _) if shift => window_menu(hwnd, window),
        Hit::Pinned(i) if with(|w| w.panels.is_separator(i)) == Some(true) => {
            if choose(hwnd, &[(1, w!("Remove separator"))]).is_some() {
                with(|w| {
                    w.panels.pins.remove_separator(i);
                    w.pins_changed();
                });
            }
        }
        Hit::Window(..) | Hit::Pinned(_) => open_jumps(n, &hit),
        Hit::Tray(key) => tell(&key, WM_RBUTTONUP),
        _ => {
            if with(|w| w.panels.is_bar(n)) == Some(true) {
                let entries =
                    [(1, w!("Task Manager")), (2, w!("Hide the top bar")), (0, w!("")), (3, w!("Top bar settings"))];
                return match choose(hwnd, &entries) {
                    Some(1) => window::task_manager(),
                    Some(2) => window::change(true, |c, _| c.top_bar.clear()),
                    Some(3) => crate::settings::open(Some(crate::settings::Page::Bar)),
                    _ => {}
                };
            }
            let Some((locked, now)) = with(|w| (w.locked(), w.panels.edge)) else { return };
            let mut entries = vec![(1, w!("Task Manager"))];
            // Locked, there is only the way out of it.
            if !locked {
                let edges = [
                    (Edge::Bottom, w!("Move to bottom")),
                    (Edge::Top, w!("Move to top")),
                    (Edge::Left, w!("Move to left")),
                    (Edge::Right, w!("Move to right")),
                ];
                entries.push((0, w!("")));
                entries.extend(edges.iter().filter(|e| e.0 != now).map(|(e, text)| (10 + *e as usize, *text)));
            }
            entries.extend([
                (7, w!("Add separator")),
                (5, if locked { w!("Unlock the taskbar") } else { w!("Lock the taskbar") }),
                (0, w!("")),
                (2, w!("Auto-hide the taskbar")),
                (3, w!("Next skin")),
                (4, w!("Use the Windows taskbar")),
                (0, w!("")),
                (6, w!("Turbo Walnut settings")),
            ]);
            match choose(hwnd, &entries) {
                Some(1) => window::task_manager(),
                Some(2) => window::toggle_autohide(),
                Some(3) => window::key_skin(),
                Some(4) => window::toggle_panel(),
                Some(5) => window::toggle_lock(),
                Some(6) => crate::settings::open(Some(crate::settings::Page::Taskbar)),
                Some(7) => {
                    with(|w| {
                        w.panels.pins.add_separator();
                        w.pins_changed();
                    });
                }
                Some(n) => {
                    if let Some(edge) = Edge::ALL.into_iter().find(|e| 10 + *e as usize == n) {
                        with(|w| {
                            w.panels.move_to(&w.menu.skin, edge);
                            w.settle_panels();
                        });
                    }
                }
                _ => {}
            }
        }
    }
}

/// The menu of a window, and what else can be done with it.
fn window_menu(owner: HWND, window: isize) {
    const DESKTOP: usize = 10;
    let entries = [
        (SC_RESTORE as usize, w!("Restore")),
        (SC_MINIMIZE as usize, w!("Minimize")),
        (SC_MAXIMIZE as usize, w!("Maximize")),
        (0, w!("")),
        (DESKTOP + 1, w!("Move to desktop 1")),
        (DESKTOP + 2, w!("Move to desktop 2")),
        (DESKTOP + 3, w!("Move to desktop 3")),
        (DESKTOP + 4, w!("Move to desktop 4")),
        (0, w!("")),
        (SC_CLOSE as usize, w!("Close")),
    ];
    let to = HWND(window as _);
    match choose(owner, &entries) {
        Some(d) if d > DESKTOP && d <= DESKTOP + 4 => {
            let _ = desktops::send(window, d - DESKTOP);
        }
        Some(c) => unsafe {
            if c != SC_CLOSE as usize && c != SC_MINIMIZE as usize {
                let _ = SetForegroundWindow(to);
            }
            let _ = PostMessageW(Some(to), WM_SYSCOMMAND, WPARAM(c), LPARAM(0));
        },
        None => {}
    }
}

/// What the entries of a jump list are for.
#[derive(Clone)]
pub struct Offer {
    panel: usize,
    hit: Hit,
    lower: Vec<Row>,
    jumps: Vec<Jump>,
    program: String,
    /// What starts the app, and what is pinned or can be.
    item: Option<String>,
    pin: Option<String>,
    windows: Vec<isize>,
}

/// The jump list of an app over its button.
fn open_jumps(n: usize, hit: &Hit) {
    let (app, windows, pin, pinned) = match hit {
        Hit::Window(w, _) => {
            let windows = with(|p| p.panels.windows_at(n, *w)).unwrap_or_default();
            (window::app_of_window(*w), windows, window::pin_of_window(*w), false)
        }
        Hit::Pinned(i) => {
            let windows = with(|w| w.panels.windows_of(*i).map(|t| t.window).collect()).unwrap_or_default();
            (window::app_of_pin(*i), windows, with(|w| w.panels.pinned(*i)).flatten(), true)
        }
        _ => return,
    };
    let item = if pinned { pin.clone() } else { app.as_ref().and_then(|a| a.item.clone()) };
    let mut lower = vec![];
    if let Some(item) = &item {
        let name = || Path::new(item).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let text = app.as_ref().and_then(|a| a.title.clone()).unwrap_or_else(name);
        lower.push(Row::Entry { text, icon: Some(item.clone()), symbol: "\u{E8A7}", does: Does::New });
    }
    match (&pin, pinned) {
        (Some(_), true) => lower.push(entry("Unpin from taskbar", "\u{E77A}", Does::Unpin)),
        (Some(_), false) => lower.push(entry("Pin to taskbar", "\u{E718}", Does::Pin)),
        _ => {}
    }
    if windows.len() == 1 {
        if issai::takes_text() {
            lower.push(entry("Show process details", "\u{E9D9}", Does::About));
        }
        lower.push(entry("More options", "\u{E712}", Does::More));
    }
    if !windows.is_empty() {
        let text = if windows.len() == 1 { "Close window" } else { "Close all windows" };
        lower.push(entry(text, "\u{E711}", Does::Close));
    }
    let (ids, program) = app.map(|a| (a.ids, a.program)).unwrap_or_default();
    window::read_jumps(ids, Offer { panel: n, hit: hit.clone(), lower, jumps: vec![], program, item, pin, windows });
}

fn take_offer(does: Does) {
    window::read_no_more();
    let taken = with(|w| {
        let n = w.panels.popup.as_ref()?.panel;
        let owner = w.panels.list.get(n)?.hwnd;
        w.panels.close_popup();
        Some((owner, w.panels.offer.take()?))
    });
    let Some((owner, offer)) = taken.flatten() else { return };
    match does {
        Does::Jump(i) => {
            if let Some(jump) = offer.jumps.get(i) {
                window::open_jump(jump, &offer.program);
            }
        }
        Does::New => window::open(&offer.item.unwrap_or_default()),
        Does::Pin | Does::Unpin => window::pin(&offer.pin.unwrap_or_default(), does == Does::Pin),
        Does::About => {
            let mut process = 0;
            if let Some(window) = offer.windows.first() {
                unsafe { GetWindowThreadProcessId(HWND(*window as _), Some(&mut process)) };
            }
            let _ = issai::open(issai::Part::Tasks, &format!("pid:{process}"));
        }
        Does::More => {
            if let Some(window) = offer.windows.first() {
                window_menu(owner, *window);
            }
        }
        Does::Close => close_all(offer.windows),
    }
}

fn click(n: usize, hit: Hit) {
    if let Some(Some(about)) = with(|w| w.panels.flyout_of(&hit)) {
        with(|w| w.toggle_flyout(about, n, hit));
        return;
    }
    match hit {
        Hit::Action(a) if a == "drawer" => {
            with(|w| w.panels.toggle_drawer(&w.menu.skin, n));
        }
        Hit::Action(a) => {
            if a == "menu" {
                with(|w| w.panels.menu_of_bar = w.panels.is_bar(n));
            }
            window::panel_action(&a)
        }
        Hit::Pinned(_) if with(|w| w.panels.folder_open_on(&hit)) == Some(true) => {
            with(|w| w.panels.close_popup());
        }
        Hit::Pinned(i) => match with(|w| w.panels.pinned_at(i)).flatten() {
            Some((_, Some((window, active)))) => switch_to(window, active),
            Some((file, None)) => window::open_or_show(&file, &file, n, Hit::Pinned(i)),
            None => {}
        },
        Hit::Window(window, _) => {
            // Each click on a button of several goes on to the next.
            let next = with(|w| next_of(w.panels.group_of(n, window).into_iter())).flatten();
            if let Some((window, active)) = next {
                switch_to(window, active);
            }
        }
        Hit::Tray(_) | Hit::Nothing => {}
    }
}

/// To the desktop of a button.
fn send_all(windows: Vec<isize>, action: &str) {
    if let Some(to) = action.strip_prefix("desktop:").and_then(|n| n.parse().ok()) {
        for window in windows {
            let _ = desktops::send(window, to);
        }
        with(|w| w.refresh_panels());
    }
}

fn close_all(windows: Vec<isize>) {
    for w in windows {
        let _ = unsafe { PostMessageW(Some(HWND(w as _)), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)) };
    }
}

fn tell(key: &str, message: u32) {
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    tray::tell(key, message, at);
}

unsafe extern "system" fn event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 {
        return;
    }
    if event == EVENT_OBJECT_SHOW {
        // Explorer brings its taskbar back for all kinds of reasons.
        if class(hwnd).ends_with("TrayWnd") && takeover::is_bar(hwnd) {
            takeover::put_away();
        }
        return;
    }
    with(|w| w.refresh_panels());
}

/// As a part of the volume.
fn wheel(wparam: WPARAM) -> f32 {
    (wparam.0 >> 16) as i16 as f32 / WHEEL_DELTA as f32 * 0.02
}

fn position(lparam: LPARAM) -> (i32, i32) {
    (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32)
}

extern "system" fn space_procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

extern "system" fn edge_procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_MOUSEMOVE || msg == WM_LBUTTONDOWN {
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }.0 as isize;
        with(|w| w.reveal_panel(monitor));
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let at = Some(position(lparam));
    let point = |at, pressed| {
        with(|w| {
            let n = w.panels.point(hwnd, at, pressed)?;
            w.panels.follow(&w.menu.skin);
            w.panels.paint(&w.menu.skin);
            w.run_panels();
            Some((n, w.panels.hit(n)))
        })
        .flatten()
    };
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let down = wparam.0 & 1 != 0;
            if with(|w| w.panels.gripped.is_some()) == Some(true) {
                let mouse = on_screen(hwnd, position(lparam));
                let _ = unsafe { SetCursor(LoadCursorW(None, IDC_SIZEALL).ok()) };
                let to = with(|w| {
                    let n = w.panels.list.iter().position(|p| p.hwnd == hwnd)?;
                    w.panels.dragged_to(n, mouse)
                });
                if let Some(edge) = to.flatten() {
                    window::hide_menu();
                    with(|w| w.panels.move_to(&w.menu.skin, edge));
                }
                return LRESULT(0);
            }
            match point(at, down) {
                Some((_, Hit::Tray(key))) => tell(&key, WM_MOUSEMOVE),
                Some((n, to)) if down => {
                    with(|w| {
                        w.panels.pull(n, &to);
                        w.panels.paint(&w.menu.skin);
                    });
                }
                _ => {}
            }
            track_leaving(hwnd);
        }
        WM_MOUSELEAVE if NO_MOUSE.get() && wparam.0 == 0 => {}
        WM_MOUSELEAVE => {
            point(None, false);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let hit = point(at, true);
            // Those close what they opened when they are let go.
            let opens = |h: &Hit| {
                *h == Hit::Action("drawer".into())
                    || with(|w| w.panels.flyout_of(h)).flatten().is_some()
                    || with(|w| w.panels.folder_open_on(h)) == Some(true)
            };
            if !hit.as_ref().is_some_and(|h| opens(&h.1)) {
                with(|w| w.panels.hush());
            }
            if let Some((_, Hit::Tray(key))) = &hit {
                with(|w| w.panels.carried = Some(key.clone()));
                unsafe { SetCapture(hwnd) };
            }
            match hit {
                Some((_, ref h @ Hit::Tray(_))) if opens(h) => {}
                Some((_, Hit::Tray(key))) => tell(&key, msg),
                Some((_, Hit::Window(window, _))) => {
                    with(|w| (w.panels.dragged, w.panels.moved) = (Some(window), false));
                    unsafe { SetCapture(hwnd) };
                }
                Some((_, Hit::Pinned(i))) => {
                    with(|w| (w.panels.pulled, w.panels.moved) = (Some(i), false));
                    unsafe { SetCapture(hwnd) };
                }
                Some((n, Hit::Nothing)) if with(|w| w.locked() || w.panels.is_bar(n)) == Some(false) => {
                    with(|w| w.panels.gripped = Some(w.panels.edge));
                    unsafe { SetCapture(hwnd) };
                }
                _ => {}
            }
        }
        WM_CAPTURECHANGED => {
            // Also if something else ended it.
            if let Some(from) = with(|w| w.panels.gripped.take()).flatten() {
                with(|w| (from != w.panels.edge).then(|| w.settle_panels()));
            }
            with(|w| (w.panels.dragged, w.panels.pulled, w.panels.carried) = (None, None, None));
        }
        WM_LBUTTONUP if with(|w| w.panels.gripped.is_some()) == Some(true) => {
            let _ = unsafe { ReleaseCapture() };
            point(at, false);
        }
        WM_LBUTTONUP => {
            let (dragged, pulled, moved) = with(|w| {
                let p = &mut w.panels;
                if p.pulled.is_some() && p.moved {
                    let _ = p.pins.save();
                }
                (p.dragged.take(), p.pulled.take(), std::mem::take(&mut p.moved))
            })
            .unwrap_or_default();
            let carried = with(|w| w.panels.carried.take()).flatten();
            if dragged.is_some() || pulled.is_some() || carried.is_some() {
                let _ = unsafe { ReleaseCapture() };
            }
            let hit = point(at, false);
            if let Some(key) = carried.filter(|k| !hit.as_ref().is_some_and(|h| h.1 == Hit::Tray(k.clone()))) {
                let on_drawer = with(|w| {
                    let on = hit.as_ref().is_some_and(|h| h.1 == Hit::Action("drawer".into()));
                    on || w.panels.drawer_open() && w.panels.on_popup(hwnd, position(lparam))
                });
                if on_drawer == Some(true) {
                    tray::put_beside_clock(&key, false);
                    with(|w| w.refresh_panels());
                }
                return LRESULT(0);
            }
            match (hit, dragged) {
                (Some((_, Hit::Window(..) | Hit::Pinned(_) | Hit::Nothing)), _) if moved => {}
                // The same for all windows of what is pinned.
                (Some((_, Hit::Action(a))), None)
                    if pulled.is_some()
                        && a.starts_with("desktop:")
                        && with(|w| w.panels.list.first().is_some_and(|p| joined(&p.elements))) == Some(true) =>
                {
                    let windows = |w: &mut window::Window| -> Vec<isize> {
                        w.panels.windows_of(pulled.unwrap_or_default()).map(|t| t.window).collect()
                    };
                    send_all(with(windows).unwrap_or_default(), &a);
                }
                // Let go of elsewhere.
                (Some((_, ref hit)), None) if pulled.is_some_and(|p| *hit != Hit::Pinned(p)) => {}
                // Dropped on a desktop.
                (Some((n, Hit::Action(a))), Some(window)) => {
                    send_all(with(|w| w.panels.windows_at(n, window)).unwrap_or_default(), &a);
                }
                (Some((n, Hit::Window(window, active))), Some(d)) if window == d => {
                    click(n, Hit::Window(window, active));
                }
                (Some((_, Hit::Tray(key))), None)
                    if with(|w| w.panels.flyout_of(&Hit::Tray(key.clone()))).flatten().is_none() =>
                {
                    tell(&key, WM_LBUTTONUP);
                }
                (Some((n, hit)), None) => click(n, hit),
                _ => {}
            }
        }
        // Louder and quieter over the icon.
        WM_MOUSEWHEEL => {
            let on = with(|w| {
                let n = w.panels.list.iter().position(|p| p.hwnd == hwnd)?;
                w.panels.flyout_of(&w.panels.hit(n))
            });
            let anywhere = with(|w| w.turns_volume()) == Some(true);
            if (on.flatten() == Some(flyout::About::Sound) || anywhere)
                && let Ok(level) = crate::sound::change(wheel(wparam))
            {
                with(|w| {
                    w.panels.say_volume(&w.menu.skin, hwnd, level);
                    w.read_flyout();
                    w.run_panels();
                });
            }
        }
        // Another window of the same, or an end to this one.
        WM_MBUTTONUP => {
            let Some((n, hit)) = point(at, false) else { return LRESULT(0) };
            let windows = with(|w| w.closes_on_middle_click().then(|| w.panels.windows_on(n, &hit))).flatten();
            if let Some(last) = windows.unwrap_or_default().last() {
                close_all(vec![*last]);
                return LRESULT(0);
            }
            match hit {
                Hit::Pinned(i) => {
                    if let Some(Some((file, _))) = with(|w| w.panels.pinned_at(i)) {
                        window::open(&file);
                    }
                }
                Hit::Window(window, _) => {
                    if let Some(item) = window::app_of_window(window).and_then(|a| a.item) {
                        window::open(&item);
                    }
                }
                _ => {}
            }
        }
        WM_RBUTTONDOWN => {
            with(|w| w.panels.hush());
            if let Some((_, Hit::Tray(key))) = point(at, false) {
                tell(&key, msg);
            }
        }
        WM_RBUTTONUP => {
            if let Some((n, hit)) = point(at, false) {
                right_click(hwnd, n, hit);
            }
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

extern "system" fn popup_procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let point = |at: Option<(i32, i32)>, pressed: bool| {
        with(|w| {
            let scale = w.panels.list.get(w.panels.popup.as_ref()?.panel)?.scale;
            let drawer = w.panels.keys(false).len();
            let p = w.panels.popup.as_mut()?;
            let count = |e: &Element| vec![false; if e.kind == Kind::Tray { drawer } else { p.fitting }];
            let on = |p: &Popup| (under(&p.elements, p.mouse, count), p.pressed);
            let before = on(p);
            p.mouse = at.map(|(x, y)| (x as f32 / scale, y as f32 / scale));
            p.pressed = pressed;
            let same = on(p) == before;
            p.left = Instant::now();
            if p.mouse.is_none() || matches!(p.what, Some(What::Previews(..))) {
                p.look();
            }
            if !same {
                w.panels.paint_popup(&w.menu.skin);
            }
            w.panels.popup_hit()
        })
        .flatten()
    };
    let at = Some(position(lparam));
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => unsafe {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut paint);
            with(|w| {
                if let Some(p) = &w.panels.popup {
                    let from = Some(p.painter.dc());
                    let _ = BitBlt(dc, 0, 0, p.painter.width, p.painter.height, from, 0, 0, SRCCOPY);
                }
            });
            let _ = EndPaint(hwnd, &paint);
        },
        WM_MOUSEMOVE => {
            if let Some(Inside::Tray(key)) = point(at, wparam.0 & 1 != 0) {
                tell(&key, msg);
            }
            if let Some(Some(act)) = with(|w| w.panels.slide_level(&w.menu.skin)) {
                window::act(act);
            }
            track_leaving(hwnd);
        }
        WM_MOUSELEAVE if NO_MOUSE.get() && wparam.0 == 0 => {}
        WM_MOUSELEAVE => {
            point(None, false);
        }
        WM_MOUSEWHEEL => {
            let act = with(|w| {
                let act = w.panels.roll(&w.menu.skin, (wparam.0 >> 16) as i16 as f32 / WHEEL_DELTA as f32);
                w.ask_for_icons();
                act
            });
            act.flatten().into_iter().for_each(window::act);
        }
        WM_CAPTURECHANGED => {
            with(|w| {
                w.panels.carried = None;
                w.panels.popup.as_mut().map(|p| p.grabbed = None)
            });
        }
        WM_LBUTTONUP if with(|w| w.panels.popup.as_mut()?.grabbed.take()).flatten().is_some() => {
            let _ = unsafe { ReleaseCapture() };
        }
        // Out of the drawer.
        WM_LBUTTONUP
            if with(|w| w.panels.carried.is_some() && w.panels.on_panel(hwnd, position(lparam))) == Some(true) =>
        {
            let key = with(|w| w.panels.carried.take()).flatten();
            let _ = unsafe { ReleaseCapture() };
            tray::put_beside_clock(&key.unwrap_or_default(), true);
            with(|w| {
                w.panels.close_popup();
                w.refresh_panels();
            });
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONUP => {
            let hit = point(at, msg == WM_LBUTTONDOWN);
            if let (Some(Inside::Tray(key)), WM_LBUTTONDOWN) = (&hit, msg) {
                with(|w| w.panels.carried = Some(key.clone()));
                unsafe { SetCapture(hwnd) };
            }
            if msg == WM_LBUTTONUP && with(|w| w.panels.carried.take()).flatten().is_some() {
                let _ = unsafe { ReleaseCapture() };
            }
            if matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) {
                let took = with(|w| {
                    let p = w.panels.popup.as_mut()?;
                    let (x, y) = p.mouse?;
                    p.grabbed = match &p.what {
                        Some(What::Flyout(f)) => f.slider_at(x, y),
                        Some(What::Previews(_, s)) => s.has_slider_at(p.strip, x, y).then_some(0),
                        _ => None,
                    };
                    p.grabbed?;
                    w.panels.slide_level(&w.menu.skin)
                });
                if let Some(Some(act)) = took {
                    unsafe { SetCapture(hwnd) };
                    window::act(act);
                }
            }
            let of_drawer = |key: &str| with(|w| w.panels.flyout_of(&Hit::Tray(key.into()))).flatten();
            match (hit, msg) {
                (Some(Inside::Act(act)), WM_LBUTTONUP) => window::act(act),
                (Some(Inside::Act(_)), _) => {}
                (Some(Inside::Offer(does)), WM_LBUTTONUP) => take_offer(does),
                (Some(Inside::Folder(folder::Inside::Go(path))), WM_LBUTTONUP) => window::go_to_folder(&path),
                (Some(Inside::Folder(folder::Inside::Open(path))), WM_LBUTTONUP) => {
                    with(|w| w.panels.close_popup());
                    window::open(&path);
                }
                (Some(Inside::Tray(key)), WM_LBUTTONDOWN | WM_LBUTTONDBLCLK) if of_drawer(&key).is_some() => {}
                (Some(Inside::Tray(key)), WM_LBUTTONUP) if of_drawer(&key).is_some() => {
                    let about = of_drawer(&key);
                    with(|w| {
                        let n = w.panels.popup.as_ref()?.panel;
                        w.toggle_flyout(about?, n, Hit::Action("drawer".into()));
                        Some(())
                    });
                }
                (Some(Inside::Tray(key)), _) if msg != WM_MBUTTONUP => tell(&key, msg),
                (Some(Inside::Window(window)), WM_LBUTTONUP) => {
                    // First, so that the others do not come back in between.
                    switch_to(window, false);
                    with(|w| w.panels.hush());
                }
                (Some(Inside::Close(window)), WM_LBUTTONUP)
                | (Some(Inside::Window(window) | Inside::Close(window)), WM_MBUTTONUP) => {
                    with(|w| w.panels.popup.as_mut().map(|p| p.peek(None)));
                    let hwnd = Some(HWND(window as _));
                    let _ = unsafe { PostMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)) };
                }
                _ => {}
            }
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(window: isize) -> Task {
        Task {
            window,
            title: "a".into(),
            icon: "a".into(),
            active: false,
            minimized: false,
            flashing: false,
            progress: None,
            badge: None,
            count: 1,
        }
    }

    #[test]
    fn white_icons_get_dark() {
        const W: [u8; 4] = [255; 4];
        const R: [u8; 4] = [30, 30, 220, 255];
        // A frame of 0, and in it 8 by 8 of these.
        let made = |of: &dyn Fn(usize, usize) -> [u8; 4]| {
            let one = |n: usize| {
                let (x, y) = (n % 10, n / 10);
                if (1..9).contains(&x) && (1..9).contains(&y) { of(x - 1, y - 1) } else { [0; 4] }
            };
            let mut p = Picture { width: 10, height: 10, pixels: (0..100).flat_map(one).collect() };
            darken(&mut p);
            move |x: usize, y: usize| p.pixels[((y + 1) * 10 + x + 1) * 4]
        };
        let all_white = made(&|_, _| W);
        assert!(all_white(0, 0) < 60 && all_white(4, 4) < 60);
        // White letters on a red one stay.
        assert_eq!(made(&|x, y| if (3..5).contains(&x) && (3..5).contains(&y) { W } else { R })(3, 3), 255);
        // A red mark with a white cross on a white icon.
        let marked = made(&|x, y| match (x, y) {
            (6, 6) => W,
            (5..8, 5..8) => R,
            _ => W,
        });
        assert_eq!((marked(6, 6), marked(5, 5)), (255, 30));
        assert!(marked(0, 0) < 60);
    }

    #[test]
    fn previews_fit_on_the_screen() {
        for (count, shown) in [(1, 1), (3, 3), (9, 9), (90, 18)] {
            let ([w, h], cells) = preview_cells(count, 2000.0, 24.0, MARGIN);
            assert_eq!(cells.len(), shown);
            assert!(w <= 2000.0 && cells.iter().all(|c| c[0] + c[2] <= w && c[1] + c[3] <= h && c[2] >= NARROW));
        }
    }

    #[test]
    fn previews_follow_at_once_except_on_the_way_to_them() {
        let window = Hit::Window(1, false);
        assert_eq!(rest(None, &window), REST);
        assert_eq!(rest(Some(&Hit::Pinned(0)), &Hit::Pinned(1)), Duration::ZERO);
        assert_eq!(rest(Some(&Hit::Window(2, true)), &window), Duration::ZERO);
        assert_eq!(rest(Some(&Hit::Pinned(0)), &window), CROSSING);
        assert!(window.same(&Hit::Window(1, true)) && !window.same(&Hit::Window(2, false)));
    }

    #[test]
    fn numbers_are_for_pins_and_then_for_other_apps() {
        let mut p = Panels { targets: vec!["x".into(), "y".into()], ..Panels::default() };
        p.pins.items = vec!["x.lnk".into(), "y.lnk".into()];
        for (window, app) in [(1, "x"), (2, "z"), (3, "x"), (4, ""), (5, "z"), (6, "")] {
            p.programs.insert(window.to_string(), app.into());
            p.tasks.push((Task { icon: window.to_string(), active: window == 5, ..task(window) }, 0));
        }
        let of = |i| p.of_number(i);
        assert_eq!(of(0), (Some("x.lnk".into()), Some((1, false))));
        assert_eq!(of(1), (Some("y.lnk".into()), None));
        assert_eq!((of(2).1, of(3).1, of(4).1, of(5).1), (Some((2, false)), Some((4, false)), Some((6, false)), None));
        p.tasks.iter_mut().for_each(|t| t.0.active = t.0.window == 1);
        assert_eq!(p.of_number(0).1, Some((3, false)));
        // Separators have none.
        p.pins.items.insert(1, SEPARATOR.into());
        p.targets.insert(1, String::new());
        let of = |i| p.of_number(i);
        assert_eq!((of(1).0, of(2).1, p.pinned_at(1)), (Some("y.lnk".into()), Some((2, false)), None));
        assert!(p.is_separator(1) && !p.is_separator(2) && !p.is_separator(9));
    }

    #[test]
    fn separators_are_narrow() {
        let list = crate::skin::load(crate::skin::DEFAULT).unwrap().panel.unwrap().laid_out(1210.0, false);
        let own = list.into_iter().find(|e| e.kind == Kind::Pinned).unwrap();
        let row = Element { rect: [10.0, 0.0, 500.0, 40.0], row: 50.0, gap: 2.0, column: false, ..own };
        let all = slots(&row, &[false, true, false]);
        assert_eq!([all[0][0], all[1][0], all[2][0]], [10.0, 60.0, 74.0]);
        assert_eq!([all[0][2], all[1][2]], [48.0, 12.0]);
        // Two beside each other, a line, and one more.
        let column = Element { rect: [0.0, 0.0, 100.0, 500.0], row: 40.0, column: true, kind: Kind::Pinned, ..row };
        let all = slots(&column, &[false, false, true, false]);
        assert_eq!([all[0][1], all[1][1], all[2][1], all[3][1]], [0.0, 0.0, 40.0, 54.0]);
        assert_eq!((all[2][0], all[2][2], all[3][0]), (0.0, 100.0, 0.0));
    }

    #[test]
    fn hides_as_it_is_written() {
        #[derive(Deserialize, Serialize, PartialEq, Debug)]
        struct One {
            a: Hides,
        }
        for (text, a) in [("true", Hides::Always), ("false", Hides::Never), ("\"overlapped\"", Hides::Overlapped)] {
            assert_eq!(toml::from_str::<One>(&format!("a = {text}")).unwrap(), One { a });
            assert_eq!(toml::to_string(&One { a }).unwrap().trim(), format!("a = {text}"));
        }
        assert!(toml::from_str::<One>("a = \"never\"").unwrap_err().to_string().contains("overlapped"));
    }

    #[test]
    fn an_app_gets_one_button_where_there_is_little_room() {
        let list = crate::skin::load(crate::skin::DEFAULT).unwrap().panel.unwrap().laid_out(1210.0, false);
        let programs: HashMap<_, _> =
            (0..30).map(|i| (i.to_string(), if i == 7 { String::new() } else { (i % 3).to_string() })).collect();
        let tasks = |n: isize| -> Vec<Task> {
            (0..n).map(|i| Task { icon: i.to_string(), active: i == 4, title: i.to_string(), ..task(i) }).collect()
        };
        assert_eq!(buttons(tasks(8), &programs, &list).len(), 8);
        let few = buttons(tasks(30), &programs, &list);
        // One of which nobody knows the app is on its own.
        assert_eq!(few.iter().map(|t| t.window).collect::<Vec<_>>(), [0, 1, 2, 7]);
        assert_eq!((few[1].active, &*few[1].title, &*few[3].title), (true, "9 \u{b7} 4", "7"));
    }

    #[test]
    fn what_is_pinned_takes_its_windows_if_they_are_joined() {
        let mut list = crate::skin::load(crate::skin::DEFAULT).unwrap().panel.unwrap().laid_out(1210.0, false);
        let targets = ["x", "", "y"].map(String::from);
        let programs: HashMap<_, _> =
            [("1", "x"), ("2", "z"), ("3", "x"), ("4", "")].map(|(k, p)| (k.to_string(), p.to_string())).into();
        let tasks = || -> Vec<Task> {
            let one = |w: isize| Task { icon: w.to_string(), active: w == 3, minimized: w == 1, ..task(w) };
            (1..=5).map(one).collect()
        };
        let windows = |all: &[Task]| all.iter().map(|t| t.window).collect::<Vec<_>>();
        let (open, rest) = share_out(tasks(), &programs, &targets, &list);
        assert!(open.is_empty() && windows(&rest) == [1, 2, 3, 4, 5]);
        list.iter_mut().filter(|e| e.kind == Kind::Pinned).for_each(|e| e.joined = true);
        let (open, rest) = share_out(tasks(), &programs, &targets, &list);
        // Of which nobody knows the app is not of what has none.
        assert_eq!(windows(&rest), [2, 4, 5]);
        let first = open[0].as_ref().unwrap();
        assert_eq!((first.window, first.count, first.active, first.minimized), (1, 2, true, false));
        assert!(open.len() == 3 && open[1].is_none() && open[2].is_none());
    }

    #[test]
    fn a_packed_panel_has_no_gaps() {
        let all = crate::skin::load("win7").unwrap().panel.unwrap().laid_out(1280.0, false);
        let get = |all: &[Element], kind| all.iter().find(|e| e.kind == kind).unwrap().rect;
        let drawer = |all: &[Element]| all.iter().find(|e| e.action == "drawer").unwrap().rect;
        let mut packed = all.clone();
        pack(&mut packed, Edge::Bottom, &[false; 3], 2);
        let [pinned, windows, tray] = [Kind::Pinned, Kind::Windows, Kind::Tray].map(|k| get(&packed, k));
        assert_eq!(pinned[0] + pinned[2], windows[0]);
        assert_eq!((pinned[2], tray[2]), (3.0 * 62.0, 2.0 * 24.0));
        // The end of the tray stays where it is, and all before it moves as far.
        let before = get(&all, Kind::Tray);
        assert_eq!(tray[0] + tray[2], before[0] + before[2]);
        assert_eq!(drawer(&packed)[0] - drawer(&all)[0], tray[0] - before[0]);
        // However much is pinned, there is room for windows.
        pack(&mut packed, Edge::Bottom, &[false; 90], 2);
        assert!(get(&packed, Kind::Windows)[2] >= 100.0);
        let mut side = all.clone();
        pack(&mut side, Edge::Left, &[false; 3], 2);
        assert_eq!(get(&side, Kind::Tray), before);
    }

    #[test]
    fn what_is_pinned_can_be_snug() {
        let all = crate::skin::load("win98").unwrap().panel.unwrap().laid_out(1280.0, false);
        let get = |all: &[Element], kind| all.iter().find(|e| e.kind == kind).unwrap().rect;
        let after = |pins| {
            let mut packed = all.clone();
            pack(&mut packed, Edge::Bottom, &vec![false; pins], 3);
            [Kind::Pinned, Kind::Windows].map(|k| get(&packed, k))
        };
        let gap = get(&all, Kind::Windows)[0] - get(&all, Kind::Pinned)[0] - get(&all, Kind::Pinned)[2];
        let end = |r: [f32; 4]| r[0] + r[2];
        for pins in [0, 2, 9, 200] {
            let [pinned, windows] = after(pins);
            assert_eq!(windows[0] - end(pinned), gap);
            assert_eq!(end(windows), end(after(1)[1]));
            assert!(windows[2] >= 100.0 && pinned[2] >= 23.0);
        }
        assert_eq!(after(2)[0][2], 46.0);
    }

    #[test]
    fn windows_without_titles_are_one_for_each_app() {
        let mut list = crate::skin::load(crate::skin::DEFAULT).unwrap().panel.unwrap().laid_out(1210.0, false);
        list.iter_mut().filter(|e| e.kind == Kind::Windows).for_each(|e| e.align = Align::Center);
        let programs: HashMap<_, _> = (0..3).map(|i| (i.to_string(), (i % 2).to_string())).collect();
        let tasks = (0..3).map(|i| Task { icon: i.to_string(), ..task(i) }).collect();
        assert_eq!(buttons(tasks, &programs, &list).iter().map(|t| t.count).collect::<Vec<_>>(), [2, 1]);
    }

    #[test]
    fn windows_move_together() {
        let moved = |from: &[isize], to: &[isize]| {
            let mut order: Vec<_> = (1..=6).map(|w| (w, String::new())).collect();
            assert!(shift_all(&mut order, from, to));
            order.iter().map(|o| o.0).collect::<Vec<_>>()
        };
        assert_eq!(moved(&[1], &[3]), [2, 3, 1, 4, 5, 6]);
        assert_eq!(moved(&[5], &[2]), [1, 5, 2, 3, 4, 6]);
        assert_eq!(moved(&[1, 3], &[2, 5]), [2, 4, 5, 1, 3, 6]);
        assert_eq!(moved(&[4, 6], &[1, 2]), [4, 6, 1, 2, 3, 5]);
        assert!(!shift_all(&mut vec![], &[1], &[2]));
    }

    #[test]
    fn new_windows_go_beside_those_of_their_app() {
        let place = |app| place_for(app, ["a", "b", "a", "", "c"].into_iter());
        assert_eq!((place("a"), place("b"), place("c")), (3, 2, 5));
        assert_eq!((place("d"), place("")), (5, 5));
    }

    #[test]
    fn windows_are_shown_where_the_settings_say() {
        let tasks = [(task(1), 7), (task(2), 8)];
        let of =
            |mode, first, monitor| shown_on(&tasks, mode, first, monitor).iter().map(|t| t.window).collect::<Vec<_>>();
        assert_eq!(of(0, false, 7), [1, 2]);
        assert_eq!((of(1, true, 7), of(1, false, 8)), (vec![1, 2], vec![2]));
        assert_eq!((of(2, true, 7), of(2, false, 8)), (vec![1], vec![2]));
    }

    #[test]
    fn buttons_never_leave_the_panel() {
        for skin in crate::skin::built_in() {
            let Some(panel) = skin.panel else { continue };
            // The smallest screen there is any use for.
            let wide = if panel.size[0] > 0.0 { panel.size[0] } else { 1280.0 };
            for e in [true, false].into_iter().flat_map(|media| panel.laid_out(wide, media)) {
                stays_inside(&e, [wide, panel.size[1]], &skin.name);
            }
            for (edge, pins) in [(Edge::Left, 0), (Edge::Right, 8), (Edge::Left, 40)] {
                let mut pins = vec![false; pins];
                pins.iter_mut().skip(2).step_by(5).for_each(|p| *p = true);
                let pins = &pins[..];
                for high in [panel.needs(pins), 1080.0] {
                    let size = [panel.thick(edge), high.max(panel.needs(pins))];
                    let all = [true, false].map(|media| panel.arranged(edge, size, media, pins));
                    // Pictures may be a little wider than the button they are on.
                    let parts =
                        all.iter().flatten().filter(|e| e.column || e.kind == Kind::Tray || !e.action.is_empty());
                    parts.for_each(|e| stays_inside(e, size, &skin.name));
                }
            }
        }
        fn stays_inside(e: &Element, [wide, high]: [f32; 2], skin: &str) {
            let [x, y, w, h] = e.rect;
            assert!(x >= 0.0 && x + w <= wide + 0.01 && y >= 0.0 && y + h <= high + 0.01, "{skin}: {:?}", e.rect);
            for count in [0, 1, 6, 80] {
                let rects = match e.kind {
                    Kind::Pinned | Kind::Windows => slots(e, &vec![false; count]),
                    Kind::Tray => cells(e, count),
                    _ => return,
                };
                assert!(!e.column || rects.iter().all(|r| r[2] > 0.0 && r[3] > 0.0), "{skin}");
                assert!(rects.iter().all(|r| r[0] + r[2] <= x + w + 0.01 && r[1] >= y && r[1] + r[3] <= y + h + 0.01));
            }
        }
    }

    #[test]
    fn a_panel_goes_to_the_edge_it_is_dragged_to() {
        let screen = RECT { left: 1920, top: 0, right: 3840, bottom: 1080 };
        let to = |now, x, y| edge_at(POINT { x: 1920 + x, y }, screen, now, 80);
        // Not in the corners of where it is.
        assert_eq!((to(Edge::Bottom, 2, 1070), to(Edge::Bottom, 1900, 1000)), (None, None));
        assert_eq!((to(Edge::Bottom, 5, 700), to(Edge::Bottom, 1900, 500)), (Some(Edge::Left), Some(Edge::Right)));
        assert_eq!((to(Edge::Bottom, 900, 300), to(Edge::Bottom, 900, 700)), (Some(Edge::Top), None));
        assert_eq!((to(Edge::Left, 60, 1079), to(Edge::Left, 700, 1000)), (None, Some(Edge::Bottom)));
    }

    #[test]
    fn what_opens_is_beside_the_panel() {
        let screen = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let of = |edge, bar, at| beside(edge, at, bar, screen, [300, 200], 3);
        let at = |x, y| RECT { left: x, top: y, right: x + 40, bottom: y + 40 };
        let bottom = RECT { top: 1000, ..screen };
        assert_eq!(
            (of(Edge::Bottom, bottom, at(500, 1010)), of(Edge::Bottom, bottom, at(0, 1010))),
            ((370, 797), (0, 797))
        );
        assert_eq!(of(Edge::Top, RECT { bottom: 80, ..screen }, at(500, 10)), (370, 83));
        let left = RECT { right: 100, ..screen };
        assert_eq!((of(Edge::Left, left, at(10, 500)), of(Edge::Left, left, at(10, 1030))), ((103, 420), (103, 880)));
        assert_eq!(of(Edge::Right, RECT { left: 1820, ..screen }, at(1830, 0)), (1517, 0));
    }

    #[test]
    fn a_panel_hides_only_when_nobody_needs_it() {
        let start = Instant::now();
        let later = |ms| start + Duration::from_millis(ms);
        let mut left = None;
        // It waits a moment, in case the mouse comes back.
        assert!(stays(true, true, false, false, &mut left, start));
        assert!(stays(true, true, false, false, &mut left, later(300)));
        assert!(stays(true, true, false, true, &mut left, later(400)));
        assert!(stays(true, true, false, false, &mut left, later(700)));
        assert!(!stays(true, true, false, false, &mut left, later(1200)));
        // Being needed does not bring it, and what fills the screen always sends it away.
        assert!(!stays(false, true, false, true, &mut None, start));
        assert!(!stays(true, true, true, true, &mut None, start) && !stays(true, false, true, true, &mut None, start));
        assert!(stays(false, false, false, false, &mut None, start));
    }
}
