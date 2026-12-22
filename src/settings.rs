//! The window where everything can be set. It has the look of the skin, and whatever is changed in it
//! is seen at once.

use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::apps::{self, Picture};
use crate::form::{self, Look, Row, Spot};
use crate::line::{Did, Line};
use crate::paint::{Painter, View, under};
use crate::panel::{Hides, joined};
use crate::preview::{self, Wanted};
use crate::shape::PARTS;
use crate::side::Edge;
use crate::skin::{self, Align, Element, Kind, Skin};
use crate::tweak::{Tweak, colors_of, hex, hsv, of_hsv, rgba};
use crate::widget::{KINDS, MOST, Widget};
use crate::{Config, Place, home, update, window};

const CLASS: PCWSTR = w!("TurboWalnut-settings");
const WM_PICTURE: u32 = WM_APP + 1;
/// Looks whether something was changed elsewhere.
const TIMER: usize = 1;
const EVERY: u32 = 500;
const FRAME: Duration = Duration::from_millis(15);
/// In units of the skin.
const SIZE: [f32; 2] = [880.0, 660.0];
const LEAST: [f32; 2] = [330.0, 360.0];
const TOP: f32 = 40.0;
const SIDE: f32 = 176.0;
const PAD: f32 = 20.0;
/// Narrower than this, the pages are above, without their names.
const NARROW: f32 = 600.0;
/// How far from the edge the mouse takes hold of it.
const EDGE: f32 = 6.0;
const MOST_LETTERS: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Skins,
    Colors,
    Taskbar,
    Bar,
    Menu,
    Widgets,
    General,
}

