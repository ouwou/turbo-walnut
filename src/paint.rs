//! Draws a skin with Direct2D into a bitmap with transparency, which is then the window.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::time::Instant;

use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{
    DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_FORMAT_FLAGS, TIME_NOSECONDS,
};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::*;
use windows::core::*;
use windows_numerics::{Matrix3x2, Vector2};

use crate::apps::Picture;
use crate::audio::BANDS;
use crate::media::Media;
use crate::results::Item;
use crate::skin::{Align, Color, Element, Fill, Kind, PLACE, Skin};

/// What the icon on a button is known by.
fn icon_of<'a>(view: &'a View, windows: bool, task: Option<&'a Task>, n: usize) -> &'a String {
    task.filter(|_| windows).map_or_else(|| &view.pinned[n], |t| &t.icon)
}

/// The color most of what is colorful in an icon has, or a light gray.
fn tint(p: &Picture) -> [f32; 3] {
    let mut hues = [[0.0f32; 4]; 12];
    let mut all = 0.0;
    for p in p.pixels.chunks_exact(4).filter(|p| p[3] > 60) {
        let solid = p[3] as f32;
        let [b, g, r] = [p[0], p[1], p[2]].map(|v| (v as f32 / solid).min(1.0));
        let [hue, strong, bright] = crate::tweak::hsv([r, g, b, 1.0].map(|v| (v * 255.0) as u8));
        // Grays have no hue that means anything.
        let counts = strong * strong * bright;
        let into = &mut hues[(hue / 30.0) as usize % 12];
        for (sum, v) in into.iter_mut().zip([r, g, b, 1.0]) {
            *sum += v * counts;
        }
        all += 1.0;
    }
    let most = hues.into_iter().max_by(|a, b| a[3].total_cmp(&b[3])).unwrap_or_default();
    if most[3] <= all * 0.02 { [0.85; 3] } else { [0, 1, 2].map(|i| most[i] / most[3]) }
}

/// All that is shown.
pub struct View<'a> {
    pub text: &'a str,
    /// In UTF-16 units.
    pub caret: u32,
    /// The part of the text that is selected, in the same units.
    pub marked: (u32, u32),
    pub items: &'a [Item],
    pub selected: usize,
    pub scroll: usize,
    /// Where the mouse is, in units of the skin.
    pub mouse: Option<(f32, f32)>,
    pub levels: [f32; BANDS],
    pub peaks: [f32; BANDS],
    pub now: Now,
    pub note: &'a str,
    /// The mouse button is held down.
    pub pressed: bool,
    pub menu_open: bool,
    /// The desktop that is shown, from 1.
    pub desktop: usize,
    /// Files of what is pinned.
    pub pinned: &'a [String],
    /// Which of them have a window.
    pub running: &'a [bool],
    /// Their windows, where those have no buttons of their own.
    pub open: &'a [Option<Task>],
    pub tasks: &'a [Task],
    /// The icons beside the clock, by what the painter knows them by.
    pub tray: &'a [String],
    pub drawer_open: bool,
    /// Of the keyboard, as in "EN".
    pub language: &'a str,
    /// A window is being dragged, and can be dropped on a desktop.
    pub dragging: bool,
    /// How busy the processor was, from 0 to 1, the newest last, and how full the memory is.
    pub busy: &'a [f32],
    pub memory: f32,
    /// What plays.
    pub media: Option<&'a Media>,
    /// Which of the places of the skin the mouse is on.
    pub place: Option<&'a str>,
    /// All programs are listed.
    pub all: bool,
    /// The title of the active window, and the app it is of.
    pub window: &'a str,
    pub app: &'a str,
}

impl Default for View<'_> {
    fn default() -> Self {
        Self {
            text: "",
            caret: 0,
            marked: (0, 0),
            items: &[],
            selected: 0,
            scroll: 0,
            mouse: None,
            levels: [0.0; BANDS],
            peaks: [0.0; BANDS],
            now: Now::default(),
            note: "",
            pressed: false,
            menu_open: false,
            desktop: 1,
            pinned: &[],
            running: &[],
            open: &[],
            tasks: &[],
            tray: &[],
            drawer_open: false,
            language: "",
            dragging: false,
            busy: &[],
            memory: 0.0,
            media: None,
            place: None,
            all: false,
            window: "",
            app: "",
        }
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct Now {
    pub hour: u16,
    pub minute: u16,
    /// If it is to be seen.
    pub second: Option<u16>,
    /// Hours begin again after noon.
    pub twelve: Option<bool>,
    pub day: u16,
    pub weekday: &'static str,
    pub month: &'static str,
}

impl Now {
    /// With 24 hours, unless somebody wants all clocks to have twelve.
    fn time(&self) -> String {
        let twelve = self.twelve == Some(true);
        let hour = match self.hour % 12 {
            _ if !twelve => format!("{:02}", self.hour),
            0 => "12".into(),
            h => h.to_string(),
        };
        let second = self.second.map_or(String::new(), |s| format!(":{s:02}"));
        let half = if !twelve { "" } else { [" AM", " PM"][(self.hour >= 12) as usize] };
        format!("{hour}:{:02}{second}{half}", self.minute)
    }

    /// As Windows is set to show it, like "3:06 PM", unless somebody wants all clocks alike.
    fn local(&self) -> String {
        if self.twelve.is_some() {
            return self.time();
        }
        let second = self.second.unwrap_or_default();
        let time = SYSTEMTIME { wHour: self.hour, wMinute: self.minute, wSecond: second, ..Default::default() };
        let flags = if self.second.is_some() { TIME_FORMAT_FLAGS(0) } else { TIME_NOSECONDS };
        let mut text = [0u16; 80];
        let n = unsafe { GetTimeFormatEx(None, flags, Some(&time), None, Some(&mut text)) };
        String::from_utf16_lossy(&text[..(n - 1).max(0) as usize])
    }
}

/// An open window, as its button in the panel shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub window: isize,
    pub title: String,
    pub icon: String,
    pub active: bool,
    pub minimized: bool,
    /// Wants to be looked at.
    pub flashing: bool,
    /// How far, and which kind, as the program said.
    pub progress: Option<(f32, u32)>,
    pub badge: Option<String>,
    /// How many windows the button is for.
    pub count: usize,
}

/// How wide a separator between pinned apps is.
const SEPARATOR: f32 = 14.0;

/// Where each of what is pinned, or each window, goes: side by side, unless it is a column.
pub fn slots(e: &Element, all: &[bool]) -> Vec<[f32; 4]> {
    let [x, y, w, h] = e.rect;
    if e.column {
        // Windows one below the other, and what is pinned in as many columns as fit.
        let columns = if e.kind == Kind::Windows { 1 } else { columns(e, w) };
        let high = e.row.min(h / down(e, columns, all).max(1.0));
        let wide = (w + e.gap) / columns as f32;
        let gap = e.gap.min(high / 4.0);
        let (mut at, mut column) = (0.0, 0);
        let place = |&separator: &bool| {
            if separator {
                at += if column > 0 { 1.0 } else { 0.0 };
                column = 0;
                let rect = [x, y + at * high, w, (thin(e) * high - gap).max(1.0)];
                at += thin(e);
                return rect;
            }
            let rect = [x + column as f32 * wide, y + at * high, (wide - e.gap).max(0.0), high - gap];
            column += 1;
            if column == columns {
                (at, column) = (at + 1.0, 0);
            }
            rect
        };
        return all.iter().map(place).collect();
    }
    let wide = e.row.min(w / across(e, all).max(1.0));
    let mut at = x;
    let place = |&separator: &bool| {
        let own = wide * if separator { thin(e) } else { 1.0 };
        at += own;
        [at - own, y, (own - e.gap).max(0.0), h]
    };
    all.iter().map(place).collect()
}

/// How much of the room of a button a separator takes.
fn thin(e: &Element) -> f32 {
    (SEPARATOR / e.row.max(1.0)).min(0.4)
}

pub fn columns(e: &Element, wide: f32) -> usize {
    (wide / e.row).floor().max(1.0) as usize
}

/// The room of all in a row, in buttons. Those that are true are separators.
pub fn across(e: &Element, all: &[bool]) -> f32 {
    all.iter().map(|&s| if s { thin(e) } else { 1.0 }).sum()
}

/// The same below each other. A separator goes from one side to the other.
pub fn down(e: &Element, columns: usize, all: &[bool]) -> f32 {
    all.split(|&s| s).map(|part| part.len().div_ceil(columns) as f32).sum::<f32>()
        + all.iter().filter(|&&s| s).count() as f32 * thin(e)
}

/// Which of what is pinned are separators.
pub fn separators(pinned: &[String]) -> Vec<bool> {
    pinned.iter().map(|p| p == crate::pins::SEPARATOR).collect()
}

