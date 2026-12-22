//! Skins: a folder with a `skin.toml` and its pictures. A skin is a list of elements, drawn in
//! order; whatever they leave transparent is not part of the window. See SKINS.md.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;

use crate::shape::Shape;
use crate::side::Side;
use crate::tweak::Tweak;

pub const DEFAULT: &str = "cde";
/// The image that is the icon of the place under the mouse.
pub const PLACE: &str = "{place}";

/// Skins that are always there, even without a skins folder.
/// The name of a file and what is in it.
type File = (&'static str, &'static [u8]);
// All that is in the folder skins, as `BUILT_IN: &[(&str, &str, &[File])]`: the id, the text and the pictures.
include!(concat!(env!("OUT_DIR"), "/skins.rs"));

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Fill {
    /// "#fff/#ccc" is a checkerboard of two colors.
    One(String),
    /// A gradient, evenly spread along `angle`.
    Many(Vec<String>),
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A rectangle, or any shape with `points`.
    Shape,
    Image,
    Text,
    Button,
    /// What is typed.
    Search,
    /// The results.
    List,
    /// The spectrum of what the computer plays.
    Visualizer,
    /// With hands.
    Clock,
    /// In the panel: what is pinned to the taskbar.
    Pinned,
    /// In the panel: the open windows.
    Windows,
    /// In the panel: the icons of running programs, in as many rows as fit.
    Tray,
    /// In the panel: how busy the computer was lately, and a line for its memory.
    Meter,
}

/// Of what is only in a panel at times.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub enum When {
    /// While something plays, or is paused.
    #[serde(rename = "media")]
    Media,
    #[serde(rename = "no media")]
    NoMedia,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    #[serde(rename = "type")]
    pub kind: Kind,
    /// x, y, width, height
    pub rect: [f32; 4],
    pub when: Option<When>,
    /// Its x counts from the middle of a bar.
    #[serde(default)]
    pub middle: bool,
    pub fill: Option<Fill>,
    pub hover: Option<Fill>,
    /// Of gradients, in degrees. 90 is top to bottom.
    #[serde(default = "down")]
    pub angle: f32,
    pub stroke: Option<String>,
    #[serde(default = "one")]
    pub stroke_width: f32,
    #[serde(default)]
    pub radius: f32,
    /// Light and dark edge.
    pub bevel: Option<[String; 2]>,
    #[serde(default = "one")]
    pub bevel_width: f32,
    /// Decoration that stays where it is when a part beside it is hidden.
    #[serde(default)]
    pub stays: bool,
    /// A second one inside of it.
    pub inner_bevel: Option<[String; 2]>,
    /// The bevels of what can be clicked are only there under the mouse, or while it is on.
    #[serde(default)]
    pub flat: bool,
    /// Corners of a polygon, relative to the rect.
    #[serde(default)]
    pub points: Vec<[f32; 2]>,
    /// Rounds the corners of the polygon into a blob.
    #[serde(default)]
    pub smooth: bool,
    pub image: Option<String>,
    /// In place of `image`: under the mouse, while it is held down or chosen, and for a window that
    /// wants attention.
    pub hover_image: Option<String>,
    pub selected_image: Option<String>,
    pub mark_image: Option<String>,
    /// Left, top, right and bottom edges of the image that are not stretched.
    pub slice: Option<[f32; 4]>,
    #[serde(default = "one")]
    pub opacity: f32,

    #[serde(default)]
    pub text: String,
    pub font: Option<String>,
    #[serde(default = "text_size")]
    pub size: f32,
    #[serde(default = "weight")]
    pub weight: i32,
    /// Of a search box, only its hint.
    #[serde(default)]
    pub italic: bool,
    pub color: Option<String>,
    #[serde(default)]
    pub align: Align,
    /// Without smoothing, instead of what the skin says.
    pub sharp: Option<bool>,
    /// Left and right of a text. In rows, left of the icon and between it and the text.
    pub inset: Option<[f32; 2]>,
    /// See `Click` for what there is.
    #[serde(default)]
    pub action: String,

    #[serde(default = "row")]
    pub row: f32,
    #[serde(default = "icon")]
    pub icon: f32,
    /// Both while all programs are listed.
    pub all_row: Option<f32>,
    pub all_icon: Option<f32>,
    /// Both at other times.
    #[serde(skip)]
    pub own_rows: Option<[f32; 2]>,
    /// White icons of the tray are painted dark, for one on something light.
    #[serde(default)]
    pub dark_icons: bool,
    /// What is pinned, or the tray, is as wide as its icons. See `side::pack`.
    #[serde(default)]
    pub snug: bool,
    /// What is pinned and its windows are one button, as in Windows 7. See `panel::joined`.
    #[serde(default)]
    pub joined: bool,
    /// Buttons of windows light up in the color of their icon, where the mouse is.
    #[serde(default)]
    pub glow: bool,
    /// Of what opens over the taskbar: what is behind it is seen through it, and blurred.
    #[serde(default)]
    pub blur: bool,
    /// Makes room while the icon of a place is shown, which an image "{place}" does.
    #[serde(default)]
    pub yields: bool,
    pub selected: Option<Fill>,
    pub selected_color: Option<String>,
    /// Of the title of the active window.
    pub selected_weight: Option<i32>,
    /// Of the text under the mouse.
    pub hover_color: Option<String>,
    /// Of the second line, and of the hint in the search box.
    pub dim: Option<String>,
    /// Of the letters that match, and behind a window that wants attention.
    pub mark: Option<String>,
    /// Of the title of such a window.
    pub mark_color: Option<String>,

    #[serde(default = "bars")]
    pub bars: usize,
    #[serde(default = "gap")]
    pub gap: f32,
    /// Height of the blocks bars are made of. 0 for solid bars.
    #[serde(default)]
    pub block: f32,
    pub peak: Option<String>,
    /// What is in it goes from the top down.
    #[serde(skip)]
    pub column: bool,
    /// Nothing of it is seen outside of this.
    #[serde(skip)]
    pub clip: Option<[f32; 4]>,
}