const PAGES: [(Page, &str, &str); 7] = [
    (Page::Skins, "\u{E790}", "Skins"),
    (Page::Colors, "\u{E771}", "Appearance"),
    (Page::Taskbar, "\u{E90E}", "Taskbar"),
    (Page::Bar, "\u{E8A0}", "Top bar"),
    (Page::Menu, "\u{E700}", "Start menu"),
    (Page::Widgets, "\u{E74C}", "Clock and widgets"),
    (Page::General, "\u{E713}", "General"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Flag {
    Panel,
    Locked,
    WheelVolume,
    MiddleCloses,
    Titles,
    Joined,
    Part(&'static str),
    WindowsKey,
    Files,
    Pages,
    Learn,
    Seconds,
    Updates,
    Autostart,
    TopBar,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Slide {
    Scale,
    TaskbarScale,
    BarScale,
    Gap,
    Icons,
    Buttons,
    Hue,
    Strength,
    Light,
    Round,
    Text,
    /// Of the color that is open.
    ColorHue,
    ColorStrength,
    ColorLight,
    ColorSolid,
    Wide(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Field {
    Hotkey,
    Font,
    Color,
    Name,
    Run(usize),
    Link(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    Reset,
    ResetColor,
    CloseColor,
    ColorBar,
    OpenBars,
    MakeOwn,
    Share,
    OpenFolder,
    EditText,
    DeleteSkin,
    AddWidget(&'static str),
    RemoveWidget(usize),
    ShowMenu,
    Forget,
    CheckUpdates,
    BackUp,
    Restore,
    OpenConfig,
    Website,
    Quit,
}

#[derive(Clone, Debug, PartialEq)]
enum Knob {
    Close,
    Minimize,
    Page(Page),
    Flag(Flag),
    Slide(Slide),
    Field(Field),
    Press(Press),
    Edge(Edge),
    Hides(Hides),
    Place(Place),
    Font(&'static str),
    Hours(Option<bool>),
    Skin(String),
    Bar(String),
    /// Whether the bar is customized, and not the skin.
    OfBar(bool),
    Color(String),
    Every(usize, u64),
}

/// The bar somebody gets who only turns it on.
const FIRST_BAR: &str = "glass";
const FONTS: [&str; 8] = ["", "Segoe UI", "Tahoma", "Verdana", "Georgia", "Consolas", "Bahnschrift", "Comic Sans MS"];
const TIMES: [(u64, &str); 7] = [
    (2, "2 sec"),
    (10, "10 sec"),
    (60, "1 min"),
    (300, "5 min"),
    (1800, "30 min"),
    (3600, "1 hour"),
    (21_600, "6 hours"),
];
const WEATHER: &str = "curl -s \"https://wttr.in/?format=3\"";

impl Slide {
    /// From where to where it goes, and in which steps.
    fn range(self) -> (f32, f32, f32) {
        match self {
            Self::Scale | Self::TaskbarScale | Self::BarScale => (0.5, 2.0, 0.05),
            Self::Gap => (0.0, 48.0, 1.0),
            Self::Icons => (0.5, 1.6, 0.05),
            Self::Buttons => (0.5, 2.5, 0.05),
            Self::Hue => (-180.0, 180.0, 1.0),
            Self::Strength => (0.0, 2.0, 0.05),
            Self::Light => (-0.6, 0.6, 0.02),
            Self::Round => (0.0, 3.0, 0.1),
            Self::Text => (0.7, 1.4, 0.05),
            Self::ColorHue => (0.0, 360.0, 1.0),
            Self::ColorStrength | Self::ColorLight | Self::ColorSolid => (0.0, 1.0, 0.01),
            Self::Wide(_) => (40.0, 400.0, 5.0),
        }
    }

    fn at(self, value: f32) -> f32 {
        let (from, to, _) = self.range();
        ((value - from) / (to - from)).clamp(0.0, 1.0)
    }

    fn value(self, at: f32) -> f32 {
        let (from, to, step) = self.range();
        // Written out as people would.
        ((((to - from) * at.clamp(0.0, 1.0) / step).round() * step + from) * 1000.0).round() / 1000.0
    }

    fn says(self, value: f32) -> String {
        match self {
            Self::Hue | Self::ColorHue => format!("{value:.0}\u{b0}"),
            Self::Gap if value < 0.5 => "Off".into(),
            Self::Gap => format!("{value:.0} px"),
            Self::Wide(_) => format!("{value:.0}"),
            Self::Light if value.abs() >= 0.005 => format!("{:+.0}%", value * 100.0),
            Self::Light => "0%".into(),
            _ => format!("{:.0}%", value * 100.0),
        }
    }
}

/// All that is shown and can be changed elsewhere too.
#[derive(Clone, PartialEq)]
struct Now {
    config: Config,
    tweak: Tweak,
    /// The skin that is seen, which may only be tried on, and how often one was put on.
    worn: (String, u32),
    autohide: Hides,
    of_bar: bool,
    autostart: bool,
}

struct Settings {
    hwnd: HWND,
    /// How large it is if it is only drawn into a file.
    drawn: Option<[f32; 2]>,
    now: Now,
    skin: Skin,
    look: Look,
    painter: Painter,
    scale: f32,
    page: Page,
    scroll: f32,
    /// How far the page goes.
    long: f32,
    elements: Vec<Element>,
    spots: Vec<Spot<Knob>>,
    mouse: Option<(f32, f32)>,
    /// What the mouse went down on.
    held: Option<Spot<Knob>>,
    /// Changed with the keys, and not written down yet.
    unsaved: Option<Instant>,
    typing: Option<(Knob, Line)>,
    selecting: bool,
    /// When a slider was last moved with the mouse.
    slid: Instant,
    /// What the Tab key has come to.
    focus: Option<Knob>,
    /// The color that is open, and what its sliders say. A gray has no hue, but the slider does.
    color: Option<(String, [f32; 3], u8)>,
    /// Asked about already.
    sure: Option<Press>,
    note: String,
    name: String,
    bars: Vec<(String, String)>,
    skins: Vec<(String, String)>,
    wanted: Sender<Wanted>,
    done: Receiver<(String, Picture)>,
    /// What pictures were asked for, to do so only once for each look.
    asked: Vec<(String, Tweak, u32)>,
}

thread_local! {
    static SETTINGS: RefCell<Option<Settings>> = const { RefCell::new(None) };
}

/// The window, if it is open.
static OPEN: AtomicIsize = AtomicIsize::new(0);

pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed) != 0
}

fn with<T>(f: impl FnOnce(&mut Settings) -> T) -> Option<T> {
    SETTINGS.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

fn read_now() -> Option<(Now, Skin)> {
    let autostart = apps::starts_with_windows();
    window::with(|w| {
        let config = w.menu.config.clone();
        let now = Now {
            tweak: w.menu.tweak_of(&w.menu.tweaked()),
            worn: w.menu.worn(),
            autohide: w.hides(),
            of_bar: w.menu.of_bar,
            config,
            autostart,
        };
        (now, w.menu.skin.clone())
    })
}

/// Opens it, or brings it to the front.
pub fn open(page: Option<Page>) {
    let there = HWND(OPEN.load(Ordering::Relaxed) as _);
    if !there.is_invalid() {
        if let Some(page) = page {
            with(|s| s.turn_to(page));
        }
        unsafe {
            if IsIconic(there).as_bool() {
                let _ = ShowWindow(there, SW_RESTORE);
            }
            let _ = SetForegroundWindow(there);
        }
        return;
    }
    if let Err(e) = make(page.unwrap_or(Page::Skins)) {
        window::complain(&e.message());
    }
}

fn make(page: Page) -> Result<()> {
    let Some((now, skin)) = read_now() else { return Ok(()) };
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: CLASS,
            hIcon: LoadIconW(Some(instance), PCWSTR(1 as _)).unwrap_or_default(),
            ..Default::default()
        });
        let mut mouse = POINT::default();
        let _ = GetCursorPos(&mut mouse);
        let monitor = MonitorFromPoint(mouse, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dpi, mut dpi_y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        let scale = dpi as f32 / 96.0;
        let r = info.rcWork;
        let (across, down) = (r.right - r.left, r.bottom - r.top);
        let w = ((SIZE[0] * scale) as i32).min(across * 9 / 10);
        let h = ((SIZE[1] * scale) as i32).min(down * 9 / 10);
        // It can be made larger and smaller, but nothing of that is painted by Windows.
        let style = WS_POPUP | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX;
        let (x, y) = (r.left + (across - w) / 2, r.top + (down - h) / 2);
        let (wanted, for_painter) = channel();
        let (finished, done) = channel();
        let painter = Painter::alone()?;
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_APPWINDOW,
            CLASS,
            w!("Turbo Walnut settings"),
            style,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(instance),
            None,
        )?;
        let to = hwnd.0 as isize;
        thread::spawn(move || {
            preview::paint_all(for_painter, finished, move || {
                let _ = PostMessageW(Some(HWND(to as _)), WM_PICTURE, WPARAM(0), LPARAM(0));
            });
        });
        let mut new = Settings::new(hwnd, now, skin, painter, scale, page, wanted, done);
        new.paint();
        SETTINGS.with(|s| *s.borrow_mut() = Some(new));
        OPEN.store(to, Ordering::Relaxed);
        SetTimer(Some(hwnd), TIMER, EVERY, None);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(())
}

/// Draws a page into a file, as it is at first.
pub fn shot(id: &str, page: &str, file: &Path, wide: f32) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let page = PAGES.iter().find(|p| format!("{:?}", p.0).eq_ignore_ascii_case(page)).ok_or("there is no such page")?.0;
    let (scale, (finished, done)) = (1.5, channel());
    let (mut s, for_painter) = made_up(id, page, wide, scale, done)?;
    s.drawn = Some([wide, (s.long + SIZE[1] - s.content()[3]).max(300.0)]);
    s.open_first_color();
    s.arrange();
    s.wanted = channel().0;
    preview::paint_all(for_painter, finished, || {});
    while let Ok((name, picture)) = s.done.recv() {
        s.painter.add_image(name, &picture);
    }
    let [w, h] = s.size().map(|v| (v * scale) as i32);
    s.painter.resize(w, h)?;
    s.painter.paint(&s.skin, &s.elements, &View::default(), scale)?;
    window::write_png(&s.painter, file)
}

type Made = (Settings, Receiver<Wanted>);

/// Without a window, and with settings nobody has.
fn made_up(
    id: &str,
    page: Page,
    wide: f32,
    scale: f32,
    done: Receiver<(String, Picture)>,
) -> std::result::Result<Made, Box<dyn std::error::Error>> {
    let skin = skin::load(id)?;
    let widget = |show: &str| Widget { show: show.into(), ..Default::default() };
    let config = Config { skin: id.into(), widgets: vec![widget("network"), widget("")], ..Config::default() };
    let now = Now {
        config,
        tweak: Tweak::default(),
        worn: (id.into(), 0),
        autohide: Hides::Never,
        of_bar: false,
        autostart: true,
    };
    let (wanted, for_painter) = channel();
    let mut s = Settings::new(HWND::default(), now, skin, Painter::alone()?, scale, page, wanted, done);
    s.drawn = Some([wide, SIZE[1]]);
    s.arrange();
    Ok((s, for_painter))
}

impl Settings {
    #[allow(clippy::too_many_arguments)]
    fn new(
        hwnd: HWND,
        now: Now,
        skin: Skin,
        painter: Painter,
        scale: f32,
        page: Page,
        wanted: Sender<Wanted>,
        done: Receiver<(String, Picture)>,
    ) -> Self {
        let name = format!("My {}", skin.name);
        Self {
            hwnd,
            drawn: None,
            look: Look::of(&skin),
            skin,
            painter,
            scale,
            page,
            scroll: 0.0,
            long: 0.0,
            elements: vec![],
            spots: vec![],
            mouse: None,
            held: None,
            unsaved: None,
            typing: None,
            selecting: false,
            slid: Instant::now(),
            focus: None,
            color: None,
            sure: None,
            note: String::new(),
            name,
            skins: skin::named(),
            bars: skin::top_bars(),
            wanted,
            done,
            asked: vec![],
            now,
        }
    }

    fn open_first_color(&mut self) {
        if self.page == Page::Colors {
            self.color = self.colors().into_iter().next().map(|(key, c)| (key, hsv(c), c[3]));
        }
    }

    fn turn_to(&mut self, page: Page) {
        if self.page != page {
            (self.page, self.scroll, self.color) = (page, 0.0, None);
            (self.sure, self.typing, self.focus) = (None, None, None);
            self.note.clear();
        }
        self.paint();
    }

    fn rows(&self) -> Vec<Row<Knob>> {
        let (c, t) = (&self.now.config, &self.now.tweak);
        let switch = |flag, text: &str, about: &str, on| Row::Switch {
            knob: Knob::Flag(flag),
            text: text.into(),
            about: about.into(),
            on,
        };
        let slider = |slide: Slide, text: &str, value: f32| Row::Slider {
            knob: Knob::Slide(slide),
            text: text.into(),
            at: slide.at(value),
            says: slide.says(value),
            track: vec![],
        };
        let title = |text: &str| Row::Title(text.into());
        let note = |text: &str| Row::Note(text.into());
        let press = |press, text: &str| {
            let sure = self.sure == Some(press);
            (Knob::Press(press), if sure { "Click again to confirm".into() } else { text.to_string() })
        };
        let mut out = Vec::new();
        match self.page {
            Page::Skins => {
                out.push(note("Select a skin to apply it. To customize it, go to Appearance."));
                let picture = |(id, name): &(String, String)| {
                    (Knob::Skin(id.clone()), name.clone(), format!("skin:{id}"), *id == c.skin)
                };
                out.push(Row::Gallery(self.skins.iter().map(picture).collect()));
                let mut all = vec![press(Press::Share, "Export skin"), press(Press::OpenFolder, "Open skins folder")];
                if self.is_own() {
                    all.push(press(Press::EditText, "Edit skin file"));
                    all.push(press(Press::DeleteSkin, "Delete skin"));
                }
                out.push(Row::Buttons(all));
                out.push(note("To install a skin, open its .walnut file."));
            }
            Page::Colors => {
                if !c.top_bar.is_empty() {
                    let all = [(false, "Start menu and taskbar"), (true, "Top bar")];
                    out.push(Row::Choice {
                        text: "Customize".into(),
                        about: String::new(),
                        all: all.map(|(b, t)| (Knob::OfBar(b), t.to_string(), b == self.now.of_bar)).into(),
                    });
                }
                out.push(Row::Picture("now:skin".into(), preview::HIGH));
                out.push(title("Colors"));
                let turned = |by: f32| {
                    let color = self.key_color();
                    let [h, s, v] = hsv(color);
                    hex(of_hsv([h + by, s.max(0.5), v.max(0.6)], 255))
                };
                let hue = Slide::Hue;
                out.push(Row::Slider {
                    knob: Knob::Slide(hue),
                    text: "Hue".into(),
                    at: hue.at(t.hue),
                    says: hue.says(t.hue),
                    track: (0..=12).map(|i| turned(i as f32 * 30.0 - 180.0)).collect(),
                });
                out.push(slider(Slide::Strength, "Saturation", t.strength));
                out.push(slider(Slide::Light, "Brightness", t.light));
                out.push(title("Corners and text"));
                out.push(slider(Slide::Round, "Corner roundness", t.round));
                out.push(slider(Slide::Text, "Text size", t.text));
                let font = |f: &&'static str| {
                    let name = if f.is_empty() { "Skin default" } else { f };
                    (Knob::Font(f), name.to_string(), t.font == **f)
                };
                let all = FONTS.iter().map(font).collect();
                out.push(Row::Choice { text: "Font".into(), about: String::new(), all });
                out.push(self.field(Field::Font, "Custom font", &t.font, "Font name"));
                out.push(title("Individual colors"));
                out.push(note("Select a color to edit it."));
                out.extend(self.color_rows());
                out.push(title("Save as new skin"));
                if self.now.of_bar {
                    out.push(note("Changes to this bar are saved automatically."));
                    if !t.is_none() {
                        out.push(Row::Buttons(vec![press(Press::Reset, "Reset to default")]));
                    }
                    return out;
                }
                out.push(note(
                    "Changes to this skin are saved automatically. Save them as a new skin to keep the original \
                     as it is, or to edit the skin file yourself.",
                ));
                out.push(self.field(Field::Name, "Name", &self.name, "Skin name"));
                let mut all = vec![press(Press::MakeOwn, "Save as new skin"), press(Press::Share, "Export skin")];
                if !t.is_none() {
                    all.push(press(Press::Reset, "Reset to default"));
                }
                out.push(Row::Buttons(all));
            }
            Page::Taskbar => {
                out.push(switch(
                    Flag::Panel,
                    "Use the Turbo Walnut taskbar",
                    "Turn off to use the Windows taskbar",
                    c.panel,
                ));
                if !c.panel {
                    return out;
                }
                out.push(title("Position"));
                let edge = |e: Edge| (Knob::Edge(e), format!("{e:?}"), c.edge == e);
                let all = Edge::ALL.into_iter().map(edge).collect();
                out.push(Row::Choice { text: "Taskbar location on screen".into(), about: String::new(), all });
                out.push(switch(Flag::Locked, "Lock the taskbar", "Prevents it from being moved", c.locked));
                let hides = [
                    (Hides::Never, "Never"),
                    (Hides::Overlapped, "When a window overlaps it"),
                    (Hides::Always, "Always"),
                ];
                out.push(Row::Choice {
                    text: "Automatically hide the taskbar".into(),
                    about: "Move the mouse to the edge of the screen to show it".into(),
                    all: hides.map(|(h, t)| (Knob::Hides(h), t.to_string(), h == self.now.autohide)).into(),
                });
                out.push(title("Mouse"));
                out.push(switch(
                    Flag::WheelVolume,
                    "Scroll over the taskbar to change the volume",
                    "Turn off to only do this over the volume icon",
                    c.wheel_volume,
                ));
                out.push(switch(
                    Flag::MiddleCloses,
                    "Middle-click a window button to close the window",
                    "Turn off to open another window of the app",
                    c.middle_click_closes,
                ));
                out.push(title("Size"));
                out.push(slider(Slide::TaskbarScale, "Taskbar size", c.taskbar_scale));
                out.push(slider(Slide::Icons, "Icon size", c.icons));
                let (titles, joined) = self.buttons();
                if titles {
                    out.push(slider(Slide::Buttons, "Maximum button width", c.buttons));
                }
                out.push(switch(
                    Flag::Titles,
                    "Show labels on window buttons",
                    "Turn off to show one icon per app",
                    titles,
                ));
                out.push(switch(
                    Flag::Joined,
                    "Combine pinned apps with their windows",
                    "Uses a single button for both",
                    joined,
                ));
                out.push(title("Taskbar items"));
                for (part, name) in PARTS {
                    out.push(switch(Flag::Part(part), name, "", !c.hide.iter().any(|h| h == part)));
                }
                out.push(note("Drag items on the taskbar to reorder them. Drag an app onto the taskbar to pin it."));
            }
            Page::Bar => {
                let there = !c.top_bar.is_empty();
                out.push(switch(
                    Flag::TopBar,
                    "Show a bar at the top of the screen",
                    "Works with any skin, and with the Windows taskbar",
                    there,
                ));
                let picture = |(id, name): &(String, String)| {
                    (Knob::Bar(id.clone()), name.clone(), format!("bar:{id}"), *id == c.top_bar)
                };
                out.push(Row::Gallery(self.bars.iter().map(picture).collect()));
                if there {
                    out.push(slider(Slide::BarScale, "Bar size", c.top_bar_scale));
                }
                let mut all = vec![press(Press::OpenBars, "Open bars folder")];
                if there {
                    all.insert(0, press(Press::ColorBar, "Customize colors"));
                }
                out.push(Row::Buttons(all));
                out.push(title("Space around windows"));
                out.push(slider(Slide::Gap, "Space around maximized windows", c.window_gap));
                out.push(note(
                    "The desktop background shows in this space. Full-screen games and videos still fill the screen.",
                ));
            }
            Page::Menu => {
                let place = |p, name: &str| (Knob::Place(p), name.to_string(), c.place == p);
                let all = vec![
                    place(Place::Corner, "Next to the Start button"),
                    place(Place::Center, "Center of the screen"),
                ];
                out.push(Row::Choice { text: "Position".into(), about: String::new(), all });
                out.push(slider(Slide::Scale, "Size", c.scale));
                out.push(Row::Buttons(vec![press(Press::ShowMenu, "Open Start menu")]));
                out.push(title("Keyboard shortcuts"));
                out.push(switch(Flag::WindowsKey, "Open with the Windows key", "", c.windows_key));
                out.push(self.field(
                    Field::Hotkey,
                    "Custom shortcut",
                    &keys_as_shown(&c.hotkey),
                    "Press a key combination",
                ));
                out.push(title("Search"));
                out.push(switch(
                    Flag::Pages,
                    "Include Windows settings",
                    "For example, \"wifi\" or \"dark mode\"",
                    c.pages,
                ));
                out.push(switch(Flag::Files, "Include files and folders", "Requires issai", c.files));
                out.push(switch(
                    Flag::Learn,
                    "Personalize results",
                    "Shows the apps and files you open most often first",
                    c.learn,
                ));
                out.push(Row::Buttons(vec![press(Press::Forget, "Clear search history")]));
            }
            Page::Widgets => {
                out.push(title("Clock"));
                let hours = [(None, "Skin default"), (Some(false), "24-hour"), (Some(true), "12-hour")];
                let all = hours.iter().map(|h| (Knob::Hours(h.0), h.1.to_string(), h.0 == c.twelve_hours)).collect();
                out.push(Row::Choice { text: "Time format".into(), about: String::new(), all });
                out.push(switch(Flag::Seconds, "Show seconds", "Uses slightly more power", c.seconds));
                out.push(title("Widgets"));
                out.push(note("Widgets appear on the taskbar, after the window buttons."));
                for (n, w) in c.widgets.iter().enumerate() {
                    out.extend(self.widget_rows(n, w));
                }
                if c.widgets.len() < MOST {
                    out.push(title("Add a widget"));
                    let mut all: Vec<_> = KINDS.iter().map(|k| press(Press::AddWidget(k.0), k.1)).collect();
                    all.push(press(Press::AddWidget("weather"), "Weather"));
                    all.push(press(Press::AddWidget(""), "Custom command"));
                    out.push(Row::Buttons(all));
                    out.push(note(
                        "Weather data comes from wttr.in, which can see your IP address. A custom command shows the \
                         first line of its output.",
                    ));
                }
            }
            Page::General => {
                out.push(switch(Flag::Autostart, "Start with Windows", "", self.now.autostart));
                out.push(switch(
                    Flag::Updates,
                    "Check for updates automatically",
                    "Once a day, on GitHub. You choose when to install them",
                    c.updates,
                ));
                out.push(Row::Buttons(vec![press(Press::CheckUpdates, "Check and install updates")]));
                out.push(title("Backup"));
                out.push(note("A backup has all your settings, pinned apps, skins and bars in one file."));
                out.push(Row::Buttons(vec![
                    press(Press::BackUp, "Back up settings"),
                    press(Press::Restore, "Restore settings"),
                ]));
                out.push(title("About"));
                out.push(note(&format!("Turbo Walnut version {}", update::CURRENT)));
                out.push(Row::Buttons(vec![
                    press(Press::Website, "GitHub page"),
                    press(Press::OpenConfig, "Open the settings file"),
                    press(Press::Quit, "Quit Turbo Walnut"),
                ]));
            }
        }
        out
    }

    fn field(&self, field: Field, text: &str, value: &str, hint: &str) -> Row<Knob> {
        let knob = Knob::Field(field);
        let typed = self.typing.as_ref().filter(|t| t.0 == knob);
        let value = if field == Field::Hotkey && typed.is_some() { "" } else { value };
        let value = typed.map_or_else(|| value.to_string(), |t| t.1.text());
        Row::Field { knob, text: text.into(), value, hint: hint.into() }
    }

    fn widget_rows(&self, n: usize, w: &Widget) -> Vec<Row<Knob>> {
        let known = KINDS.iter().find(|k| k.0 == w.show);
        let mut out = vec![Row::Title(match known {
            Some(k) => k.1.to_string(),
            None if w.run == WEATHER => "Weather".into(),
            None => "Custom command".into(),
        })];
        if known.is_none() {
            out.push(self.field(Field::Run(n), "Command", &w.run, "echo hello"));
            out.push(self.field(Field::Link(n), "Open on click", &w.open, "Website, file or program"));
        }
        let time = |(s, name): &(u64, &str)| (Knob::Every(n, *s), name.to_string(), w.every == *s);
        let all = TIMES.iter().map(time).collect();
        out.push(Row::Choice { text: "Update every".into(), about: String::new(), all });
        let wide = Slide::Wide(n);
        out.push(Row::Slider {
            knob: Knob::Slide(wide),
            text: "Width".into(),
            at: wide.at(w.wide),
            says: wide.says(w.wide),
            track: vec![],
        });
        out.push(Row::Buttons(vec![(Knob::Press(Press::RemoveWidget(n)), "Remove widget".into())]));
        out
    }

    /// What each color is now, by what it is known by.
    fn colors(&self) -> Vec<(String, [u8; 4])> {
        let text = self.text();
        let now = |(key, color): (String, [u8; 4])| {
            let own = self.now.tweak.colors.get(&key).and_then(|c| rgba(c));
            (key, own.unwrap_or_else(|| self.now.tweak.tint(color)))
        };
        colors_of(&text).into_iter().map(now).collect()
    }

    /// One that stands for the skin, as strong as any.
    fn key_color(&self) -> [u8; 4] {
        let text = self.text();
        let strong = |c: &[u8; 4]| {
            let [_, s, v] = hsv(*c);
            (s * v * 1000.0) as i32
        };
        colors_of(&text).into_iter().take(24).map(|c| c.1).max_by_key(strong).unwrap_or([200, 60, 60, 255])
    }

    fn color_rows(&self) -> Vec<Row<Knob>> {
        /// More than that nobody goes through.
        const MOST: usize = 60;
        let open = self.color.as_ref().map(|c| &c.0);
        let names = uses(&self.skin_as_it_was());
        let shown = |(key, color): (String, [u8; 4])| {
            let name = match key.strip_prefix('$') {
                Some(own) => titled(&own.replace(['-', '_'], " ")),
                None => names.iter().find(|n| n.0 == key).map_or_else(|| key.clone(), |n| n.1.clone()),
            };
            let changed = if self.now.tweak.colors.contains_key(&key) { " \u{2022}" } else { "" };
            let on = open == Some(&key);
            (Knob::Color(key), format!("{name}{changed}"), hex(color), on)
        };
        let all: Vec<_> = self.colors().into_iter().take(MOST).map(shown).collect();
        let mut out = vec![Row::Colors(all)];
        let Some((key, [h, s, v], solid)) = &self.color else { return out };
        let track = |of: &dyn Fn(f32) -> [u8; 4], steps: usize| {
            (0..=steps).map(|i| hex(of(i as f32 / steps as f32))).collect::<Vec<_>>()
        };
        let slider = |slide: Slide, text: &str, value: f32, track| Row::Slider {
            knob: Knob::Slide(slide),
            text: text.into(),
            at: slide.at(value),
            says: slide.says(value),
            track,
        };
        out.push(slider(Slide::ColorHue, "Hue", *h, track(&|i| of_hsv([i * 360.0, 1.0, 1.0], 255), 12)));
        out.push(slider(Slide::ColorStrength, "Saturation", *s, track(&|i| of_hsv([*h, i, v.max(0.3)], 255), 4)));
        out.push(slider(Slide::ColorLight, "Brightness", *v, track(&|i| of_hsv([*h, *s, i], 255), 4)));
        out.push(slider(Slide::ColorSolid, "Opacity", *solid as f32 / 255.0, vec![]));
        out.push(self.field(Field::Color, "Hex code", &hex(of_hsv([*h, *s, *v], *solid)), "#rrggbb"));
        let mut all = vec![(Knob::Press(Press::CloseColor), "Done".to_string())];
        if self.now.tweak.colors.contains_key(key) {
            all.insert(0, (Knob::Press(Press::ResetColor), "Reset color".into()));
        }
        out.push(Row::Buttons(all));
        out
    }

    /// Whether window buttons have names, and share one with what is pinned.
    fn buttons(&self) -> (bool, bool) {
        let c = &self.now.config;
        let all = self.skin.panel.as_ref().map_or(&[][..], |p| &p.elements);
        let titled = || all.iter().any(|e| e.kind == Kind::Windows && e.align != Align::Center);
        (c.titles.unwrap_or_else(titled), c.joined.unwrap_or_else(|| joined(all)))
    }

    fn skin_as_it_was(&self) -> Skin {
        skin::load(&self.now.config.skin).unwrap_or_else(|_| self.skin.clone())
    }

    /// In the folder of the user, not one that comes with Turbo Walnut.
    /// Of the file that is customized.
    fn text(&self) -> String {
        let c = &self.now.config;
        if self.now.of_bar { skin::bar_text(&c.top_bar) } else { skin::text_of(&c.skin) }.unwrap_or_default()
    }

    fn is_own(&self) -> bool {
        home().join("skins").join(&self.now.config.skin).join("skin.toml").is_file()
    }

    fn size(&self) -> [f32; 2] {
        if let Some(size) = self.drawn {
            return size;
        }
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(self.hwnd, &mut r) };
        [(r.right - r.left) as f32 / self.scale, (r.bottom - r.top) as f32 / self.scale]
    }

    fn is_narrow(&self) -> bool {
        self.size()[0] < NARROW
    }

    /// Where the rows are.
    fn content(&self) -> [f32; 4] {
        let [w, h] = self.size();
        let (left, top) = if self.is_narrow() { (0.0, TOP + 42.0) } else { (SIDE, TOP) };
        [left, top, w - left, h - top - 4.0]
    }

    fn arrange(&mut self) {
        let [w, h] = self.size();
        let look = &self.look;
        let frame = Element { rect: [0.0, 0.0, w, h], ..look.frame.clone() };
        let mut all = vec![frame];
        let mut spots = Vec::new();
        let spot = |knob, rect| Spot { knob, rect, track: None, field: false };
        all.push(look.symbol([12.0, 6.0, 28.0, 30.0], "\u{E713}", 14.0));
        all.push(look.label([44.0, 6.0, w - 130.0, 30.0], "Turbo Walnut settings", 13.0, 700, &look.text));
        for (i, (knob, symbol)) in [(Knob::Close, "\u{E8BB}"), (Knob::Minimize, "\u{E921}")].into_iter().enumerate() {
            let rect = [w - 42.0 * (i + 1) as f32, 5.0, 36.0, 28.0];
            let button = look.button(rect, symbol, false);
            all.push(Element {
                size: 10.0,
                font: look.symbol(rect, "", 1.0).font,
                fill: None,
                bevel: None,
                inner_bevel: None,
                ..button
            });
            spots.push(spot(knob, rect));
        }
        let narrow = self.is_narrow();
        for (i, (page, symbol, name)) in PAGES.into_iter().enumerate() {
            let on = page == self.page;
            let rect = if narrow {
                let wide = (w - PAD) / PAGES.len() as f32;
                [PAD / 2.0 + i as f32 * wide, TOP, wide - 4.0, 34.0]
            } else {
                [10.0, TOP + 8.0 + i as f32 * 38.0, SIDE - 24.0, 34.0]
            };
            let plate = look.button(rect, "", on);
            all.push(if on { plate } else { Element { fill: None, bevel: None, inner_bevel: None, ..plate } });
            let color = if on { &look.on_accent } else { &look.text };
            let mut sign = look.symbol([rect[0] + 4.0, rect[1], 30.0, 34.0], symbol, 14.0);
            if narrow {
                sign.rect = rect;
            } else {
                let label = [rect[0] + 40.0, rect[1], rect[2] - 44.0, 34.0];
                all.push(look.label(label, name, 12.5, 400, color));
            }
            sign.color = Some(color.clone());
            all.push(sign);
            spots.push(spot(Knob::Page(page), rect));
        }
        let content = self.content();
        let room = [content[0] + PAD, content[1], content[2] - PAD * 2.0, content[3]];
        let focus = self.typing.as_ref().map(|t| &t.0);
        let painter = &self.painter;
        let mut rows = self.rows();
        if !self.note.is_empty() {
            rows.insert(0, Row::Note(self.note.clone()));
        }
        let laid = form::lay_out(&rows, look, room[2], |e| painter.measure(&self.skin, e, &e.text), focus);
        self.long = laid.high + 24.0;
        self.scroll = self.scroll.clamp(0.0, (self.long - content[3]).max(0.0));
        let by = [room[0], room[1] + 10.0 - self.scroll];
        let shown = |r: [f32; 4]| r[1] + r[3] > content[1] && r[1] < content[1] + content[3];
        for mut e in laid.elements {
            (e.rect[0], e.rect[1], e.clip) = (e.rect[0] + by[0], e.rect[1] + by[1], Some(content));
            if shown(e.rect) {
                all.push(e);
            }
        }
        for mut s in laid.spots {
            for r in [Some(&mut s.rect), s.track.as_mut()].into_iter().flatten() {
                (r[0], r[1]) = (r[0] + by[0], r[1] + by[1]);
            }
            spots.push(s);
        }
        if self.long > content[3] {
            let high = (content[3] * content[3] / self.long).max(24.0);
            let top = content[1] + (content[3] - high) * self.scroll / (self.long - content[3]);
            let bar =
                look.shape([w - 9.0, top, 4.0, high], &look.faint, if look.frame.radius > 0.0 { 2.0 } else { 0.0 });
            all.push(Element { opacity: 0.6, ..bar });
        }
        if let Some(s) = self.focus.as_ref().and_then(|f| spots.iter().find(|s| s.knob == *f)) {
            let [x, y, w, h] = s.rect;
            let ring = look.shape([x - 2.0, y - 2.0, w + 4.0, h + 4.0], "#00000000", look.frame.radius.min(6.0));
            let clip = matches!(s.knob, Knob::Page(_) | Knob::Close | Knob::Minimize);
            all.push(Element {
                stroke: Some(look.text.clone()),
                stroke_width: 2.0,
                clip: (!clip).then_some(content),
                ..ring
            });
        }
        (self.elements, self.spots) = (all, spots);
        self.ask_for_pictures();
    }

    /// What is not there yet, or has another look by now.
    fn ask_for_pictures(&mut self) {
        let wanted: Vec<(String, String, Tweak, f32)> = match self.page {
            Page::Skins => {
                let one = |(id, _): &(String, String)| {
                    let tweak = window::with(|w| w.menu.tweak_of(id)).unwrap_or_default();
                    (format!("skin:{id}"), id.clone(), tweak, 230.0)
                };
                self.skins.iter().map(one).collect()
            }
            Page::Colors => {
                let w = (self.content()[2] - PAD * 2.0).min(560.0);
                let c = &self.now.config;
                let id = if self.now.of_bar { window::bar_key(&c.top_bar) } else { c.skin.clone() };
                vec![("now:skin".into(), id, self.now.tweak.clone(), w)]
            }
            Page::Bar => {
                let one = |(id, _): &(String, String)| {
                    let key = window::bar_key(id);
                    let tweak = window::with(|w| w.menu.tweak_of(&key)).unwrap_or_default();
                    (key.clone(), key, tweak, 230.0)
                };
                self.bars.iter().map(one).collect()
            }
            _ => return,
        };
        for (name, id, tweak, wide) in wanted {
            let wide = (wide * self.scale) as u32;
            // For another skin, the large one has another picture too.
            let key = format!("{name}={id}");
            if self.asked.iter().any(|a| a.0 == key && a.1 == tweak && a.2 == wide) {
                continue;
            }
            self.asked.retain(|a| !a.0.starts_with(&format!("{name}=")));
            self.asked.push((key, tweak.clone(), wide));
            let shape = self.now.config.shape();
            let _ = self.wanted.send(Wanted { name, id, tweak, shape, wide });
        }
    }

    fn paint(&mut self) {
        self.arrange();
        let [w, h] = self.size().map(|v| (v * self.scale).round() as i32);
        if w <= 0 || h <= 0 || self.painter.resize(w, h).is_err() {
            return;
        }
        let line = self.typing.as_ref().map(|t| t.1.clone()).unwrap_or_default();
        let (text, (from, to)) = (line.text(), line.marked());
        let view = View {
            text: &text,
            caret: line.units(line.caret),
            marked: (line.units(from), line.units(to)),
            mouse: self.mouse.filter(|_| !self.selecting && self.held.as_ref().is_none_or(|h| h.track.is_none())),
            pressed: self.held.is_some(),
            ..Default::default()
        };
        if self.painter.paint(&self.skin, &self.elements, &view, self.scale).is_ok() {
            let all = RECT { left: 0, top: 0, right: w, bottom: h };
            window::transfer(self.hwnd, &self.painter, all, None);
        }
    }

    /// Takes over what was changed, here or elsewhere.
    fn follow(&mut self, now: Now, skin: Skin) {
        if self.now.config.skin != now.config.skin {
            self.color = None;
            self.name = format!("My {}", skin.name);
        }
        self.now = now;
        self.look = Look::of(&skin);
        self.skin = skin;
        self.painter.skin_changed();
        self.paint();
    }

    fn spot_at(&self, (x, y): (f32, f32)) -> Option<&Spot<Knob>> {
        let [cx, cy, cw, ch] = self.content();
        let inside = |[l, t, w, h]: [f32; 4]| x >= l && y >= t && x < l + w && y < t + h;
        self.spots.iter().find(|s| {
            let fixed = matches!(s.knob, Knob::Page(_) | Knob::Close | Knob::Minimize);
            inside(s.rect) && (fixed || inside([cx, cy, cw, ch]))
        })
    }

    /// Where in the text of a field the mouse is.
    fn letter_at(&self, x: f32) -> Option<usize> {
        let (_, line) = self.typing.as_ref()?;
        let e = self.elements.iter().find(|e| e.kind == Kind::Search)?;
        let at = self.painter.text_at(&self.skin, e, &line.text(), line.units(line.caret), x).ok()?;
        Some(line.letter(at))
    }

    /// The value of a slider now.
    fn value_of(&self, slide: Slide) -> f32 {
        let (c, t) = (&self.now.config, &self.now.tweak);
        let color = self.color.as_ref().map_or(([0.0; 3], 255), |c| (c.1, c.2));
        match slide {
            Slide::Scale => c.scale,
            Slide::TaskbarScale => c.taskbar_scale,
            Slide::BarScale => c.top_bar_scale,
            Slide::Gap => c.window_gap,
            Slide::Icons => c.icons,
            Slide::Buttons => c.buttons,
            Slide::Hue => t.hue,
            Slide::Strength => t.strength,
            Slide::Light => t.light,
            Slide::Round => t.round,
            Slide::Text => t.text,
            Slide::ColorHue => color.0[0],
            Slide::ColorStrength => color.0[1],
            Slide::ColorLight => color.0[2],
            Slide::ColorSolid => color.1 as f32 / 255.0,
            Slide::Wide(n) => c.widgets.get(n).map_or(110.0, |w| w.wide),
        }
    }

    /// Scrolls until it is in view.
    fn reveal(&mut self, what: &Knob) {
        let [_, top, _, high] = self.content();
        if matches!(what, Knob::Page(_) | Knob::Close | Knob::Minimize) {
            return;
        }
        let Some(s) = self.spots.iter().find(|s| s.knob == *what) else { return };
        let (from, to) = (s.rect[1] - 12.0, s.rect[1] + s.rect[3] + 12.0);
        if from < top {
            self.scroll -= top - from;
        } else if to > top + high {
            self.scroll += to - top - high;
        }
    }
}

/// With a capital at the start.
fn titled(text: &str) -> String {
    let mut all = text.chars();
    all.next().map_or(String::new(), |first| first.to_uppercase().chain(all).collect())
}

/// "ctrl+alt+space" as it is on keyboards.
fn keys_as_shown(keys: &str) -> String {
    keys.split('+').map(|k| titled(k.trim())).collect::<Vec<_>>().join("+")
}

/// What literal colors are used for, by the first place where each is.
fn uses(skin: &Skin) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut add = |color: Option<&String>, what: String| {
        if let Some(c) = color.filter(|c| c.starts_with('#')).and_then(|c| rgba(c)) {
            let key = hex(c);
            if !out.iter().any(|o| o.0 == key) {
                // Different ones are told apart.
                let count = out.iter().filter(|o| o.1 == what || o.1.starts_with(&format!("{what} "))).count();
                out.push((key, if count > 0 { format!("{what} {}", count + 1) } else { what }));
            }
        }
    };
    let parts = [("Menu", &skin.elements[..]), ("Taskbar", skin.panel.as_ref().map_or(&[], |p| &p.elements[..]))];
    let popup = skin.panel.iter().flat_map(|p| {
        let side = p.side.as_ref().map_or(&[][..], |s| &s.elements[..]);
        [("Pop-up", std::slice::from_ref(&p.popup)), ("Tooltip", p.tip.as_slice()), ("Vertical taskbar", side)]
    });
    for (place, elements) in parts.into_iter().chain(popup) {
        for e in elements {
            let of = match (e.kind, &*e.action) {
                (Kind::List, _) => "list",
                (Kind::Search, _) => "search",
                (Kind::Clock, _) => "clock",
                (Kind::Windows, _) => "windows",
                (Kind::Pinned, _) => "pinned",
                (Kind::Tray, _) => "tray",
                (Kind::Meter, _) => "meter",
                (Kind::Visualizer, _) => "music",
                (Kind::Text, _) => "text",
                (_, "") => "",
                _ => "button",
            };
            let name =
                |part: &str| [place, of, part].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
            for (fill, part) in [(&e.fill, ""), (&e.selected, "selected"), (&e.hover, "hover")] {
                match fill {
                    Some(skin::Fill::One(c)) => add(Some(c), name(part)),
                    Some(skin::Fill::Many(all)) => all.iter().for_each(|c| add(Some(c), name(part))),
                    None => {}
                }
            }
            add(e.color.as_ref(), name(if e.kind == Kind::Text { "" } else { "text" }));
            add(e.selected_color.as_ref(), name("selected text"));
            add(e.hover_color.as_ref(), name("hover text"));
            add(e.mark_color.as_ref(), name("highlighted text"));
            add(e.dim.as_ref(), name("dim text"));
            add(e.mark.as_ref(), name("highlight"));
            add(e.peak.as_ref(), name("peak"));
            add(e.stroke.as_ref(), name("outline"));
            for c in e.bevel.iter().chain(&e.inner_bevel).flatten() {
                add(Some(c), name("border"));
            }
        }
    }
    out
}

/// Whatever was changed is shown, and written down unless more of it is to come.
fn change(keep: bool, f: impl FnOnce(&mut Config, &mut Tweak)) {
    window::change(keep, f);
    follow();
}

fn follow() {
    if let Some((now, skin)) = read_now() {
        with(|s| s.follow(now, skin));
    }
}

fn say(text: impl Into<String>) {
    with(|s| {
        s.note = text.into();
        s.scroll = 0.0;
        s.paint();
    });
}

fn flip(flag: Flag) {
    let Some((now, (titles, joined))) = with(|s| (s.now.clone(), s.buttons())) else { return };
    match flag {
        Flag::Autostart => {
            let program = std::env::current_exe().ok().filter(|_| !now.autostart);
            if let Err(e) = apps::start_with_windows(program.as_deref()) {
                return say(e.to_string());
            }
            follow();
        }
        _ => change(true, |c, _| {
            let on = match flag {
                Flag::Panel => &mut c.panel,
                Flag::Locked => &mut c.locked,
                Flag::Titles => {
                    c.titles = Some(!titles);
                    return;
                }
                Flag::Joined => {
                    c.joined = Some(!joined);
                    return;
                }
                Flag::WindowsKey => &mut c.windows_key,
                Flag::Files => &mut c.files,
                Flag::Pages => &mut c.pages,
                Flag::Learn => &mut c.learn,
                Flag::Seconds => &mut c.seconds,
                Flag::Updates => &mut c.updates,
                Flag::WheelVolume => &mut c.wheel_volume,
                Flag::MiddleCloses => &mut c.middle_click_closes,
                Flag::Part(part) => {
                    let before = c.hide.len();
                    c.hide.retain(|h| h != part);
                    if c.hide.len() == before {
                        c.hide.push(part.into());
                    }
                    return;
                }
                Flag::TopBar => {
                    c.top_bar = if c.top_bar.is_empty() { FIRST_BAR.into() } else { String::new() };
                    return;
                }
                Flag::Autostart => return,
            };
            *on = !*on;
        }),
    }
}

fn slide(slide: Slide, value: f32, keep: bool) {
    if matches!(slide, Slide::ColorHue | Slide::ColorStrength | Slide::ColorLight | Slide::ColorSolid) {
        let set = with(|s| {
            let (key, [h, st, v], solid) = s.color.as_mut()?;
            match slide {
                Slide::ColorHue => *h = value,
                Slide::ColorStrength => *st = value,
                Slide::ColorLight => *v = value,
                _ => *solid = (value * 255.0).round() as u8,
            }
            Some((key.clone(), hex(of_hsv([*h, *st, *v], *solid))))
        });
        if let Some(Some((key, color))) = set {
            change(keep, |_, t| {
                t.colors.insert(key, color);
            });
        }
        return;
    }
    change(keep, |c, t| {
        let to = match slide {
            Slide::Scale => &mut c.scale,
            Slide::TaskbarScale => &mut c.taskbar_scale,
            Slide::BarScale => &mut c.top_bar_scale,
            Slide::Gap => &mut c.window_gap,
            Slide::Icons => &mut c.icons,
            Slide::Buttons => &mut c.buttons,
            Slide::Hue => &mut t.hue,
            Slide::Strength => &mut t.strength,
            Slide::Light => &mut t.light,
            Slide::Round => &mut t.round,
            Slide::Text => &mut t.text,
            Slide::Wide(n) => match c.widgets.get_mut(n) {
                Some(w) => &mut w.wide,
                None => return,
            },
            _ => return,
        };
        *to = value;
    });
}

/// What was typed into a field, once somebody is done with it.
fn typed(field: Field, text: String) {
    let text = text.trim().to_string();
    match field {
        Field::Hotkey => {}
        Field::Name => {
            with(|s| s.name = text);
        }
        Field::Font => {
            if !text.is_empty() && with(|s| s.painter.has_font(&text)) == Some(false) {
                return say(format!("The font \"{text}\" is not installed."));
            }
            change(true, |_, t| t.font = text);
        }
        Field::Color => {
            let Some(color) = rgba(&if text.starts_with('#') { text.clone() } else { format!("#{text}") }) else {
                return say(format!("\"{text}\" is not a valid color. Use a hex code such as #ff8800."));
            };
            let key = with(|s| {
                let (key, now, solid) = s.color.as_mut()?;
                (*now, *solid) = (hsv(color), color[3]);
                Some(key.clone())
            });
            if let Some(Some(key)) = key {
                change(true, |_, t| {
                    t.colors.insert(key, hex(color));
                });
            }
        }
        Field::Run(n) | Field::Link(n) => change(true, |c, _| {
            if let Some(w) = c.widgets.get_mut(n) {
                *if matches!(field, Field::Run(_)) { &mut w.run } else { &mut w.open } = text;
            }
        }),
    }
}

/// Ends typing. What was typed counts, unless it is given up.
fn done_typing(counts: bool) {
    let Some(Some((knob, line))) = with(|s| s.typing.take()) else { return };
    if let (Knob::Field(field), true) = (knob, counts) {
        typed(field, line.text());
    }
    with(Settings::paint);
}

fn press(press: Press) {
    // Those that cannot be undone are asked about.
    if matches!(press, Press::DeleteSkin | Press::Reset | Press::Forget)
        && with(|s| {
            let first = s.sure != Some(press);
            s.sure = first.then_some(press);
            s.paint();
            first
        }) != Some(false)
    {
        return;
    }
    let Some((id, tweak, name)) = with(|s| (s.now.config.skin.clone(), s.now.tweak.clone(), s.name.clone())) else {
        return;
    };
    match press {
        Press::Reset => {
            with(|s| s.color = None);
            change(true, |_, t| *t = Tweak::default());
        }
        Press::ResetColor => {
            let key = with(|s| s.color.as_ref().map(|c| c.0.clone())).flatten().unwrap_or_default();
            change(true, |_, t| {
                t.colors.remove(&key);
            });
            open_color(key);
        }
        Press::CloseColor => {
            with(|s| {
                s.color = None;
                s.paint();
            });
        }
        Press::MakeOwn => match crate::share::copy_as(&id, &tweak, &name, &home().join("skins")) {
            Ok(new) => {
                with(|s| s.skins = skin::named());
                // The changes are in the new one, so the old one is as it was.
                change(true, |_, t| *t = Tweak::default());
                change(true, |c, _| c.skin = new.clone());
                say(format!("Saved as \"{}\". The skin file is in the skins folder, under {new}.", name.trim()));
            }
            Err(e) => say(e),
        },
        Press::Share => window::share_skin(),
        Press::ColorBar => {
            customize_bar(true);
            with(|s| s.turn_to(Page::Colors));
        }
        Press::OpenBars => {
            let folder = home().join("bars");
            let _ = std::fs::create_dir_all(&folder);
            window::open(&folder.to_string_lossy());
        }
        Press::OpenFolder => window::open(&home().join("skins").to_string_lossy()),
        Press::EditText => {
            let file = home().join("skins").join(&id).join("skin.toml");
            let _ = std::process::Command::new("notepad.exe").arg(file).spawn();
            say("Changes are applied each time you save the file.");
        }
        Press::DeleteSkin => {
            let next = with(|s| s.skins.iter().map(|k| k.0.clone()).find(|k| *k != id)).flatten();
            if let Err(e) = window::into_the_bin(&home().join("skins").join(&id)) {
                return say(e.to_string());
            }
            with(|s| s.skins = skin::named());
            // One of its name may come with Turbo Walnut.
            let there = with(|s| s.skins.iter().any(|k| k.0 == id)) == Some(true);
            change(true, |c, t| {
                *t = Tweak::default();
                c.skin = if there { id } else { next.unwrap_or_else(|| skin::DEFAULT.into()) };
            });
            say("The skin was moved to the Recycle Bin.");
        }
        Press::AddWidget(kind) => {
            let new = match (kind, KINDS.iter().find(|k| k.0 == kind)) {
                (_, Some((show, _, every))) => {
                    let wide = if *show == "network" { 170.0 } else { 110.0 };
                    Widget { show: show.to_string(), every: *every, wide, ..Default::default() }
                }
                ("weather", _) => Widget {
                    run: WEATHER.into(),
                    every: 1800,
                    wide: 170.0,
                    open: "https://wttr.in".into(),
                    ..Default::default()
                },
                _ => Widget::default(),
            };
            change(true, |c, _| c.widgets.push(new));
        }
        Press::RemoveWidget(n) => change(true, |c, _| {
            if n < c.widgets.len() {
                c.widgets.remove(n);
            }
        }),
        Press::ShowMenu => window::show_menu(),
        Press::Forget => {
            window::forget_all();
            say("Search history cleared.");
        }
        Press::CheckUpdates => {
            say("Checking for updates\u{2026}");
            window::update_now_or_look();
        }
        Press::BackUp => match window::back_up() {
            Ok(file) => say(format!("Settings saved to {}.", file.display())),
            Err(e) => say(e.to_string()),
        },
        Press::Restore => {
            let Some(hwnd) = with(|s| s.hwnd) else { return };
            if let Err(e) = window::restore(hwnd) {
                say(e.to_string());
            }
        }
        Press::OpenConfig => window::open(&home().join("config.toml").to_string_lossy()),
        Press::Website => window::open("https://github.com/ouwou/turbo-walnut"),
        Press::Quit => unsafe { PostQuitMessage(0) },
    }
}

/// Whether the page about colors is about the bar.
fn customize_bar(on: bool) {
    with(|s| s.color = None);
    window::with(|w| w.menu.of_bar = on && !w.menu.config.top_bar.is_empty());
    follow();
}

fn open_color(key: String) {
    with(|s| {
        let color = s.colors().into_iter().find(|c| c.0 == key).map(|c| c.1);
        s.color = color.map(|c| (key, hsv(c), c[3]));
        s.arrange();
        // Its sliders are below all colors.
        s.reveal(&Knob::Press(Press::CloseColor));
        s.paint();
    });
}

/// What a click or the Enter key does.
fn act(knob: Knob) {
    if !matches!(knob, Knob::Press(_)) {
        with(|s| s.sure = None);
    }
    match knob {
        Knob::Close => {
            if let Some(hwnd) = with(|s| s.hwnd) {
                let _ = unsafe { DestroyWindow(hwnd) };
            }
        }
        Knob::Minimize => {
            if let Some(hwnd) = with(|s| s.hwnd) {
                let _ = unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
            }
        }
        Knob::Page(page) => {
            with(|s| s.turn_to(page));
        }
        Knob::Flag(flag) => flip(flag),
        Knob::Slide(_) => {}
        Knob::Field(field) => {
            with(|s| {
                let value = match field {
                    Field::Hotkey => String::new(),
                    Field::Font => s.now.tweak.font.clone(),
                    Field::Color => s.color.as_ref().map(|c| hex(of_hsv(c.1, c.2))).unwrap_or_default(),
                    Field::Name => s.name.clone(),
                    Field::Run(n) => s.now.config.widgets.get(n).map(|w| w.run.clone()).unwrap_or_default(),
                    Field::Link(n) => s.now.config.widgets.get(n).map(|w| w.open.clone()).unwrap_or_default(),
                };
                s.typing = Some((Knob::Field(field), Line::of(&value)));
                s.paint();
            });
        }
        Knob::Press(p) => press(p),
        Knob::Edge(edge) => change(true, |c, _| c.edge = edge),
        Knob::Bar(id) => change(true, |c, _| c.top_bar = id),
        Knob::OfBar(on) => customize_bar(on),
        Knob::Hides(hides) => change(true, |c, _| c.autohide = Some(hides)),
        Knob::Place(place) => change(true, |c, _| c.place = place),
        Knob::Hours(hours) => change(true, |c, _| c.twelve_hours = hours),
        Knob::Font(font) => change(true, |_, t| t.font = font.into()),
        Knob::Skin(id) => {
            with(|s| s.note.clear());
            change(true, |c, _| c.skin = id);
        }
        Knob::Color(key) => {
            let open = with(|s| s.color.as_ref().is_some_and(|c| c.0 == key));
            if open == Some(true) { press(Press::CloseColor) } else { open_color(key) }
        }
        Knob::Every(n, every) => change(true, |c, _| {
            if let Some(w) = c.widgets.get_mut(n) {
                w.every = every;
            }
        }),
    }
}

/// The keys somebody holds down, if they can be a hotkey.
fn hotkey_of(key: VIRTUAL_KEY) -> Option<String> {
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    let name = match key {
        VK_SPACE => "space".to_string(),
        VK_OEM_3 => "`".into(),
        VIRTUAL_KEY(k @ (0x30..=0x39 | 0x41..=0x5A)) => (k as u8 as char).to_ascii_lowercase().to_string(),
        VIRTUAL_KEY(k) if (VK_F1.0..=VK_F24.0).contains(&k) => format!("f{}", k - VK_F1.0 + 1),
        _ => return None,
    };
    let held = [(VK_CONTROL, "ctrl"), (VK_MENU, "alt"), (VK_SHIFT, "shift"), (VK_LWIN, "win"), (VK_RWIN, "win")];
    let mut all: Vec<&str> = held.iter().filter(|h| down(h.0)).map(|h| h.1).collect();
    all.dedup();
    // With shift alone it would be a letter.
    all.iter().any(|k| *k != "shift").then(|| format!("{}+{name}", all.join("+")))
}

fn key(key: VIRTUAL_KEY) -> bool {
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    let (ctrl, shift) = (down(VK_CONTROL) && !down(VK_MENU), down(VK_SHIFT));
    let typing = with(|s| s.typing.as_ref().map(|t| t.0.clone())).flatten();
    if typing == Some(Knob::Field(Field::Hotkey)) {
        if key == VK_ESCAPE {
            done_typing(false);
        } else if let Some(keys) = hotkey_of(key) {
            with(|s| s.typing = None);
            match window::set_hotkey(&keys) {
                Ok(()) => follow(),
                Err(e) => say(e),
            }
        }
        return true;
    }
    if typing.is_some() {
        match key {
            VK_RETURN => done_typing(true),
            VK_ESCAPE => done_typing(false),
            VK_TAB => {
                done_typing(true);
                with(|s| {
                    s.focus = typing;
                    s.step(shift);
                });
            }
            VK_C | VK_X if ctrl => {
                let marked = with(|s| {
                    let line = &mut s.typing.as_mut()?.1;
                    let text = line.marked_text();
                    if key == VK_X && !text.is_empty() {
                        let (from, to) = line.marked();
                        line.erase(from, to);
                    }
                    s.paint();
                    Some(text)
                });
                if let Some(Some(text)) = marked.filter(|m| m.as_ref().is_some_and(|t| !t.is_empty())) {
                    let _ = window::copy(&text);
                }
            }
            VK_V if ctrl => {
                if let Some(text) = window::pasted() {
                    put(&text);
                }
            }
            _ => {
                with(|s| {
                    if s.typing.as_mut().is_some_and(|t| t.1.key(key, ctrl, shift) != Did::Nothing) {
                        s.paint();
                    }
                });
            }
        }
        return true;
    }
    let focus = with(|s| s.focus.clone()).flatten();
    match key {
        VK_ESCAPE => act(Knob::Close),
        VK_TAB if ctrl => {
            with(|s| {
                let at = PAGES.iter().position(|p| p.0 == s.page).unwrap_or(0);
                let next = if shift { at + PAGES.len() - 1 } else { at + 1 };
                s.turn_to(PAGES[next % PAGES.len()].0);
            });
        }
        VK_TAB => {
            with(|s| s.step(shift));
        }
        VK_RETURN | VK_SPACE => {
            if let Some(knob) = focus {
                act(knob);
            }
        }
        VK_LEFT | VK_RIGHT => {
            if let Some(Knob::Slide(of)) = focus {
                let now = with(|s| s.value_of(of)).unwrap_or_default();
                let by = of.range().2 * if key == VK_LEFT { -1.0 } else { 1.0 };
                slide(of, of.value(of.at(now + by)), false);
                with(|s| s.unsaved = Some(Instant::now()));
            }
        }
        VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END => {
            with(|s| {
                let page = s.content()[3] - 40.0;
                s.scroll += match key {
                    VK_UP => -40.0,
                    VK_DOWN => 40.0,
                    VK_PRIOR => -page,
                    VK_NEXT => page,
                    VK_HOME => -s.long,
                    _ => s.long,
                };
                s.paint();
            });
        }
        _ => return false,
    }
    true
}

fn put(text: &str) {
    with(|s| {
        if let Some((_, line)) = &mut s.typing {
            line.put(text, MOST_LETTERS);
            s.paint();
        }
    });
}

impl Settings {
    /// To the next thing that can be set, or the one before.
    fn step(&mut self, back: bool) {
        let count = self.spots.len();
        let at = self.focus.as_ref().and_then(|f| self.spots.iter().position(|s| s.knob == *f));
        let next = match at {
            Some(at) if back => (at + count - 1) % count,
            Some(at) => (at + 1) % count,
            // What the page begins with.
            None => (2 + PAGES.len()).min(count - 1),
        };
        let next = self.spots[next].knob.clone();
        self.reveal(&next);
        self.focus = Some(next);
        self.paint();
    }

    fn zone(&self, x: f32, y: f32) -> u32 {
        let [w, h] = self.size();
        let (left, right, top, bottom) = (x < EDGE, x >= w - EDGE, y < EDGE, y >= h - EDGE);
        match (left, right, top, bottom) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, ..) => HTLEFT,
            (_, true, ..) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            // Where nothing is, it can be moved by.
            _ if self.spot_at((x, y)).is_none() && (y < TOP || !self.is_narrow() && x < SIDE) => HTCAPTION,
            _ => HTCLIENT,
        }
    }
}