/// Where the icons of a tray go: in rows, as many as fit.
pub fn cells(e: &Element, count: usize) -> Vec<[f32; 4]> {
    let [x, y, w, h] = e.rect;
    let size = e.row.max(4.0);
    let (columns, rows) = ((w / size).floor().max(1.0) as usize, (h / size).floor().max(1.0) as usize);
    let used = count.min(columns * rows);
    // Few icons are in the middle, not at the top.
    let top = y + (h - used.div_ceil(columns) as f32 * size) / 2.0;
    (0..used).map(|i| [x + (i % columns) as f32 * size, top + (i / columns) as f32 * size, size, size]).collect()
}

/// Which elements look another way because of the mouse, and which of their rows, icons or buttons it is
/// on. While that is the same, so is the picture.
pub fn under(
    elements: &[Element],
    mouse: Option<(f32, f32)>,
    all: impl Fn(&Element) -> Vec<bool>,
) -> Vec<(usize, Option<usize>)> {
    let Some((x, y)) = mouse else { return vec![] };
    let inside = |[l, t, w, h]: &[f32; 4]| x >= *l && y >= *t && x < l + w && y < t + h;
    let part = |(n, e): (usize, &Element)| {
        let on = match e.kind {
            Kind::Pinned | Kind::Windows => slots(e, &all(e)).iter().position(inside),
            Kind::Tray => cells(e, all(e).len()).iter().position(inside),
            Kind::List => Some(((y - e.rect[1]) / e.row.max(1.0)) as usize),
            _ => None,
        };
        (n, on)
    };
    let changes = |e: &Element| {
        let parts = matches!(e.kind, Kind::Pinned | Kind::Windows | Kind::Tray | Kind::List);
        let hover = e.hover.is_some() || e.hover_image.is_some() || e.hover_color.is_some();
        parts || hover || e.flat || !e.action.is_empty()
    };
    let there = |e: &Element| e.contains(x, y) && e.clip.as_ref().is_none_or(inside) && changes(e);
    elements.iter().enumerate().filter(|(_, e)| there(e)).map(part).collect()
}

thread_local!(static SHARED: RefCell<Option<ManuallyDrop<ID2D1Factory>>> = const { RefCell::new(None) });

/// The next painter gets a new factory. That of now goes with the last painter that has it, and with it
/// all it keeps, which is 20 MB after many skins.
pub fn start_over() {
    drop(SHARED.take().map(ManuallyDrop::into_inner));
}

/// One for all windows of a thread, as each has buffers of several MB for gradients and round corners.
/// At the end of a process it is not let go, as that would be too late for it.
fn factory() -> Result<ID2D1Factory> {
    SHARED.with_borrow_mut(|shared| {
        if let Some(factory) = shared {
            return Ok(ID2D1Factory::clone(factory));
        }
        let new: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        *shared = Some(ManuallyDrop::new(new.clone()));
        Ok(new)
    })
}

pub struct Painter {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u8,
    pub width: i32,
    pub height: i32,
    /// Icons, by what Windows knows them by. `None` where there is none.
    icons: HashMap<String, Option<ID2D1Bitmap>>,
    images: HashMap<String, Option<ID2D1Bitmap>>,
    /// The color each icon is known by.
    tints: HashMap<String, [f32; 3]>,
    /// How far what the mouse is on has lit up, by element and part, and where the mouse was on it.
    lit: RefCell<HashMap<(usize, usize), (f32, f32)>>,
    /// When it last painted, how long before that, and whether anything still lights up or fades.
    painted: Cell<(Option<Instant>, f32, bool)>,
    scale: f32,
    /// The shape its window has now, if what is behind that is blurred.
    pub outline: RefCell<Vec<RECT>>,
}

impl Painter {
    pub fn new() -> Result<Self> {
        Self::of(factory()?)
    }