fn down() -> f32 {
    90.0
}
fn one() -> f32 {
    1.0
}
fn text_size() -> f32 {
    13.0
}
fn weight() -> i32 {
    400
}
fn row() -> f32 {
    40.0
}
fn icon() -> f32 {
    24.0
}
fn bars() -> usize {
    24
}
fn gap() -> f32 {
    1.0
}

/// In any direction. Far more than any screen, but still something that can be drawn.
const FAR: f32 = 10_000.0;
/// Elements, and corners of one.
const MOST: usize = 500;

impl Element {
    /// A skin may come from anybody, and must not keep the computer busy for ever.
    fn check(&self) -> Result<(), String> {
        let far = -FAR..=FAR;
        let numbers = [
            ("angle", self.angle, -3600.0..=3600.0),
            ("stroke_width", self.stroke_width, 0.0..=1000.0),
            ("radius", self.radius, 0.0..=FAR),
            ("bevel_width", self.bevel_width, 0.0..=100.0),
            ("opacity", self.opacity, 0.0..=1.0),
            ("size", self.size, 1.0..=1000.0),
            ("weight", self.weight as f32, 1.0..=999.0),
            ("selected_weight", self.selected_weight.unwrap_or(400) as f32, 1.0..=999.0),
            ("row", self.row, 1.0..=1000.0),
            ("icon", self.icon, 0.0..=1000.0),
            ("gap", self.gap, 0.0..=1000.0),
            ("block", if self.block == 0.0 { 1.0 } else { self.block }, 1.0..=1000.0),
        ];
        if let Some((name, _, range)) = numbers.iter().find(|(_, v, range)| !range.contains(v)) {
            return Err(format!("{name} has to be between {} and {}", range.start(), range.end()));
        }
        let places = self.rect.iter().chain(self.points.as_flattened()).chain(self.slice.iter().flatten());
        let places = places.chain(self.inset.iter().flatten());
        if !places.into_iter().all(|v| far.contains(v)) {
            return Err("something is too far away, or too large".into());
        }
        let colors = [&self.fill, &self.hover, &self.selected].into_iter().flatten();
        let most = colors.map(|f| if let Fill::Many(c) = f { c.len() } else { 1 }).max().unwrap_or(0);
        if self.points.len().max(most) > MOST || self.text.len() > FAR as usize {
            return Err("an element has too many points, colors or letters".into());
        }
        Ok(())
    }