fn drag_slider(spot: &Spot<Knob>, x: f32, keep: bool) {
    if let (Knob::Slide(of), Some([left, _, wide, _])) = (&spot.knob, spot.track) {
        let value = of.value((x - left) / wide.max(1.0));
        if keep || with(|s| s.value_of(*of)) != Some(value) {
            slide(*of, value, keep);
        }
    }
}

extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let point = || {
        let (x, y) = (lparam.0 as i16 as f32, (lparam.0 >> 16) as i16 as f32);
        with(|s| (x / s.scale, y / s.scale))
    };
    match msg {
        // All of it is painted here.
        WM_NCCALCSIZE if wparam.0 != 0 => return LRESULT(0),
        WM_NCPAINT | WM_ERASEBKGND => return LRESULT(1),
        WM_NCACTIVATE => return LRESULT(1),
        WM_NCHITTEST => {
            let (x, y) = (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32);
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(hwnd, &mut r) };
            let zone = with(|s| s.zone((x - r.left) as f32 / s.scale, (y - r.top) as f32 / s.scale));
            return LRESULT(zone.unwrap_or(HTCLIENT) as isize);
        }
        WM_GETMINMAXINFO => {
            if let Some(scale) = with(|s| s.scale) {
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                let [w, h] = LEAST.map(|v| (v * scale) as i32);
                info.ptMinTrackSize = POINT { x: w, y: h };
            }
            return LRESULT(0);
        }
        WM_SIZE if wparam.0 as u32 != SIZE_MINIMIZED => {
            with(Settings::paint);
        }
        WM_DPICHANGED => {
            let r = unsafe { *(lparam.0 as *const RECT) };
            with(|s| s.scale = (wparam.0 & 0xffff) as f32 / 96.0);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let _ = unsafe { SetWindowPos(hwnd, None, r.left, r.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
            with(Settings::paint);
        }
        WM_PICTURE => {
            with(|s| {
                while let Ok((name, picture)) = s.done.try_recv() {
                    s.painter.add_image(name, &picture);
                }
                s.paint();
            });
        }
        WM_TIMER => {
            let calm = |t: &mut Instant| t.elapsed() > Duration::from_millis(400);
            if with(|s| s.unsaved.take_if(calm)).flatten().is_some() {
                change(true, |_, _| {});
            }
            // Somebody may have picked another skin in the menu, or saved its file.
            if let Some((now, skin)) = read_now()
                && let Some(true) = with(|s| s.now != now)
            {
                with(|s| s.follow(now, skin));
            }
        }
        WM_SETCURSOR if (lparam.0 & 0xffff) as u32 == HTCLIENT => {
            let field = with(|s| s.mouse.and_then(|m| s.spot_at(m)).is_some_and(|s| s.field)) == Some(true);
            unsafe { SetCursor(LoadCursorW(None, if field { IDC_IBEAM } else { IDC_ARROW }).ok()) };
            return LRESULT(1);
        }
        WM_MOUSEMOVE => {
            let Some(at) = point() else { return LRESULT(0) };
            let held = with(|s| {
                let on = |s: &Settings| under(&s.elements, s.mouse, |_| vec![]);
                let before = on(s);
                s.mouse = Some(at);
                if !s.selecting && s.held.is_none() && on(s) != before {
                    s.paint();
                }
                if s.selecting
                    && let Some(to) = s.letter_at(at.0)
                    && let Some((_, line)) = &mut s.typing
                {
                    line.go(to, true);
                }
                s.held.clone()
            });
            match held.flatten() {
                // Everything gets new clothes each time, which nobody sees more often than the screen shows it.
                Some(spot) if spot.track.is_some() && !spot.field => {
                    if with(|s| s.slid.elapsed() > FRAME) == Some(true) {
                        drag_slider(&spot, at.0, false);
                        with(|s| s.slid = Instant::now());
                    }
                }
                Some(_) => {
                    with(Settings::paint);
                }
                None => {}
            }
            window::track_leaving(hwnd);
        }
        window::WM_MOUSELEAVE => {
            with(|s| {
                s.mouse = None;
                s.paint();
            });
        }
        WM_MOUSEWHEEL => {
            let by = (wparam.0 >> 16) as i16 as f32 / WHEEL_DELTA as f32 * 60.0;
            with(|s| {
                s.scroll -= by;
                s.paint();
            });
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let Some(at) = point() else { return LRESULT(0) };
            let spot = with(|s| s.spot_at(at).cloned()).flatten();
            let typing = with(|s| s.typing.as_ref().map(|t| t.0.clone())).flatten();
            if typing.is_some() && spot.as_ref().map(|s| &s.knob) != typing.as_ref() {
                done_typing(true);
            }
            with(|s| {
                (s.focus, s.held, s.mouse) = (None, spot.clone(), Some(at));
            });
            unsafe { SetCapture(hwnd) };
            match spot {
                Some(s) if s.field => {
                    let again = typing.as_ref() == Some(&s.knob);
                    if !again {
                        act(s.knob);
                    } else {
                        with(|s| {
                            if let Some(to) = s.letter_at(at.0)
                                && let Some((_, line)) = &mut s.typing
                            {
                                line.go(to, unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0);
                                if msg == WM_LBUTTONDBLCLK {
                                    line.mark_all();
                                }
                                s.selecting = msg != WM_LBUTTONDBLCLK;
                            }
                            s.paint();
                        });
                    }
                }
                Some(s) if s.track.is_some() => drag_slider(&s, at.0, false),
                _ => {
                    with(Settings::paint);
                }
            }
        }
        WM_LBUTTONUP => {
            let at = point();
            let held = with(|s| {
                s.selecting = false;
                s.held.take()
            });
            let _ = unsafe { ReleaseCapture() };
            if let (Some(Some(spot)), Some(at)) = (held, at) {
                if spot.field {
                    with(Settings::paint);
                } else if spot.track.is_some() {
                    drag_slider(&spot, at.0, true);
                } else if with(|s| s.spot_at(at).is_some_and(|s| s.knob == spot.knob)) == Some(true) {
                    act(spot.knob);
                } else {
                    with(Settings::paint);
                }
            }
        }
        WM_CAPTURECHANGED => {
            with(|s| (s.held, s.selecting) = (None, false));
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            if key(VIRTUAL_KEY(wparam.0 as u16)) {
                return LRESULT(0);
            }
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        WM_CHAR => {
            let units = [wparam.0 as u16];
            if let Some(Ok(c)) = char::decode_utf16(units).next()
                && !c.is_control()
                && with(|s| matches!(&s.typing, Some((k, _)) if *k != Knob::Field(Field::Hotkey))) == Some(true)
            {
                put(c.encode_utf8(&mut [0; 4]));
            }
        }
        // What was typed counts, whatever somebody goes on to.
        WM_KILLFOCUS => done_typing(true),
        WM_CLOSE => {
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        WM_DESTROY => {
            if with(|s| s.unsaved.take()).flatten().is_some() {
                change(true, |_, _| {});
            }
            OPEN.store(0, Ordering::Relaxed);
            // Not from inside of it: then it is dropped by the next one.
            SETTINGS.with(|s| s.try_borrow_mut().map(|mut s| s.take())).ok();
            preview::give_back();
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_go_there_and_back() {
        let all = [Slide::Scale, Slide::Hue, Slide::Light, Slide::Text, Slide::ColorHue, Slide::Wide(0)];
        for s in all {
            let (from, to, step) = s.range();
            assert_eq!((s.value(0.0), s.value(1.0)), (from, to));
            for i in 0..=((to - from) / step) as i32 {
                let v = s.value(s.at(from + i as f32 * step));
                assert_eq!(s.value(s.at(v)), v);
            }
        }
        // What is there before anybody touches it can be reached again.
        for (s, v) in
            [(Slide::Scale, 1.0), (Slide::Hue, 0.0), (Slide::Light, 0.0), (Slide::Buttons, 1.0), (Slide::Round, 1.0)]
        {
            assert_eq!(s.value(s.at(v)), v);
        }
    }

    #[test]
    fn everything_can_be_reached_with_the_keys() {
        for (page, ..) in PAGES {
            for wide in [LEAST[0], 880.0] {
                let (mut s, _wanted) = made_up("cde", page, wide, 1.0, channel().1).unwrap();
                let all: Vec<_> = s.spots.iter().map(|s| s.knob.clone()).collect();
                s.step(false);
                assert_eq!(s.focus.as_ref(), all.get(2 + PAGES.len()), "{page:?}");
                for i in 1..all.len() {
                    s.step(false);
                    assert_eq!(s.focus.as_ref(), all.get((2 + PAGES.len() + i) % all.len()), "{page:?}");
                    // Two of the same could not be told apart.
                    assert_eq!(
                        all.iter().filter(|k| Some(*k) == s.focus.as_ref()).count(),
                        1,
                        "{page:?} {:?}",
                        s.focus
                    );
                    // And it can be seen.
                    let spot = s.spots.iter().find(|k| Some(&k.knob) == s.focus.as_ref()).unwrap();
                    assert!(spot.rect[1] >= 0.0 && spot.rect[1] < SIZE[1], "{page:?} {:?}", spot.rect);
                }
            }
        }
    }

    #[test]
    fn colors_have_names() {
        for s in skin::built_in() {
            let all = uses(&s);
            let mut names: Vec<_> = all.iter().map(|a| &a.1).collect();
            let count = names.len();
            names.sort();
            names.dedup();
            assert_eq!(names.len(), count, "{}", s.name);
        }
    }
}