    /// For what is not there for long. The factory all others share stays, with all it keeps.
    pub fn alone() -> Result<Self> {
        Self::of(unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? })
    }

    fn of(d2d: ID2D1Factory) -> Result<Self> {
        unsafe {
            let dwrite = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let target = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: pixel_format(),
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            })?;
            let dc = CreateCompatibleDC(None);
            Ok(Self {
                d2d,
                dwrite,
                target,
                dc,
                bitmap: HBITMAP::default(),
                bits: std::ptr::null_mut(),
                width: 0,
                height: 0,
                icons: HashMap::new(),
                images: HashMap::new(),
                tints: HashMap::new(),
                lit: RefCell::default(),
                painted: Cell::default(),
                scale: 1.0,
                outline: RefCell::default(),
            })
        }
    }

    pub fn dc(&self) -> HDC {
        self.dc
    }

    pub fn resize(&mut self, width: i32, height: i32) -> Result<()> {
        if (width, height) == (self.width, self.height) {
            return Ok(());
        }
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        unsafe {
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(self.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(self.dc, bitmap.into());
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
            (self.bitmap, self.bits, self.width, self.height) = (bitmap, bits.cast(), width, height);
        }
        Ok(())
    }

    /// Premultiplied BGRA.
    pub fn pixels(&self) -> &[u8] {
        let _ = unsafe { GdiFlush() };
        unsafe { std::slice::from_raw_parts(self.bits, (self.width * self.height * 4) as usize) }
    }

    pub fn has_icon(&self, of: &str) -> bool {
        self.icons.contains_key(of)
    }

    pub fn add_icon(&mut self, of: String, picture: Option<Picture>) {
        if self.icons.len() > 600 {
            self.icons.clear();
            self.tints.clear();
        }
        if let Some(p) = &picture {
            self.tints.insert(of.clone(), tint(p));
        }
        let bitmap = picture.and_then(|p| self.upload(&p, 1.0).ok());
        self.icons.insert(of, bitmap);
    }

    /// Pictures of the skin before are of no use anymore.
    pub fn skin_changed(&mut self) {
        self.images.retain(|name, _| name.contains(':'));
        self.lit.borrow_mut().clear();
    }

    /// Nothing is lit up any more, at once.
    pub fn unlight(&mut self) {
        self.lit.borrow_mut().clear();
    }

    /// It has to be painted again soon, as something lights up or fades.
    pub fn fades(&self) -> bool {
        self.painted.get().2
    }

    pub fn painted_within(&self, milliseconds: u32) -> bool {
        self.painted.get().0.is_some_and(|last| last.elapsed().as_millis() < milliseconds as u128)
    }

    /// How far something has lit up, from 0 to 1, and where the mouse is or was on it.
    fn lit(&self, skin: &Skin, of: (usize, usize), on: bool, mouse: Option<(f32, f32)>) -> (f32, f32) {
        let at = mouse.map_or(0.0, |m| m.0);
        let [up, down] = skin.fade;
        if up + down <= 0.0 {
            return (on as u8 as f32, at);
        }
        let mut all = self.lit.borrow_mut();
        let (was, x) = all.get(&of).copied().unwrap_or_default();
        let (last, since, fades) = self.painted.get();
        let new = if on { (was + since / up.max(0.001)).min(1.0) } else { (was - since / down.max(0.001)).max(0.0) };
        let x = if on { at } else { x };
        if new > 0.0 || on {
            all.insert(of, (new, x));
        } else {
            all.remove(&of);
        }
        self.painted.set((last, since, fades || new != on as u8 as f32));
        (new, x)
    }

    /// One that is not of the skin. There is a colon in its name, which files cannot have.
    pub fn add_image(&mut self, name: String, picture: &Picture) {
        let bitmap = self.upload(picture, 1.0).ok();
        self.images.insert(name, bitmap);
    }

    /// With so many pixels for a unit of `slice`.
    fn upload(&self, p: &Picture, dense: f32) -> Result<ID2D1Bitmap> {
        let dpi = 96.0 * dense;
        let props = D2D1_BITMAP_PROPERTIES { pixelFormat: pixel_format(), dpiX: dpi, dpiY: dpi };
        let size = D2D_SIZE_U { width: p.width, height: p.height };
        unsafe { self.target.CreateBitmap(size, Some(p.pixels.as_ptr().cast()), p.width * 4, &props) }
    }

    pub fn paint(&mut self, skin: &Skin, elements: &[Element], view: &View, scale: f32) -> Result<()> {
        self.paint_part(skin, elements, view, scale, None)
    }

    /// Only what is in a rectangle. The rest stays as it was.
    pub fn paint_part(
        &mut self,
        skin: &Skin,
        elements: &[Element],
        view: &View,
        scale: f32,
        part: Option<[f32; 4]>,
    ) -> Result<()> {
        self.scale = scale;
        let now = Instant::now();
        // After a while without anything to paint, it begins now.
        let since = self.painted.get().0.map_or(0.0, |last| (now - last).as_secs_f32().min(0.033));
        // What is not in this part goes on fading.
        self.painted.set((Some(now), since, part.is_some() && self.fades()));
        let names = elements.iter().flat_map(Element::images);
        for name in names.filter(|n| !self.images.contains_key(*n)).collect::<Vec<_>>() {
            // Not there yet, or an icon.
            if name.contains(':') || name == PLACE {
                continue;
            }
            let used: u32 =
                self.images.values().flatten().map(|b| unsafe { b.GetPixelSize() }).map(|s| s.width * s.height).sum();
            let picture = match &**name {
                "{user}" => crate::apps::picture_of_user(),
                _ => read_png(skin, name, MOST_PIXELS - used),
            };
            let dense = if name.ends_with("@2x.png") { 2.0 } else { 1.0 };
            let bitmap = picture.and_then(|p| self.upload(&p, dense).ok());
            self.images.insert(name.clone(), bitmap);
        }
        unsafe {
            let all = RECT { left: 0, top: 0, right: self.width, bottom: self.height };
            self.target.BindDC(self.dc, &all)?;
            self.target.BeginDraw();
            self.target.SetTransform(&Matrix3x2::scale(scale, scale));
            if let Some(part) = part {
                self.target.PushAxisAlignedClip(&area(part), D2D1_ANTIALIAS_MODE_ALIASED);
            }
            self.target.Clear(Some(&D2D1_COLOR_F::default()));
            self.target.SetAntialiasMode(if skin.pixels {
                D2D1_ANTIALIAS_MODE_ALIASED
            } else {
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE
            });
            let mut drawn = Ok(());
            for (n, e) in elements.iter().enumerate().filter(|(_, e)| part.is_none_or(|p| meet(p, e.rect))) {
                if let Some(clip) = e.clip {
                    self.target.PushAxisAlignedClip(&area(clip), D2D1_ANTIALIAS_MODE_ALIASED);
                }
                drawn = drawn.and(self.element(skin, n, e, view));
                if e.clip.is_some() {
                    self.target.PopAxisAlignedClip();
                }
            }
            if part.is_some() {
                self.target.PopAxisAlignedClip();
            }
            self.target.EndDraw(None, None)?;
            drawn
        }
    }

    unsafe fn element(&self, skin: &Skin, n: usize, e: &Element, view: &View) -> Result<()> {
        unsafe {
            // ClearType needs to know what is behind it, which is the desktop here.
            self.target.SetTextAntialiasMode(if is_sharp(skin, e) {
                D2D1_TEXT_ANTIALIAS_MODE_ALIASED
            } else {
                D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE
            });
            match e.kind {
                Kind::Pinned | Kind::Windows => return self.tasks(skin, n, e, view),
                Kind::Tray => return self.tray(skin, n, e, view),
                _ => {}
            }
            let there = |x, y| e.clip.is_none_or(|[l, t, w, h]| x >= l && y >= t && x < l + w && y < t + h);
            let hovered = view.mouse.is_some_and(|(x, y)| e.contains(x, y) && there(x, y));
            let on = match &*e.action {
                "menu" => view.menu_open,
                "drawer" => view.drawer_open,
                a => a.strip_prefix("desktop:").is_some_and(|n| n.parse() == Ok(view.desktop)),
            };
            let down = on
                || hovered && view.pressed && !e.action.is_empty() && !view.dragging
                || hovered && view.dragging && e.action.starts_with("desktop:");
            let changes = e.hover.is_some() || e.hover_image.is_some();
            let lit = if changes { self.lit(skin, (n, 0), hovered, view.mouse).0 } else { 0.0 };
            let fill = if on && e.selected.is_some() {
                e.selected.as_ref()
            } else if lit == 1.0 {
                e.hover.as_ref().or(e.fill.as_ref())
            } else {
                e.fill.as_ref()
            };
            self.shape(skin, e, fill)?;
            if let Some(hover) = e.hover.as_ref().filter(|_| lit > 0.0 && lit < 1.0 && !(on && e.selected.is_some())) {
                let over = Element { opacity: e.opacity * lit, stroke: None, ..e.clone() };
                self.shape(skin, &over, Some(hover))?;
            }
            if !e.flat || hovered || down {
                self.bevel(skin, e, e.rect, down)?;
            }
            if let Some(of) = e.image.as_ref().and_then(|i| i.strip_prefix("icon:")) {
                if let Some(Some(bitmap)) = self.icons.get(of) {
                    self.image(skin, bitmap, e.rect, None, e.opacity);
                }
                return Ok(());
            }
            if e.image.as_deref() == Some(PLACE) {
                return self.places(skin, n, e, view);
            }
            let there = |place: &str| matches!(self.icons.get(&format!("place:{place}")), Some(Some(_)));
            let gone = if e.yields { self.lit(skin, (n, 1), view.place.is_some_and(there), None).0 } else { 0.0 };
            let opacity = e.opacity * (1.0 - gone);
            let chosen = e.selected_image.as_ref().filter(|_| down);
            let hover = e.hover_image.as_ref().filter(|_| lit > 0.0 && chosen.is_none());
            // In place of the other, or over it.
            let under = if hover.is_some() && skin.fade == [0.0; 2] { None } else { e.image.as_ref() };
            let under = e.mark_image.as_ref().filter(|_| view.all && e.kind == Kind::Image).or(under);
            if let Some(bitmap) = self.picture(chosen.or(under)) {
                self.image(skin, bitmap, e.rect, e.slice, opacity);
            }
            if let Some(bitmap) = self.picture(hover) {
                self.image(skin, bitmap, e.rect, e.slice, opacity * lit);
            }
            match e.kind {
                Kind::Text | Kind::Button if !e.text.is_empty() => {
                    let text = e
                        .text
                        .replace("{time}", &view.now.time())
                        .replace("{local time}", &put(&e.text, "{local time}", || view.now.local()))
                        .replace("{local date}", &put(&e.text, "{local date}", local_date))
                        .replace("{date}", &format!("{} {} {}", view.now.weekday, view.now.day, view.now.month))
                        .replace("{day}", &view.now.day.to_string())
                        .replace("{month}", view.now.month)
                        .replace("{weekday}", view.now.weekday)
                        .replace("{language}", view.language)
                        .replace("{cpu}", &format!("{:.0}", view.busy.last().unwrap_or(&0.0) * 100.0))
                        .replace("{memory}", &format!("{:.0}", view.memory * 100.0))
                        .replace("{skin}", &skin.name)
                        .replace("{user}", &crate::apps::user())
                        .replace("{note}", view.note)
                        .replace("{all programs}", if view.all { "Back" } else { "All Programs" })
                        .replace("{count}", &view.items.len().to_string())
                        .replace("{window}", view.window)
                        .replace("{app}", view.app)
                        .replace("{play}", view.media.map_or("", Media::symbol))
                        .replace("{artist}", view.media.map_or("", |m| &m.artist))
                        .replace("{title}", view.media.map_or("", |m| &m.title));
                    // There is nothing before or after it.
                    let faint = view.media.is_some_and(|m| match &*e.action {
                        "media:previous" => !m.before,
                        "media:next" => !m.after,
                        _ => false,
                    });
                    let opacity = if faint { e.opacity * 0.35 } else { e.opacity };
                    let [left, right] = e.inset.unwrap_or_default();
                    let wide = e.rect[2] - left - right;
                    // Skins leave room for what they show themselves. Longer ones are smaller.
                    let own = view.now.twelve.is_none() && view.now.second.is_none();
                    let longer = e.text.contains("{local") || e.text.contains("{time") && !own;
                    let by = if longer { (wide / self.measure(skin, e, &text).max(1.0)).min(1.0) } else { 1.0 };
                    let layout = self.layout(skin, e, &text, e.size * by, wide, e.rect[3], e.align)?;
                    slant(e, &layout)?;
                    let color = match () {
                        _ if on && e.selected_color.is_some() => &e.selected_color,
                        _ if hovered && e.hover_color.is_some() => &e.hover_color,
                        _ => &e.color,
                    };
                    let color = self.color(skin, color.as_deref(), opacity)?;
                    self.text(&layout, e.rect[0] + left, e.rect[1], color)?;
                }
                Kind::Clock => self.clock(skin, e, view)?,
                Kind::Meter => self.meter(skin, e, view)?,
                Kind::Search => self.search(skin, e, view)?,
                Kind::List => self.list(skin, e, view)?,
                Kind::Visualizer => self.visualizer(skin, e, view)?,
                _ => {}
            }
            Ok(())
        }
    }

    unsafe fn shape(&self, skin: &Skin, e: &Element, fill: Option<&Fill>) -> Result<()> {
        unsafe {
            // The fill of a visualizer is for its bars.
            let fill = fill.filter(|_| e.kind != Kind::Visualizer);
            let rect = area(e.rect);
            let fill = fill.map(|f| self.fill(skin, f, e.rect, e.angle, e.opacity)).transpose()?;
            let stroke = e.stroke.as_deref().map(|c| self.color(skin, Some(c), e.opacity)).transpose()?;
            if e.points.len() >= 3 {
                let shape = self.polygon(e)?;
                if let Some(b) = &fill {
                    self.target.FillGeometry(&shape, b, None);
                }
                if let Some(b) = &stroke {
                    self.target.DrawGeometry(&shape, b, e.stroke_width, None);
                }
            } else {
                let round = |r: D2D_RECT_F| D2D1_ROUNDED_RECT { rect: r, radiusX: e.radius, radiusY: e.radius };
                if let Some(b) = &fill {
                    if e.radius > 0.0 {
                        self.target.FillRoundedRectangle(&round(rect), b);
                    } else {
                        self.target.FillRectangle(&rect, b);
                    }
                }
                if let Some(b) = &stroke {
                    // Inside of the rect.
                    let half = e.stroke_width / 2.0;
                    let [x, y, w, h] = e.rect;
                    let inner = area([x + half, y + half, w - half * 2.0, h - half * 2.0]);
                    if e.radius > 0.0 {
                        self.target.DrawRoundedRectangle(&round(inner), b, e.stroke_width, None);
                    } else {
                        self.target.DrawRectangle(&inner, b, e.stroke_width, None);
                    }
                }
            }
            Ok(())
        }
    }

    /// Edges as if lit from the top left, or from below when `down`.
    unsafe fn bevel(&self, skin: &Skin, e: &Element, rect: [f32; 4], down: bool) -> Result<()> {
        unsafe {
            self.edges(skin, e, &e.bevel, rect, down, 0)?;
            let first = if e.bevel.is_some() { (e.bevel_width * self.scale).round().max(1.0) as u32 } else { 0 };
            self.edges(skin, e, &e.inner_bevel, rect, down, first)
        }
    }

    /// One bevel, so many pixels inside of the rect.
    unsafe fn edges(
        &self,
        skin: &Skin,
        e: &Element,
        bevel: &Option<[String; 2]>,
        rect: [f32; 4],
        down: bool,
        first: u32,
    ) -> Result<()> {
        let Some([light, dark]) = bevel else { return Ok(()) };
        let (light, dark) = if down { (dark, light) } else { (light, dark) };
        let light = self.color(skin, Some(light), e.opacity)?;
        let dark = self.color(skin, Some(dark), e.opacity)?;
        // Whole pixels, so that all edges are equally wide.
        let pixel = 1.0 / self.scale;
        let snap = |v: f32| (v * self.scale).round() * pixel;
        let (x, y) = (snap(rect[0]), snap(rect[1]));
        let (w, h) = (snap(rect[0] + rect[2]) - x, snap(rect[1] + rect[3]) - y);
        for i in 0..(e.bevel_width * self.scale).round().max(1.0) as u32 {
            let i = (first + i) as f32 * pixel;
            let (x, y, w, h) = (x + i, y + i, w - i * 2.0, h - i * 2.0);
            if w <= pixel || h <= pixel {
                break;
            }
            unsafe {
                self.target.FillRectangle(&area([x, y + h - pixel, w, pixel]), &dark);
                self.target.FillRectangle(&area([x + w - pixel, y, pixel, h]), &dark);
                self.target.FillRectangle(&area([x, y, w - pixel, pixel]), &light);
                self.target.FillRectangle(&area([x, y, pixel, h - pixel]), &light);
            }
        }
        Ok(())
    }

    unsafe fn clock(&self, skin: &Skin, e: &Element, view: &View) -> Result<()> {
        unsafe {
            let [x, y, w, h] = e.rect;
            let (mx, my, r) = (x + w / 2.0, y + h / 2.0, w.min(h) / 2.0);
            // Hands of a large clock are thicker.
            let thick = (r / 22.0).max(1.0);
            let color = self.color(skin, e.color.as_deref(), e.opacity)?;
            let ticks = self.color(skin, e.dim.as_deref().or(e.color.as_deref()), e.opacity)?;
            let at = |turn: f32, far: f32| {
                let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
                Vector2 { X: mx + sin * far * r, Y: my - cos * far * r }
            };
            let before = self.target.GetAntialiasMode();
            self.target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            for i in 0..12 {
                let from = if i % 3 == 0 { 0.7 } else { 0.8 };
                self.target.DrawLine(at(i as f32 / 12.0, from), at(i as f32 / 12.0, 0.9), &ticks, thick, None);
            }
            let minute = view.now.minute as f32 / 60.0;
            let hour = ((view.now.hour % 12) as f32 + minute) / 12.0;
            if let Some(second) = view.now.second {
                self.target.DrawLine(
                    at(second as f32 / 60.0, -0.15),
                    at(second as f32 / 60.0, 0.8),
                    &ticks,
                    thick,
                    None,
                );
            }
            self.target.DrawLine(at(hour, -0.1), at(hour, 0.48), &color, 2.4 * thick, None);
            self.target.DrawLine(at(minute, -0.1), at(minute, 0.74), &color, 1.5 * thick, None);
            self.target.SetAntialiasMode(before);
            Ok(())
        }
    }

    unsafe fn meter(&self, skin: &Skin, e: &Element, view: &View) -> Result<()> {
        unsafe {
            let edge = if e.bevel.is_some() { e.bevel_width } else { 0.0 } + 1.0;
            let [x, y, w, h] = [e.rect[0] + edge, e.rect[1] + edge, e.rect[2] - edge * 2.0, e.rect[3] - edge * 2.0];
            let bars = e.bars.clamp(1, 60);
            let step = w / bars as f32;
            let brush = self.color(skin, e.color.as_deref(), e.opacity)?;
            for (n, busy) in view.busy.iter().rev().take(bars).enumerate() {
                let high = (busy * h).max(1.0);
                let left = x + w - (n + 1) as f32 * step;
                self.target.FillRectangle(&area([left, y + h - high, (step - e.gap).max(1.0), high]), &brush);
            }
            if view.memory > 0.0 {
                let line = self.color(skin, e.dim.as_deref().or(e.color.as_deref()), e.opacity)?;
                self.target.FillRectangle(&area([x, y + (1.0 - view.memory) * (h - 1.5), w, 1.5]), &line);
            }
            Ok(())
        }
    }

    unsafe fn tasks(&self, skin: &Skin, of: usize, e: &Element, view: &View) -> Result<()> {
        unsafe {
            let windows = e.kind == Kind::Windows;
            let all = if windows { vec![false; view.tasks.len()] } else { separators(view.pinned) };
            for (n, rect) in slots(e, &all).into_iter().enumerate() {
                let [x, y, w, h] = rect;
                if all[n] {
                    self.separator(rect, e.column)?;
                    continue;
                }
                let task = if windows { view.tasks.get(n) } else { view.open.get(n).and_then(Option::as_ref) };
                // Without titles, the icon is in the middle.
                let titled = windows && e.align != Align::Center;
                let hovered = view.mouse.is_some_and(|(mx, my)| mx >= x && mx < x + w && my >= y && my < y + h);
                let active = task.is_some_and(|t| t.active);
                let mark = e.mark.as_deref().filter(|_| task.is_some_and(|t| t.flashing && !t.active));
                let fill = match task {
                    Some(t) if t.active => e.selected.as_ref().or(e.fill.as_ref()),
                    _ if mark.is_some() => None,
                    _ if hovered => e.hover.as_ref().or(e.fill.as_ref()),
                    _ => e.fill.as_ref(),
                };
                let shape = D2D1_ROUNDED_RECT { rect: area(rect), radiusX: e.radius, radiusY: e.radius };
                let brush = match fill {
                    Some(f) => Some(self.fill(skin, f, rect, e.angle, e.opacity)?),
                    None => mark.map(|m| self.color(skin, Some(m), 1.0)?.cast()).transpose()?,
                };
                let (lit, at) = self.lit(skin, (of, n), hovered, view.mouse);
                let soft = skin.fade != [0.0; 2];
                let plate = match task {
                    Some(t) if t.active => e.selected_image.as_ref().or(e.image.as_ref()),
                    Some(t) if t.flashing => e.mark_image.as_ref().or(e.image.as_ref()),
                    _ if hovered && !soft => e.hover_image.as_ref().or(e.image.as_ref().filter(|_| task.is_some())),
                    _ => e.image.as_ref().filter(|_| task.is_some()),
                };
                // With a title, that says how many there are.
                let count = task.filter(|_| plate.is_some() && !titled).map_or(1, |t| t.count);
                if let Some(bitmap) = self.picture(plate) {
                    self.plate(skin, bitmap, rect, e, count);
                }
                if soft && lit > 0.0 {
                    let room = [x, y, w - behind(count), h];
                    if e.glow && task.is_some() {
                        self.glow(self.tints.get(icon_of(view, windows, task, n)), room, at, lit)?;
                    } else if let Some(bitmap) = self.picture(e.hover_image.as_ref().filter(|_| !active)) {
                        self.image(skin, bitmap, room, e.slice, e.opacity * lit);
                    }
                }
                if let Some(brush) = brush.filter(|_| !active || e.selected.is_some() || e.selected_image.is_none()) {
                    self.target.FillRoundedRectangle(&shape, &brush);
                }
                if !e.flat || hovered || active {
                    self.bevel(skin, e, rect, active || hovered && view.pressed)?;
                }
                // Behind the icon, all over the plate.
                let progress = task.and_then(|t| t.progress).map(progress);
                if let Some((far, color, faint)) = progress.filter(|_| plate.is_some()) {
                    let inner = [x + 2.0, y + 2.0, (w - behind(count) - 4.0) * far, h - 4.0];
                    self.target.FillRectangle(&area(inner), &self.color(skin, Some(color), faint * 0.6)?);
                }
                let icon = e.icon.min(w - 4.0).min(h - 2.0).max(0.0);
                let [before, after] = e.inset.unwrap_or([7.0, 6.0]);
                let middle = (w - behind(count) - icon) / 2.0;
                let left = if titled { x + before.min(middle) } else { x + middle };
                if let Some(Some(bitmap)) = self.icons.get(icon_of(view, windows, task, n)) {
                    let at = area([left, y + (h - icon) / 2.0, icon, icon]);
                    let faint = if task.is_some_and(|t| t.minimized && plate.is_none()) { 0.55 } else { 1.0 };
                    let mode = D2D1_BITMAP_INTERPOLATION_MODE_LINEAR;
                    self.target.DrawBitmap(bitmap, Some(&at), faint, mode, None);
                }
                if !windows && plate.is_none() && view.running.get(n) == Some(&true) {
                    let line = self.color(skin, e.dim.as_deref().or(e.color.as_deref()), 1.0)?;
                    self.target.FillRectangle(&area([x + w / 2.0 - 7.0, y + h - 5.0, 14.0, 2.0]), &line);
                }
                if let Some(Some(bitmap)) = task.and_then(|t| t.badge.as_ref()).and_then(|b| self.icons.get(b)) {
                    let size = icon * 0.62;
                    let at = area([left + icon - size * 0.7, y + (h + icon) / 2.0 - size * 0.85, size, size]);
                    let mode = D2D1_BITMAP_INTERPOLATION_MODE_LINEAR;
                    self.target.DrawBitmap(bitmap, Some(&at), 1.0, mode, None);
                }
                if let Some((far, color, faint)) = progress.filter(|_| plate.is_none()) {
                    let brush = self.color(skin, Some(color), faint)?;
                    // As far in as a round corner is at the lower edge of the line, 2 above that of the button.
                    let round = e.radius.min(w / 2.0).min(h / 2.0);
                    let inset = 2.0 + round - (round.powi(2) - (round - 2.0).max(0.0).powi(2)).sqrt();
                    self.target.FillRectangle(&area([x + inset, y + h - 5.0, (w - 2.0 * inset) * far, 3.0]), &brush);
                }
                let (from, room) = (left + icon + after, x + w - left - icon - after - 7.0);
                if let Some(task) = task.filter(|_| titled && room > 12.0) {
                    let weight = e.selected_weight.filter(|_| active).unwrap_or(e.weight);
                    let bold = Element { weight, ..e.clone() };
                    let layout = self.layout(skin, &bold, &task.title, e.size, room, h, Align::Left)?;
                    let color = match task {
                        t if t.active => e.selected_color.as_deref().or(e.color.as_deref()),
                        _ if mark.is_some() => e.mark_color.as_deref().or(e.color.as_deref()),
                        _ if hovered && e.hover_color.is_some() => e.hover_color.as_deref(),
                        t if t.minimized => e.dim.as_deref().or(e.color.as_deref()),
                        _ => e.color.as_deref(),
                    };
                    self.text(&layout, from, y, self.color(skin, color, 1.0)?)?;
                }
            }
            Ok(())
        }
    }

    /// Dark beside light, which can be seen on anything.
    unsafe fn separator(&self, [x, y, w, h]: [f32; 4], lies: bool) -> Result<()> {
        unsafe {
            for (n, (grey, alpha)) in [(0.0, 0.45), (1.0, 0.35)].into_iter().enumerate() {
                let color = D2D1_COLOR_F { r: grey, g: grey, b: grey, a: alpha };
                let brush = self.target.CreateSolidColorBrush(&color, None)?;
                let n = n as f32;
                let line = if lies {
                    [x + w * 0.15, (y + h / 2.0).round() - 1.0 + n, w * 0.7, 1.0]
                } else {
                    [(x + w / 2.0).round() - 1.0 + n, y + h * 0.2, 1.0, h * 0.6]
                };
                self.target.FillRectangle(&area(line), &brush);
            }
            Ok(())
        }
    }

    unsafe fn tray(&self, skin: &Skin, of: usize, e: &Element, view: &View) -> Result<()> {
        unsafe {
            for (n, (key, cell)) in view.tray.iter().zip(cells(e, view.tray.len())).enumerate() {
                let [x, y, w, h] = cell;
                let hovered = view.mouse.is_some_and(|(mx, my)| mx >= x && mx < x + w && my >= y && my < y + h);
                if let Some(f) = e.hover.as_ref().filter(|_| hovered) {
                    self.target.FillRectangle(&area(cell), &self.fill(skin, f, cell, e.angle, 1.0)?);
                    self.bevel(skin, e, cell, view.pressed)?;
                }
                let lit = if e.hover_image.is_some() { self.lit(skin, (of, n), hovered, None).0 } else { 0.0 };
                if let Some(bitmap) = self.picture(e.hover_image.as_ref().filter(|_| lit > 0.0)) {
                    self.image(skin, bitmap, cell, e.slice, lit);
                }
                if let Some(Some(bitmap)) = self.icons.get(key) {
                    let at = area([x + (w - e.icon) / 2.0, y + (h - e.icon) / 2.0, e.icon, e.icon]);
                    let mode = D2D1_BITMAP_INTERPOLATION_MODE_LINEAR;
                    self.target.DrawBitmap(bitmap, Some(&at), 1.0, mode, None);
                }
            }
            Ok(())
        }
    }

    /// A light in the color of an icon, below the button and where the mouse is on it.
    unsafe fn glow(&self, tint: Option<&[f32; 3]>, [x, y, w, h]: [f32; 4], at: f32, lit: f32) -> Result<()> {
        let tint = *tint.unwrap_or(&[0.8; 3]);
        // So much of it, the rest white.
        let color = |of: f32, a: f32| {
            let [r, g, b] = tint.map(|c| c * of + 1.0 - of);
            D2D1_COLOR_F { r, g, b, a: a * lit }
        };
        let stop = |position, color| D2D1_GRADIENT_STOP { position, color };
        let stops = [
            stop(0.0, color(0.35, 0.95)),
            stop(0.3, color(0.65, 0.8)),
            stop(0.7, color(0.9, 0.45)),
            stop(1.0, color(1.0, 0.22)),
        ];
        let light = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
            center: Vector2 { X: at.clamp(x, x + w), Y: y + h },
            radiusX: w * 0.9,
            radiusY: h * 1.1,
            ..Default::default()
        };
        // Inside of the dark and the light line around it.
        let inner = D2D1_ROUNDED_RECT { rect: area([x + 1.5, y + 1.5, w - 3.0, h - 3.0]), radiusX: 1.5, radiusY: 1.5 };
        unsafe {
            let stops = self.target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let brush = self.target.CreateRadialGradientBrush(&light, None, &stops)?;
            self.target.FillRoundedRectangle(&inner, &brush);
        }
        Ok(())
    }

    /// The icon of the place the mouse is on, while those before it fade.
    unsafe fn places(&self, skin: &Skin, n: usize, e: &Element, view: &View) -> Result<()> {
        for (i, place) in skin.places().enumerate() {
            let (lit, _) = self.lit(skin, (n, i), view.place == Some(place), None);
            if let Some(Some(bitmap)) = self.icons.get(&format!("place:{place}")).filter(|_| lit > 0.0) {
                unsafe { self.image(skin, bitmap, e.rect, None, e.opacity * lit) };
            }
        }
        Ok(())
    }

    unsafe fn polygon(&self, e: &Element) -> Result<ID2D1PathGeometry> {
        unsafe {
            let at = |p: [f32; 2]| Vector2 { X: e.rect[0] + p[0], Y: e.rect[1] + p[1] };
            let middle = |a: Vector2, b: Vector2| Vector2 { X: (a.X + b.X) / 2.0, Y: (a.Y + b.Y) / 2.0 };
            let points: Vec<Vector2> = e.points.iter().map(|&p| at(p)).collect();
            let shape = self.d2d.CreatePathGeometry()?;
            let sink = shape.Open()?;
            if e.smooth {
                // From the middle of each side to that of the next, bent towards the corner.
                let n = points.len();
                sink.BeginFigure(middle(points[n - 1], points[0]), D2D1_FIGURE_BEGIN_FILLED);
                for i in 0..n {
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                        point1: points[i],
                        point2: middle(points[i], points[(i + 1) % n]),
                    });
                }
            } else {
                sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLines(&points[1..]);
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            Ok(shape)
        }
    }

    fn picture(&self, name: Option<&String>) -> Option<&ID2D1Bitmap> {
        self.images.get(name?)?.as_ref()
    }

    /// The button of some windows, with the edges of up to two more behind it.
    unsafe fn plate(&self, skin: &Skin, bitmap: &ID2D1Bitmap, [x, y, w, h]: [f32; 4], e: &Element, count: usize) {
        let more = behind(count);
        let mut out = 0.0;
        while out < more {
            let strip = area([x + w - out - EDGE, y, EDGE, h]);
            unsafe { self.target.PushAxisAlignedClip(&strip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
            unsafe { self.image(skin, bitmap, [x, y, w - out, h], e.slice, e.opacity) };
            unsafe { self.target.PopAxisAlignedClip() };
            out += EDGE;
        }
        unsafe { self.image(skin, bitmap, [x, y, w - more, h], e.slice, e.opacity) };
    }

    unsafe fn image(&self, skin: &Skin, bitmap: &ID2D1Bitmap, rect: [f32; 4], slice: Option<[f32; 4]>, opacity: f32) {
        let size = unsafe { bitmap.GetSize() };
        // Pixel art is only for making it larger. Pictures for sharper screens are made smaller smoothly.
        let mode = if skin.pixels && size.width < rect[2] * 2.0 {
            D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR
        } else {
            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR
        };
        let draw = |to: D2D_RECT_F, from: Option<D2D_RECT_F>| unsafe {
            self.target.DrawBitmap(bitmap, Some(&to), opacity, mode, from.as_ref().map(|f| f as *const _));
        };
        let Some([l, t, r, b]) = slice else { return draw(area(rect), None) };
        let [x, y, w, h] = rect;
        // On whole pixels no seams show between the parts.
        let snap = |v: f32| (v * self.scale).round() / self.scale;
        let end = |v: f32| if skin.sharp { snap(v) } else { v };
        let to_x = [end(x), snap(x + l), snap(x + w - r), end(x + w)];
        let to_y = [end(y), snap(y + t), snap(y + h - b), end(y + h)];
        let (from_x, from_y) = ([0.0, l, size.width - r, size.width], [0.0, t, size.height - b, size.height]);
        let part = |xs: &[f32; 4], ys: &[f32; 4], i: usize, j: usize| D2D_RECT_F {
            left: xs[i],
            top: ys[j],
            right: xs[i + 1],
            bottom: ys[j + 1],
        };
        for (i, j) in (0..9).map(|n| (n % 3, n / 3)) {
            draw(part(&to_x, &to_y, i, j), Some(part(&from_x, &from_y, i, j)));
        }
    }

    unsafe fn search(&self, skin: &Skin, e: &Element, view: &View) -> Result<()> {
        unsafe {
            let [x, y, w, h] = e.rect;
            let color = self.color(skin, e.color.as_deref(), 1.0)?;
            if view.text.is_empty() {
                let hint = self.layout(skin, e, &e.text, e.size, w, h, Align::Left)?;
                slant(e, &hint)?;
                self.text(&hint, x + 2.0, y, self.color(skin, e.dim.as_deref().or(e.color.as_deref()), 1.0)?)?;
            }
            let layout = self.layout(skin, e, view.text, e.size, 100_000.0, h, Align::Left)?;
            let left_of = |at: u32| -> Result<f32> {
                let (mut x, mut y) = (0.0, 0.0);
                let mut about = DWRITE_HIT_TEST_METRICS::default();
                layout.HitTestTextPosition(at, false, &mut x, &mut y, &mut about)?;
                Ok(x)
            };
            let cx = left_of(view.caret)?;
            let shift = (cx - w + 4.0).max(0.0);
            self.target.PushAxisAlignedClip(&area(e.rect), D2D1_ANTIALIAS_MODE_ALIASED);
            let tall = (e.size * 1.35).min(h);
            if view.marked.0 < view.marked.1 {
                let (from, to) = (left_of(view.marked.0)?, left_of(view.marked.1)?);
                let behind = self.color(skin, e.color.as_deref(), 0.28)?;
                self.target.FillRectangle(&area([x + from - shift, y + (h - tall) / 2.0, to - from, tall]), &behind);
            }
            if !view.text.is_empty() {
                self.text(&layout, x - shift, y, color.clone())?;
            }
            self.target.FillRectangle(&area([x + cx - shift, y + (h - tall) / 2.0, 1.5, tall]), &color);
            self.target.PopAxisAlignedClip();
            Ok(())
        }
    }

    /// Where in a text the mouse is, in UTF-16 units. `caret` is where it is now.
    pub fn text_at(&self, skin: &Skin, e: &Element, text: &str, caret: u32, mouse: f32) -> Result<u32> {
        unsafe {
            let [x, _, w, h] = e.rect;
            let layout = self.layout(skin, e, text, e.size, 100_000.0, h, Align::Left)?;
            let (mut cx, mut cy) = (0.0, 0.0);
            let mut about = DWRITE_HIT_TEST_METRICS::default();
            layout.HitTestTextPosition(caret, false, &mut cx, &mut cy, &mut about)?;
            let shift = (cx - w + 4.0).max(0.0);
            let (mut behind, mut inside) = (BOOL(0), BOOL(0));
            layout.HitTestPoint(mouse - x + shift, h / 2.0, &mut behind, &mut inside, &mut about)?;
            Ok(about.textPosition + if behind.as_bool() { about.length } else { 0 })
        }
    }

    unsafe fn list(&self, skin: &Skin, e: &Element, view: &View) -> Result<()> {
        unsafe {
            let [x, y, w, _] = e.rect;
            let normal = self.color(skin, e.color.as_deref(), 1.0)?;
            let chosen = self.color(skin, e.selected_color.as_deref().or(e.color.as_deref()), 1.0)?;
            let dim = self.color(skin, e.dim.as_deref().or(e.color.as_deref()), 1.0)?;
            let hot = e.hover_color.as_deref().map(|c| self.color(skin, Some(c), 1.0)).transpose()?;
            let mark = e.mark.as_deref().map(|m| self.color(skin, Some(m), 1.0)).transpose()?;
            let [before, after] = e.inset.unwrap_or([6.0, 8.0]);
            self.target.PushAxisAlignedClip(&area(e.rect), D2D1_ANTIALIAS_MODE_ALIASED);
            for (n, item) in view.items.iter().enumerate().skip(view.scroll).take(e.rows()) {
                let top = y + (n - view.scroll) as f32 * e.row;
                let row = [x, top, w, e.row];
                let selected = n == view.selected;
                let hovered = view.mouse.is_some_and(|(mx, my)| mx >= x && mx < x + w && my >= top && my < top + e.row);
                let fill = if selected { e.selected.as_ref() } else { e.hover.as_ref().filter(|_| hovered) };
                if let Some(f) = fill {
                    let brush = self.fill(skin, f, row, e.angle, 1.0)?;
                    let shape = D2D1_ROUNDED_RECT { rect: area(row), radiusX: e.radius, radiusY: e.radius };
                    self.target.FillRoundedRectangle(&shape, &brush);
                }
                let image = if selected { &e.selected_image } else { &e.hover_image };
                if let Some(bitmap) = self.picture(image.as_ref().filter(|_| selected || hovered)) {
                    self.image(skin, bitmap, row, e.slice, 1.0);
                }
                let hot = hot.as_ref().filter(|_| hovered && !selected);
                let color = if selected { &chosen } else { hot.unwrap_or(&normal) };
                let mut left = x + before + item.depth.min(6) as f32 * 16.0;
                if e.icon > 0.0 {
                    let at = [left, top + (e.row - e.icon) / 2.0, e.icon, e.icon];
                    match item.icon().map(|i| self.icons.get(&i)) {
                        Some(Some(Some(bitmap))) => self.target.DrawBitmap(
                            bitmap,
                            Some(&area(at)),
                            1.0,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        ),
                        // Still being read.
                        Some(None) => {}
                        _ => {
                            let font = Some("Segoe MDL2 Assets");
                            let symbol = self.layout_in(
                                font,
                                400,
                                item.symbol(),
                                e.icon * 0.7,
                                e.icon,
                                e.icon,
                                Align::Center,
                                false,
                            )?;
                            self.text(&symbol, at[0], at[1], color.clone())?;
                        }
                    }
                    left += e.icon + after;
                }
                let width = (x + w - left - 6.0).max(1.0);
                // Two lines where there is room, or else the second at the right.
                let two = e.row >= e.size * 2.5;
                let has_about = !item.about.is_empty();
                // Letters without smoothing would not be readable any smaller, so there the lines are alike.
                let line = (e.size * 1.22).round();
                let (small, title_top, title_line, about_top, about_line) = if is_sharp(skin, e) {
                    (e.size, e.row / 2.0 - line, line, e.row / 2.0, line)
                } else {
                    (e.size * 0.82, 2.0, e.row * 0.56, e.row * 0.52, e.row * 0.4)
                };
                let title_high = if two && has_about { title_line } else { e.row };
                let title_wide = if !two && has_about { width * 0.66 } else { width };
                let title = self.layout(skin, e, &item.title, e.size, title_wide, title_high, Align::Left)?;
                if let Some(mark) = mark.as_ref().filter(|_| !selected && hot.is_none()) {
                    for m in &item.marks {
                        let units = |text: &str| text.encode_utf16().count() as u32;
                        let range = DWRITE_TEXT_RANGE {
                            startPosition: units(&item.title[..m.start]),
                            length: units(&item.title[m.clone()]),
                        };
                        title.SetDrawingEffect(mark, range)?;
                    }
                }
                self.text(&title, left, top + if two && has_about { title_top } else { 0.0 }, color.clone())?;
                if has_about {
                    let brush = if selected { chosen.clone() } else { hot.unwrap_or(&dim).clone() };
                    if two {
                        let about = self.layout(skin, e, &item.about, small, width, about_line, Align::Left)?;
                        self.text(&about, left, top + about_top, brush)?;
                    } else {
                        let about = self.layout(skin, e, &item.about, small, width * 0.32, e.row, Align::Right)?;
                        self.text(&about, left + width * 0.68, top, brush)?;
                    }
                }
            }
            self.target.PopAxisAlignedClip();
            Ok(())
        }
    }

    unsafe fn visualizer(&self, skin: &Skin, e: &Element, view: &View) -> Result<()> {
        unsafe {
            let [x, y, w, h] = e.rect;
            let default = Fill::One("#ffffff".into());
            let brush = self.fill(skin, e.fill.as_ref().unwrap_or(&default), e.rect, e.angle, e.opacity)?;
            let peak = e.peak.as_deref().map(|p| self.color(skin, Some(p), e.opacity)).transpose()?;
            let bars = e.bars.clamp(1, BANDS);
            let step = w / bars as f32;
            let of = |levels: &[f32; BANDS], bar: usize| {
                let (first, last) = (bar * BANDS / bars, ((bar + 1) * BANDS / bars).max(bar * BANDS / bars + 1));
                levels[first..last].iter().copied().fold(0.0, f32::max)
            };
            for bar in 0..bars {
                let (left, wide) = (x + bar as f32 * step, (step - e.gap).max(1.0));
                let high = of(&view.levels, bar) * h;
                if e.block > 0.0 {
                    let blocks = (high / e.block).round() as usize;
                    for n in 0..blocks {
                        let bottom = y + h - n as f32 * e.block;
                        self.target.FillRectangle(&area([left, bottom - e.block + 1.0, wide, e.block - 1.0]), &brush);
                    }
                } else if high > 0.5 {
                    let round = e.radius.min(wide / 2.0);
                    let bar = D2D1_ROUNDED_RECT {
                        rect: area([left, y + h - high, wide, high]),
                        radiusX: round,
                        radiusY: round,
                    };
                    self.target.FillRoundedRectangle(&bar, &brush);
                }
                if let Some(peak) = &peak {
                    let top = of(&view.peaks, bar) * (h - 1.0);
                    if top > 1.0 {
                        self.target.FillRectangle(&area([left, y + h - top - 1.0, wide, 1.0]), peak);
                    }
                }
            }
            Ok(())
        }
    }

    fn color(&self, skin: &Skin, text: Option<&str>, opacity: f32) -> Result<ID2D1SolidColorBrush> {
        let c = text.and_then(|t| skin.color(t)).unwrap_or(Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 });
        unsafe { self.target.CreateSolidColorBrush(&D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a * opacity }, None) }
    }

    fn fill(&self, skin: &Skin, fill: &Fill, rect: [f32; 4], angle: f32, opacity: f32) -> Result<ID2D1Brush> {
        let colors = match fill {
            Fill::One(c) if let Some((a, b)) = c.split_once('/') => return self.checkers(skin, a, b, opacity),
            Fill::One(c) => return self.color(skin, Some(c), opacity)?.cast(),
            Fill::Many(colors) => colors,
        };
        let stops: Vec<D2D1_GRADIENT_STOP> = colors
            .iter()
            .filter_map(|c| skin.color(c))
            .enumerate()
            .map(|(i, c)| D2D1_GRADIENT_STOP {
                position: i as f32 / (colors.len() - 1).max(1) as f32,
                color: D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a * opacity },
            })
            .collect();
        let [x, y, w, h] = rect;
        let (sin, cos) = angle.to_radians().sin_cos();
        // Just long enough to reach the corners.
        let half = (w * cos.abs() + h * sin.abs()) / 2.0;
        let (mx, my) = (x + w / 2.0, y + h / 2.0);
        let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 { X: mx - cos * half, Y: my - sin * half },
            endPoint: Vector2 { X: mx + cos * half, Y: my + sin * half },
        };
        unsafe {
            let stops = self.target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            self.target.CreateLinearGradientBrush(&line, None, &stops)?.cast()
        }
    }

    /// Every other pixel of the screen in one of two colors.
    fn checkers(&self, skin: &Skin, a: &str, b: &str, opacity: f32) -> Result<ID2D1Brush> {
        let pixel = |c: &str| {
            let c = skin.color(c).unwrap_or(Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 });
            [c.b, c.g, c.r, 1.0].map(|v| (v * c.a * 255.0).round() as u8)
        };
        let (a, b) = (pixel(a), pixel(b));
        let bitmap = self.upload(&Picture { width: 2, height: 2, pixels: [a, b, b, a].concat() }, 1.0)?;
        let tiles = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_WRAP,
            extendModeY: D2D1_EXTEND_MODE_WRAP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
        };
        let size = 1.0 / self.scale;
        let place = D2D1_BRUSH_PROPERTIES { opacity, transform: Matrix3x2::scale(size, size) };
        unsafe { self.target.CreateBitmapBrush(&bitmap, Some(&tiles), Some(&place))?.cast() }
    }

    #[allow(clippy::too_many_arguments)]
    fn layout(
        &self,
        skin: &Skin,
        e: &Element,
        text: &str,
        size: f32,
        w: f32,
        h: f32,
        align: Align,
    ) -> Result<IDWriteTextLayout> {
        let font = e.font.as_deref().or(skin.font.as_deref());
        self.layout_in(font, e.weight, text, size, w, h, align, is_sharp(skin, e))
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_in(
        &self,
        font: Option<&str>,
        weight: i32,
        text: &str,
        size: f32,
        w: f32,
        h: f32,
        align: Align,
        sharp: bool,
    ) -> Result<IDWriteTextLayout> {
        // Without smoothing, letters are only good at sizes of whole pixels.
        let size = if sharp { (size * self.scale).round().max(1.0) / self.scale } else { size };
        unsafe {
            let font = font.unwrap_or("Segoe UI");
            let (family, own_weight, stretch) = match part_of_family(font) {
                Some(part) if !self.has_font(font) => part,
                _ => (font, None, DWRITE_FONT_STRETCH_NORMAL),
            };
            let format = self.dwrite.CreateTextFormat(
                &HSTRING::from(family),
                None,
                DWRITE_FONT_WEIGHT(own_weight.unwrap_or(weight).clamp(1, 999)),
                DWRITE_FONT_STYLE_NORMAL,
                stretch,
                size.clamp(1.0, 500.0),
                w!(""),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            let dots = self.dwrite.CreateEllipsisTrimmingSign(&format)?;
            let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
            format.SetTrimming(&trim, &dots)?;
            let text: Vec<u16> = text.encode_utf16().collect();
            let (w, h) = (w.max(1.0), h.max(1.0));
            if sharp {
                return self.dwrite.CreateGdiCompatibleTextLayout(&text, &format, w, h, self.scale, None, false);
            }
            self.dwrite.CreateTextLayout(&text, &format, w, h)
        }
    }

    pub fn has_font(&self, name: &str) -> bool {
        let (mut all, mut at, mut there) = (None, 0, windows::core::BOOL(0));
        unsafe {
            let _ = self.dwrite.GetSystemFontCollection(&mut all, false);
            let _ = all.map(|a| a.FindFamilyName(&HSTRING::from(name), &mut at, &mut there));
        }
        there.as_bool()
    }

    /// How wide a text is.
    pub fn measure(&self, skin: &Skin, e: &Element, text: &str) -> f32 {
        let mut size = DWRITE_TEXT_METRICS::default();
        let layout = self.layout(skin, e, text, e.size, 100_000.0, 100.0, Align::Left);
        let _ = layout.and_then(|l| unsafe { l.GetMetrics(&mut size) });
        size.width
    }

    fn text(&self, layout: &IDWriteTextLayout, x: f32, y: f32, brush: ID2D1SolidColorBrush) -> Result<()> {
        unsafe { self.target.DrawTextLayout(Vector2 { X: x, Y: y }, layout, &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP) };
        Ok(())
    }
}

impl Drop for Painter {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
        }
    }
}