    /// The names of all its pictures.
    pub fn images(&self) -> impl Iterator<Item = &String> {
        [&self.image, &self.hover_image, &self.selected_image, &self.mark_image].into_iter().flatten()
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        let [l, t, w, h] = self.rect;
        x >= l && x < l + w && y >= t && y < t + h
    }

    /// Rows of a list that are on screen at once.
    pub fn rows(&self) -> usize {
        (self.rect[3] / self.row.max(8.0)).floor().max(1.0) as usize
    }
}

/// Takes the place of the taskbar, at an edge of each screen.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Panel {
    /// A width of 0 is that of the screen.
    pub size: [f32; 2],
    /// How much of its height is over the windows, for a start button that stands out.
    #[serde(default)]
    pub over: f32,
    /// What is behind it is blurred.
    #[serde(default)]
    pub blur: bool,
    #[serde(rename = "element", default)]
    pub elements: Vec<Element>,
    /// How tips, previews and the drawer look.
    pub popup: Element,
    /// How tips look, if not like the rest of what opens.
    pub tip: Option<Element>,
    /// The same for previews of windows. Its `hover_image` goes behind the one under the mouse, its
    /// `mark_image` is what closes that, and its `selected_image` the same with the mouse on it.
    pub previews: Option<Element>,
    /// The same for jump lists. `selected` is behind the lower part, `selected_color` is that of headings, and
    /// `hover_image` goes behind the row under the mouse.
    pub jumps: Option<Element>,
    /// How it looks at the left and the right.
    pub side: Option<Side>,
    /// Nothing in the pictures behind it belongs to one of its parts, so that those can move.
    #[serde(default)]
    pub loose: bool,
}

impl Panel {
    /// All that is drawn at some time.
    fn all(&self) -> impl Iterator<Item = &Element> + Clone {
        self.elements
            .iter()
            .chain([&self.popup])
            .chain(&self.tip)
            .chain(&self.previews)
            .chain(&self.jumps)
            .chain(self.side.iter().flat_map(|s| &s.elements))
    }

    /// The elements for a panel of a width. An x below 0 counts from the right, and a width of 0
    /// or less ends that far from it.
    pub fn laid_out(&self, width: f32, media: bool) -> Vec<Element> {
        let now = if media { When::Media } else { When::NoMedia };
        let mut out: Vec<Element> = self.elements.iter().filter(|e| e.when.is_none_or(|w| w == now)).cloned().collect();
        for e in &mut out {
            let [x, _, w, _] = &mut e.rect;
            if e.middle {
                *x += width / 2.0;
            } else if *x < 0.0 {
                *x += width;
            }
            if *w <= 0.0 {
                *w = (width - *x + *w).max(0.0);
            }
        }
        out
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skin {
    pub name: String,
    /// Only for whoever reads the file.
    #[serde(default, rename = "author")]
    pub _author: String,
    /// Of the menu. A bar has none.
    #[serde(default)]
    pub size: [f32; 2],
    /// Hard edges instead of smooth ones, for pixel art.
    #[serde(default)]
    pub pixels: bool,
    /// Letters without smoothing, as they were on old screens.
    #[serde(default)]
    pub sharp: bool,
    /// What is behind the menu is blurred.
    #[serde(default)]
    pub blur: bool,
    /// How many seconds it takes until what is under the mouse is lit up, and until that is gone again.
    /// Then a `hover_image` goes over the `image`, not in place of it.
    #[serde(default)]
    pub fade: [f32; 2],
    /// How far the menu stays away from the side of the screen, and from the panel.
    pub gap: Option<[f32; 2]>,
    pub font: Option<String>,
    /// Used as "$name" wherever a color goes.
    #[serde(default)]
    pub colors: HashMap<String, String>,
    #[serde(rename = "element", default)]
    pub elements: Vec<Element>,
    /// Without one, the taskbar is left as it is.
    pub panel: Option<Panel>,
    /// Its folder, for pictures. `None` for a built-in one.
    #[serde(skip)]
    folder: Option<PathBuf>,
    #[serde(skip)]
    files: &'static [File],
    /// Of its pictures. Its text has all changes in it already.
    #[serde(skip)]
    pub tweak: Tweak,
}

impl Skin {
    pub fn parse(text: &str) -> Result<Self, String> {
        let skin: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        for wanted in [Kind::Search, Kind::List] {
            if !skin.elements.iter().any(|e| e.kind == wanted) {
                return Err(format!("there is no element of type {wanted:?}").to_lowercase());
            }
        }
        skin.check()
    }

    /// Only a panel, for the top of the screen.
    pub fn parse_bar(text: &str) -> Result<Self, String> {
        let skin: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        if skin.panel.is_none() || !skin.elements.is_empty() {
            return Err("a bar needs a [panel], and has no elements beside it".into());
        }
        Self { size: [100.0; 2], ..skin }.check()
    }

    fn check(self) -> Result<Self, String> {
        let skin = self;
        if !skin.size.iter().all(|s| (50.0..=4000.0).contains(s)) {
            return Err("size has to be between 50 and 4000".into());
        }
        if !skin.gap.iter().flatten().all(|g| (-400.0..=400.0).contains(g)) {
            return Err("gap has to be between -400 and 400".into());
        }
        if !skin.fade.iter().all(|f| (0.0..=2.0).contains(f)) {
            return Err("fade has to be between 0 and 2 seconds".into());
        }
        if skin.panel.as_ref().is_some_and(|p| !(16.0..=400.0).contains(&p.size[1])) {
            return Err("a panel has to be between 16 and 400 high".into());
        }
        if skin.panel.as_ref().is_some_and(|p| !(0.0..=FAR).contains(&p.size[0])) {
            return Err("this panel is too wide".into());
        }
        if skin.panel.as_ref().is_some_and(|p| !(0.0..=p.size[1] / 2.0).contains(&p.over)) {
            return Err("at most half of a panel can be over the windows".into());
        }
        if let Some(side) = skin.panel.as_ref().and_then(|p| p.side.as_ref()) {
            if !(40.0..=400.0).contains(&side.width) {
                return Err("a panel at the side has to be between 40 and 400 wide".into());
            }
            if !side.margin.iter().all(|m| (0.0..=side.width / 4.0).contains(m)) {
                return Err("the margin of a panel at the side is a quarter of its width at most".into());
            }
        }
        let panel = skin.panel.iter().flat_map(Panel::all);
        if skin.elements.iter().chain(panel.clone()).count() > MOST {
            return Err(format!("there are more than {MOST} elements"));
        }
        for e in skin.elements.iter().chain(panel) {
            e.check()?;
            let fills = [&e.fill, &e.hover, &e.selected].into_iter().flatten();
            let of_fills = fills.flat_map(|f| match f {
                Fill::One(c) => c.split('/').take(2).collect::<Vec<_>>(),
                Fill::Many(c) => c.iter().map(|c| &**c).collect(),
            });
            let colors = [&e.color, &e.selected_color, &e.hover_color, &e.mark_color];
            let single = [&e.stroke, &e.dim, &e.mark, &e.peak].into_iter().chain(colors).flatten();
            let bevels = e.bevel.iter().chain(&e.inner_bevel).flatten();
            for c in of_fills.chain(single.chain(bevels).map(|c| &**c)) {
                skin.color(c).ok_or_else(|| format!("{c:?} is not a color"))?;
            }
            if matches!(&e.fill, Some(Fill::Many(c)) if c.len() < 2) {
                return Err("a gradient needs two colors or more".into());
            }
        }
        Ok(skin)
    }

    /// "#rgb", "#rrggbb", "#rrggbbaa" or "$name".
    pub fn color(&self, text: &str) -> Option<Color> {
        let text = match text.strip_prefix('$') {
            Some(name) => self.colors.get(name)?,
            None => text,
        };
        let [r, g, b, a] = crate::tweak::rgba(text)?.map(|v| v as f32 / 255.0);
        Some(Color { r, g, b, a })
    }

    /// What is in one of its files.
    pub fn file(&self, name: &str) -> Option<Cow<'static, [u8]>> {
        if name.contains("..") || name.contains(':') || name.starts_with(['/', '\\']) {
            return None;
        }
        match &self.folder {
            Some(folder) => std::fs::read(folder.join(name)).ok().map(Cow::Owned),
            None => self.files.iter().find(|f| f.0 == name).map(|f| Cow::Borrowed(f.1)),
        }
    }

    pub fn list(&self) -> &Element {
        self.elements.iter().find(|e| e.kind == Kind::List).expect("checked when it was read")
    }

    /// Rows for the list of all programs, or as they were.
    pub fn list_all(&mut self, on: bool) {
        for e in self.elements.iter_mut().filter(|e| e.kind == Kind::List) {
            let [row, icon] = *e.own_rows.get_or_insert([e.row, e.icon]);
            (e.row, e.icon) = if on { (e.all_row.unwrap_or(row), e.all_icon.unwrap_or(icon)) } else { (row, icon) };
        }
    }

    /// The places the menu has buttons for, if it shows their icons.
    pub fn places(&self) -> impl Iterator<Item = &str> {
        let shows = self.elements.iter().any(|e| e.image.as_deref() == Some(PLACE));
        self.elements.iter().filter(move |_| shows).filter_map(|e| e.action.strip_prefix("open:"))
    }

    /// Whether it is only for the top of the screen.
    pub fn is_bar(&self) -> bool {
        self.elements.is_empty()
    }

    pub fn has_visualizer(&self) -> bool {
        self.elements.iter().any(|e| e.kind == Kind::Visualizer)
    }
}

/// Where skins or bars are, and what is in the program.
struct Shelf {
    folder: &'static str,
    file: &'static str,
    built_in: &'static [(&'static str, &'static str, &'static [File])],
}