fn slant(e: &Element, text: &IDWriteTextLayout) -> Result<()> {
    let style = if e.italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL };
    unsafe { text.SetFontStyle(style, DWRITE_TEXT_RANGE { startPosition: 0, length: u32::MAX }) }
}

/// What stands for something, if a text has it.
fn put(text: &str, name: &str, what: impl Fn() -> String) -> String {
    if text.contains(name) { what() } else { String::new() }
}

/// As Windows is set to show it, like "10/26/2009".
fn local_date() -> String {
    let mut text = [0u16; 80];
    let n = unsafe { GetDateFormatEx(None, DATE_SHORTDATE, None, None, Some(&mut text), None) };
    String::from_utf16_lossy(&text[..(n - 1).max(0) as usize])
}

fn pixel_format() -> D2D1_PIXEL_FORMAT {
    D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }
}

/// Symbols are smooth unless they are told not to, as they are not made for less.
fn is_sharp(skin: &Skin, e: &Element) -> bool {
    e.sharp.unwrap_or(skin.sharp && e.font.as_deref() != Some("Segoe MDL2 Assets"))
}

/// How far, in which color, and how much of that is seen.
fn progress((far, kind): (f32, u32)) -> (f32, &'static str, f32) {
    // Failed, paused, or on its way.
    let color = match kind {
        4 => "#c03030",
        8 => "#d0a020",
        _ => "#3c9a50",
    };
    if kind == 1 { (1.0, color, 0.45) } else { (far.clamp(0.0, 1.0), color, 1.0) }
}