const SKINS: Shelf = Shelf { folder: "skins", file: "skin.toml", built_in: BUILT_IN };
const BARS: Shelf = Shelf { folder: "bars", file: "bar.toml", built_in: BUILT_IN_BARS };

type Source = (Cow<'static, str>, Option<PathBuf>, &'static [File]);

impl Shelf {
    /// The first folder with a name wins.
    fn folders(&self) -> Vec<PathBuf> {
        let mut out = vec![crate::home().join(self.folder)];
        if let Ok(exe) = std::env::current_exe() {
            out.extend(exe.ancestors().skip(1).take(3).map(|a| a.join(self.folder)));
        }
        out
    }

    /// The ids of all, in order.
    fn all(&self) -> Vec<String> {
        let mut out: Vec<String> = self.built_in.iter().map(|b| b.0.to_string()).collect();
        for entry in self.folders().iter().filter_map(|f| f.read_dir().ok()).flatten().flatten() {
            if entry.path().join(self.file).is_file() {
                out.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// The ids of all with their names.
    fn named(&self) -> Vec<(String, String)> {
        let name = |id: &str| {
            let text = self.source(id).ok()?.0;
            let line = text.lines().find(|l| l.split_once('=').is_some_and(|l| l.0.trim() == "name"))?;
            toml::from_str::<toml::Table>(line).ok()?.get("name")?.as_str().map(str::to_string)
        };
        let all = self.all().into_iter();
        all.map(|id| (name(&id).unwrap_or_else(|| id.clone()), id)).map(|(name, id)| (id, name)).collect()
    }

    fn source(&self, id: &str) -> Result<Source, String> {
        // An id is the name of a folder and nothing more.
        if id.contains(['/', '\\', ':']) || id.contains("..") {
            return Err(format!("{id:?} is not a skin"));
        }
        if let Some(folder) = self.folders().iter().map(|f| f.join(id)).find(|f| f.join(self.file).is_file()) {
            let text = std::fs::read_to_string(folder.join(self.file)).map_err(|e| e.to_string())?;
            return Ok((text.into(), Some(folder), &[]));
        }
        let built_in = self.built_in.iter().find(|b| b.0 == id).ok_or_else(|| format!("there is no skin {id:?}"))?;
        Ok((built_in.1.into(), None, built_in.2))
    }

    fn version(&self, id: &str) -> Option<(PathBuf, SystemTime)> {
        let folder = self.folders().into_iter().map(|f| f.join(id)).find(|f| f.join(self.file).is_file())?;
        let time = changed(&folder)?;
        Some((folder, time))
    }
}

/// The ids of all skins, in order.
pub fn all() -> Vec<String> {
    SKINS.all()
}

/// All bars for the top of the screen, with their names.
pub fn top_bars() -> Vec<(String, String)> {
    BARS.named()
}

/// A bar, or the taskbar of a skin in its place.
pub fn load_bar(id: &str, tweak: &Tweak) -> Result<Skin, String> {
    let (skin, (_, folder, files)) = match BARS.source(id) {
        Ok(source) => (Skin::parse_bar(&tweak.write_into(&source.0))?, source),
        Err(e) => {
            let source = SKINS.source(id)?;
            let skin = Skin::parse(&tweak.write_into(&source.0))?;
            (Some(skin).filter(|s| s.panel.is_some()).ok_or(e)?, source)
        }
    };
    Ok(Skin { folder, files, tweak: tweak.clone(), ..skin })
}

/// What is in the file of a bar.
pub fn bar_text(id: &str) -> Result<String, String> {
    BARS.source(id).or_else(|_| SKINS.source(id)).map(|s| s.0.into_owned())
}

/// See `version`.
pub fn bar_version(id: &str) -> Option<(PathBuf, SystemTime)> {
    BARS.version(id).or_else(|| SKINS.version(id))
}

pub fn load(id: &str) -> Result<Skin, String> {
    load_as(id, &Tweak::default(), &Shape::default())
}

/// With what somebody changed about it, and the taskbar as they want it.
pub fn load_as(id: &str, tweak: &Tweak, shape: &Shape) -> Result<Skin, String> {
    let (text, folder, files) = SKINS.source(id)?;
    let mut skin = Skin::parse(&tweak.write_into(&text))?;
    (skin.folder, skin.files, skin.tweak) = (folder, files, tweak.clone());
    if let Some(panel) = &mut skin.panel {
        shape.apply(panel);
    }
    Ok(skin)
}

/// The ids of all skins with their names.
pub fn named() -> Vec<(String, String)> {
    SKINS.named()
}

/// What is in the file of a skin.
pub fn text_of(id: &str) -> Result<String, String> {
    SKINS.source(id).map(|s| s.0.into_owned())
}

pub fn load_from(folder: &Path) -> Result<Skin, String> {
    let text = std::fs::read_to_string(folder.join("skin.toml")).map_err(|e| e.to_string())?;
    Skin::parse(&text).map(|s| Skin { folder: Some(folder.into()), ..s })
}

pub fn is_built_in(id: &str) -> bool {
    BUILT_IN.iter().any(|b| b.0 == id)
}

/// The text of a skin and the pictures it uses, by their names, with all changes in them.
pub fn files_of(id: &str, tweak: &Tweak) -> Result<Vec<(String, Vec<u8>)>, String> {
    let skin = load(id)?;
    let text = tweak.write_into(&text_of(id)?).into_bytes();
    let panel = skin.panel.iter().flat_map(Panel::all);
    let mut names: Vec<&String> = skin.elements.iter().chain(panel).flat_map(Element::images).collect();
    names.sort();
    names.dedup();
    let pictures = names.into_iter().filter_map(|n| Some((n.clone(), tinted(&skin.file(n)?, tweak))));
    Ok([("skin.toml".to_string(), text)].into_iter().chain(pictures).collect())
}

/// A PNG file in other colors.
fn tinted(file: &[u8], tweak: &Tweak) -> Vec<u8> {
    let new = || {
        let mut p = crate::paint::decode_png(file, crate::paint::MOST_PIXELS)?;
        tweak.tint_pixels(&mut p.pixels);
        let mut out = Vec::new();
        crate::paint::encode_png(&p.pixels, p.width, p.height, &mut out).ok()?;
        Some(out)
    };
    if tweak.is_none() { None } else { new() }.unwrap_or_else(|| file.to_vec())
}

#[cfg(test)]
pub fn built_in_ids() -> impl Iterator<Item = &'static str> {
    BUILT_IN.iter().map(|b| b.0)
}

#[cfg(test)]
pub fn built_in() -> Vec<Skin> {
    let parse = |b: &(&str, &str, &'static [File])| Skin { files: b.2, ..Skin::parse(b.1).expect(b.0) };
    BUILT_IN.iter().map(parse).collect()
}

/// The folder a skin is read from, and when anything in it was changed last. `None` for a
/// built-in one that nobody made their own version of.
pub fn version(id: &str) -> Option<(PathBuf, SystemTime)> {
    SKINS.version(id)
}

fn changed(folder: &Path) -> Option<SystemTime> {
    folder.read_dir().ok()?.flatten().filter_map(|f| f.metadata().ok()?.modified().ok()).max()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::side::Edge;

    #[test]
    fn built_in_skins_are_fine() {
        for (id, text, _) in BUILT_IN {
            if let Err(e) = Skin::parse(text) {
                panic!("{id}: {e}");
            }
        }
    }

    #[test]
    fn built_in_bars_are_fine() {
        for (id, text, _) in BUILT_IN_BARS {
            let bar = Skin::parse_bar(text).unwrap_or_else(|e| panic!("{id}: {e}"));
            let panel = bar.panel.as_ref().unwrap();
            assert!(bar.is_bar() && Skin::parse(text).is_err(), "{id}");
            for (wide, media) in [(1280.0, false), (1280.0, true), (3840.0, true)] {
                let all = panel.laid_out(wide, media);
                for a in ["menu", "drawer", "calendar", "tray"] {
                    assert!(all.iter().any(|e| e.action == a || a == "tray" && e.kind == Kind::Tray), "{id}: {a}");
                }
                // What can be clicked is inside, and not over something else.
                let live: Vec<_> = all.iter().filter(|e| !e.action.is_empty() || e.kind == Kind::Tray).collect();
                for (i, e) in live.iter().enumerate() {
                    let [x, y, w, h] = e.rect;
                    assert!(x >= 0.0 && x + w <= wide && y >= 0.0 && y + h <= panel.size[1], "{id}: {:?}", e.rect);
                    let meets = |o: &&&Element| x < o.rect[0] + o.rect[2] - 0.5 && x + w > o.rect[0] + 0.5;
                    assert!(!live[i + 1..].iter().any(|o| meets(&o)), "{id} at {wide}: {}", e.action);
                }
            }
        }
        assert!(load_bar("win7", &Tweak::default()).is_ok_and(|s| !s.is_bar()));
        assert!(load_bar("nothing", &Tweak::default()).is_err() && load_bar("../x", &Tweak::default()).is_err());
    }

    #[test]
    fn numbers_nobody_can_draw_are_refused() {
        let skin = |more: &str| {
            let list = "[[element]]\ntype='list'\nrect=[0,0,9,9]\n";
            Skin::parse(&format!("name='x'\nsize=[99,99]\n[[element]]\ntype='search'\nrect=[0,0,9,9]\n{list}{more}"))
        };
        assert!(skin("bevel_width=3\nblock=4").is_ok());
        for odd in [
            "bevel_width=1e9",
            "block=1e-30",
            "size=nan",
            "opacity=inf",
            "points=[[1e30,0]]",
            "weight=0",
            "inset=[1e30,0]",
        ] {
            assert!(skin(odd).is_err(), "{odd}");
        }
        assert!(skin(&"[[element]]\ntype='shape'\nrect=[0,0,9,9]\n".repeat(600)).is_err());
        assert!(skin("[[element]]\ntype='shape'\nrect=[0,0,1e30,9]").is_err());
    }

    #[test]
    fn the_panel_is_as_wide_as_it_has_to_be() {
        let e = |rect: &str| format!("[[element]]\ntype='shape'\nrect={rect}\n");
        let text = format!(
            "size=[0,40]\n{}{}{}[popup]\ntype='shape'\nrect=[0,0,0,0]",
            e("[0,0,0,40]"),
            e("[-50,0,40,40]"),
            e("[100,0,-60,40]")
        );
        let panel: Panel = toml::from_str(&text).unwrap();
        let rects: Vec<_> = panel.laid_out(1000.0, false).iter().map(|e| e.rect).collect();
        assert_eq!(rects, [[0.0, 0.0, 1000.0, 40.0], [950.0, 0.0, 40.0, 40.0], [100.0, 0.0, 840.0, 40.0]]);
    }

    #[test]
    fn reads_colors() {
        let mut skin = Skin::parse(BUILT_IN[0].1).unwrap();
        skin.colors.insert("x".into(), "#f00".into());
        assert_eq!(skin.color("$x"), Some(Color { r: 1.0, g: 0.0, b: 0.0, a: 1.0 }));
        assert_eq!(skin.color("#00000080").unwrap().a, 128.0 / 255.0);
        for bad in ["red", "#12", "#gggggg", "$nothing", "#éé"] {
            assert_eq!(skin.color(bad), None, "{bad}");
        }
    }

    #[test]
    fn panels_have_all_there_is_to_do() {
        for skin in built_in() {
            let Some(panel) = &skin.panel else { continue };
            for media in [true, false] {
                for edge in Edge::ALL {
                    let size = if edge.is_side() { [panel.thick(edge), 1000.0] } else { [1600.0, panel.size[1]] };
                    has_all(&panel.arranged(edge, size, media, &[false; 6]), media, &skin.name);
                }
            }
        }
        fn has_all(all: &[Element], media: bool, skin: &str) {
            let has = |action: &str| all.iter().any(|e| e.action == action);
            for a in ["menu", "drawer", "calendar", "notifications", "desktop:1", "desktop:4"] {
                assert!(has(a), "{skin}: {a}");
            }
            for a in ["media:previous", "media:toggle", "media:next", "media:open"] {
                assert_eq!(has(a), media, "{skin}: {a}");
            }
            for kind in [Kind::Windows, Kind::Pinned, Kind::Tray] {
                assert_eq!(all.iter().filter(|e| e.kind == kind).count(), 1, "{skin}: {kind:?}");
            }
        }
    }

    #[test]
    fn panels_of_others_stand_up_too() {
        let mut text = BUILT_IN.iter().find(|b| b.0 == "cde").unwrap().1.to_string();
        text.truncate(text.find("[panel.side]").unwrap());
        let panel = Skin::parse(&text).unwrap().panel.unwrap();
        let side = panel.arranged(Edge::Left, [panel.thick(Edge::Left), 1000.0], false, &[false; 6]);
        assert_eq!(side[0].rect, [0.0, 0.0, panel.thick(Edge::Left), 1000.0]);
        // At the right, what is at the edge of the screen is there as well.
        text += "[panel.side]\nwidth = 100\n[[panel.side.element]]\ntype = 'shape'\nrect = [0, -20, 5, 20]";
        let panel = Skin::parse(&text).unwrap().panel.unwrap();
        let first = |edge| panel.arranged(edge, [100.0, 1000.0], false, &[false; 6])[0].rect;
        assert_eq!(first(Edge::Left), [0.0, 980.0, 5.0, 20.0]);
        assert_eq!(first(Edge::Right), [95.0, 980.0, 5.0, 20.0]);
        assert!(Skin::parse(&text.replace("width = 100", "width = 9")).is_err());
    }

    #[test]
    fn pictures_of_built_in_skins_are_there() {
        for skin in built_in() {
            let panel = skin.panel.iter().flat_map(Panel::all);
            let names = skin.elements.iter().chain(panel).flat_map(Element::images);
            for name in names.filter(|n| !["{user}", PLACE].contains(&n.as_str())) {
                assert!(skin.file(name).is_some(), "{}: {name}", skin.name);
            }
        }
        assert!(built_in().iter().all(|s| s.file("../amp/skin.toml").is_none()));
    }

    #[test]
    fn says_what_is_wrong() {
        assert!(Skin::parse("name='a'\nsize=[100,100]").unwrap_err().contains("search"));
        let typo = "name='a'\nsize=[100,100]\n[[element]]\ntype='shape'\nrect=[0,0,1,1]\nfil='#fff'";
        assert!(Skin::parse(typo).unwrap_err().contains("fil"));
        assert!(load(r"..\secret").is_err());
    }
}