/// How wide the edge of another window behind a button is, and those of all.
const EDGE: f32 = 4.0;

fn behind(count: usize) -> f32 {
    (count.clamp(1, 3) - 1) as f32 * EDGE
}

/// Also if they only touch, as lines are drawn on the edge.
fn meet(a: [f32; 4], b: [f32; 4]) -> bool {
    (0..2).all(|i| a[i] <= b[i] + b[i + 2] && b[i] <= a[i] + a[i + 2])
}

/// Around everything that shows how busy the computer is, which changes every second.
pub fn busy_part(elements: &[Element]) -> Option<[f32; 4]> {
    let busy = |e: &&Element| e.kind == Kind::Meter || ["{cpu}", "{memory}"].iter().any(|t| e.text.contains(t));
    let around = |a: [f32; 4], b: [f32; 4]| {
        let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
        [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
    };
    elements.iter().filter(busy).map(|e| e.rect).reduce(around)
}

fn area([x, y, w, h]: [f32; 4]) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

/// Of all pictures of a skin together, which is 256 MB.
pub const MOST_PIXELS: u32 = 1 << 26;

/// Only from the folder of the skin itself.
fn read_png(skin: &Skin, name: &str, room: u32) -> Option<Picture> {
    let mut picture = decode_png(&skin.file(name)?, room)?;
    skin.tweak.tint_pixels(&mut picture.pixels);
    Some(picture)
}

/// Pixels as they are painted, into a PNG file.
pub fn encode_png(pixels: &[u8], width: u32, height: u32, out: impl std::io::Write) -> std::io::Result<()> {
    let straight = |p: &[u8]| {
        let a = p[3] as u32;
        let c = |v: u8| (v as u32 * 255).checked_div(a).unwrap_or(0).min(255) as u8;
        [c(p[2]), c(p[1]), c(p[0]), p[3]]
    };
    let pixels: Vec<u8> = pixels.chunks_exact(4).flat_map(straight).collect();
    let mut png = png::Encoder::new(out, width, height);
    png.set_color(png::ColorType::Rgba);
    Ok(png.write_header()?.write_image_data(&pixels)?)
}

/// Unless it has more pixels than there is room for.
pub fn decode_png(file: &[u8], room: u32) -> Option<Picture> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(file));
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    reader.info().width.checked_mul(reader.info().height).filter(|&p| p <= room)?;
    let mut data = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut data).ok()?;
    let data = &data[..info.buffer_size()];
    let one = |r: u8, g: u8, b: u8, a: u8| [b, g, r].map(|c| (c as u16 * a as u16 / 255) as u8).into_iter().chain([a]);
    let pixels = match info.color_type {
        png::ColorType::Rgba => data.chunks_exact(4).flat_map(|p| one(p[0], p[1], p[2], p[3])).collect(),
        png::ColorType::GrayscaleAlpha => data.chunks_exact(2).flat_map(|p| one(p[0], p[0], p[0], p[1])).collect(),
        _ => return None,
    };
    Some(Picture { width: info.width, height: info.height, pixels })
}

/// Windows lists "Segoe UI Black" as "Segoe UI" with a weight, and "Bahnschrift Condensed" with a width.
fn part_of_family(font: &str) -> Option<(&str, Option<i32>, DWRITE_FONT_STRETCH)> {
    let (family, last) = font.rsplit_once(' ')?;
    let weight = match last.to_ascii_lowercase().as_str() {
        "light" => 300,
        "semilight" => 350,
        "medium" => 500,
        "semibold" => 600,
        "black" => 900,
        "condensed" => return Some((family, None, DWRITE_FONT_STRETCH_CONDENSED)),
        "semicondensed" => return Some((family, None, DWRITE_FONT_STRETCH_SEMI_CONDENSED)),
        _ => return None,
    };
    Some((family, Some(weight), DWRITE_FONT_STRETCH_NORMAL))
}

#[cfg(test)]
mod tests {
    #[test]
    fn clocks_go_as_somebody_wants() {
        let clock = |hour, twelve, second| super::Now { hour, minute: 5, twelve, second, ..Default::default() };
        let now = |hour, twelve, second| clock(hour, Some(twelve), second).time();
        assert_eq!(clock(17, None, None).time(), "17:05");
        // However that is written here.
        let [short, long] = [None, Some(9)].map(|s| clock(17, None, s).local());
        assert!(short.contains("05") && !short.contains("09") && long.contains("09"), "{short} {long}");
        assert_eq!(clock(17, Some(true), None).local(), "5:05 PM");
        assert_eq!([now(0, false, None), now(17, false, Some(3))], ["00:05", "17:05:03"]);
        assert_eq!(
            [now(0, true, None), now(12, true, None), now(23, true, Some(9))],
            ["12:05 AM", "12:05 PM", "11:05:09 PM"]
        );
    }

    use super::*;

    #[test]
    fn fonts_are_found_by_the_names_people_know() {
        let painter = Painter::new().unwrap();
        for font in ["Segoe UI Black", "Segoe UI Light", "Segoe UI Semibold"] {
            let family = part_of_family(font).unwrap().0;
            assert!(painter.has_font(font) || painter.has_font(family), "{font}");
        }
        assert!(part_of_family("Segoe UI").is_none() && part_of_family("Impact").is_none());
    }

    #[test]
    fn a_part_looks_as_if_all_was_painted() {
        for id in crate::skin::all() {
            let skin = crate::skin::load(&id).unwrap();
            let Some(panel) = &skin.panel else { continue };
            for scale in [1.0, 1.25] {
                let elements = panel.laid_out(1600.0, false);
                let paint = |p: &mut Painter, all: &[f32], part| {
                    let view = View { busy: all, memory: all[0], ..Default::default() };
                    p.paint_part(&skin, &elements, &view, scale, part).unwrap();
                };
                let (before, after) = ([0.2, 0.9, 0.4], [0.9, 0.4, 0.7]);
                let [mut whole, mut partly] = [(); 2].map(|_| {
                    let mut p = Painter::new().unwrap();
                    p.resize((1600.0 * scale) as i32, (panel.size[1] * scale) as i32).unwrap();
                    p
                });
                paint(&mut whole, &after, None);
                paint(&mut partly, &before, None);
                let part = busy_part(&elements);
                assert_eq!(part.is_some(), whole.pixels() != partly.pixels(), "{id}");
                if part.is_some() {
                    paint(&mut partly, &after, part);
                    // Gradients may be rounded differently.
                    let mut both = whole.pixels().iter().zip(partly.pixels());
                    assert!(both.all(|(a, b)| a.abs_diff(*b) <= 1), "{id} at {scale}");
                }
            }
        }
    }

    #[test]
    fn lights_up_slowly() {
        let skin = crate::skin::load("win7").unwrap();
        let button = skin.elements.iter().find(|e| e.action == "open:documents").unwrap();
        let mouse = Some((button.rect[0] + 5.0, button.rect[1] + 5.0));
        let mut p = Painter::new().unwrap();
        p.resize(skin.size[0] as i32, skin.size[1] as i32).unwrap();
        let mut paint = |mouse, part| {
            let view = View { mouse, place: mouse.map(|_| "documents"), ..Default::default() };
            p.paint_part(&skin, &skin.elements, &view, 1.0, part).unwrap();
            (p.pixels().to_vec(), p.fades())
        };
        let (dark, fades) = paint(None, None);
        assert!(!fades);
        assert!(paint(mouse, None).1);
        std::thread::sleep(std::time::Duration::from_millis(20));
        let (half, fades) = paint(mouse, None);
        assert!(fades && half != dark);
        // Something else being painted does not end it.
        assert!(paint(mouse, Some([0.0, 0.0, 1.0, 1.0])).1);
        let mut last = half.clone();
        for on in [mouse, None] {
            let done = (0..40).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(20));
                let (pixels, fades) = paint(on, None);
                last = pixels;
                !fades
            });
            assert!(done && last != half);
        }
        assert!(last == dark);
    }

    #[test]
    fn knows_the_color_of_icons() {
        let of = |colors: &[([u8; 4], usize)]| {
            let pixels: Vec<u8> = colors.iter().flat_map(|(c, n)| c.repeat(*n)).collect();
            tint(&Picture { width: (pixels.len() / 4) as u32, height: 1, pixels })
        };
        // Blue, green, red and how solid. Mostly white, with an orange that counts.
        let [r, g, b] = of(&[([255, 255, 255, 255], 70), ([0, 128, 255, 255], 20), ([200, 0, 0, 255], 5)]);
        assert!(r > 0.9 && (0.4..0.6).contains(&g) && b < 0.1);
        assert_eq!(of(&[([90, 90, 90, 255], 50)]), [0.85; 3]);
        assert_eq!(of(&[([0, 0, 0, 0], 50)]), [0.85; 3]);
    }
}
