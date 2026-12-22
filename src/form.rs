//! How the settings are laid out: rows with something to set, in the look of a skin. Everything is
//! where there is room for it, however wide the window is.

use crate::skin::{Align, Color, Element, Fill, Kind, Skin};
use crate::tweak::{hex, rgba};

/// A row of the settings. `K` is what tells one from another.
#[derive(Clone, Debug, PartialEq)]
pub enum Row<K> {
    Title(String),
    Note(String),
    Switch {
        knob: K,
        text: String,
        about: String,
        on: bool,
    },
    /// One of some.
    Choice {
        text: String,
        about: String,
        all: Vec<(K, String, bool)>,
    },
    /// Where it is, from 0 to 1, what that means, and the colors of its line.
    Slider {
        knob: K,
        text: String,
        at: f32,
        says: String,
        track: Vec<String>,
    },
    Field {
        knob: K,
        text: String,
        value: String,
        hint: String,
    },
    Buttons(Vec<(K, String)>),
    /// Colors: what each is called, and whether it is the one that is open.
    Colors(Vec<(K, String, String, bool)>),
    /// Pictures, with a name below.
    Gallery(Vec<(K, String, String, bool)>),
    /// One picture as wide as there is room for, this high compared to that.
    Picture(String, f32),
}

/// Where something can be clicked, and how.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot<K> {
    pub knob: K,
    pub rect: [f32; 4],
    /// The line of a slider.
    pub track: Option<[f32; 4]>,
    pub field: bool,
}

pub struct Laid<K> {
    pub elements: Vec<Element>,
    pub spots: Vec<Spot<K>>,
    pub high: f32,
}

/// The colors of everything, out of what the pop-ups of a skin look like.
#[derive(Clone)]
pub struct Look {
    pub frame: Element,
    pub text: String,
    pub faint: String,
    pub accent: String,
    /// On top of the accent.
    pub on_accent: String,
    /// Behind what can be clicked, and under the mouse.
    plate: String,
    lit: String,
    line: String,
    base: Element,
    round: f32,
}

const LOW: f32 = 36.0;
const HIGH: f32 = 50.0;
const GAP: f32 = 10.0;
/// Narrower than this, what is set goes below what it is.
const NARROW: f32 = 430.0;
const TILE: f32 = 176.0;
const SWATCH: f32 = 148.0;

fn light(c: Color) -> f32 {
    let part = |v: f32| if v <= 0.04 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b)
}

fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn write(c: Color, solid: f32) -> String {
    hex([c.r, c.g, c.b, solid].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8))
}

impl Look {
    pub fn of(skin: &Skin) -> Self {
        let list = skin.list();
        // Without a taskbar there are no pop-ups. Then it is something like the list.
        let mut frame = skin.panel.as_ref().map_or_else(|| list.clone(), |p| p.popup.clone());
        (frame.kind, frame.hover, frame.action) = (Kind::Shape, None, String::new());
        let middle = |f: &Option<Fill>| match f {
            Some(Fill::One(c)) => skin.color(c),
            Some(Fill::Many(all)) => all.get(all.len() / 2).and_then(|c| skin.color(c)),
            None => None,
        };
        let white = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
        let mut text = frame.color.as_deref().and_then(|c| skin.color(c)).unwrap_or(white);
        text.a = 1.0;
        let dark = if light(text) > 0.4 { 0.08 } else { 0.94 };
        let mut back = middle(&frame.fill).unwrap_or(Color { r: dark, g: dark, b: dark, a: 1.0 });
        // Where the desktop shines through, this window does not, as there is a lot to read on it.
        let solid = |c: &String| skin.color(c).map_or_else(|| c.clone(), |c| write(c, c.a.max(0.96)));
        frame.fill = Some(match &frame.fill {
            Some(Fill::One(c)) => Fill::One(solid(c)),
            Some(Fill::Many(all)) => Fill::Many(all.iter().map(solid).collect()),
            None => Fill::One(write(back, 1.0)),
        });
        frame.opacity = 1.0;
        back.a = 1.0;
        if contrast(text, back) < 3.0 {
            let black = Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
            text = if contrast(white, back) > contrast(black, back) { white } else { black };
        }
        // What is selected in the list is the color people know the skin by.
        let accent = middle(&list.selected).filter(|c| c.a > 0.5 && contrast(*c, back) > 1.6).unwrap_or(text);
        let on = if light(accent) > 0.36 { "#101010" } else { "#ffffff" };
        let base = Element {
            kind: Kind::Shape,
            fill: None,
            bevel: None,
            inner_bevel: None,
            stroke: None,
            image: None,
            inset: None,
            points: vec![],
            radius: 0.0,
            text: String::new(),
            size: 13.0,
            weight: 400,
            align: Align::Left,
            color: Some(write(text, 1.0)),
            ..frame.clone()
        };
        Self {
            text: write(text, 1.0),
            faint: write(text, 0.66),
            accent: write(accent, 1.0),
            on_accent: on.into(),
            plate: write(text, 0.09),
            lit: write(text, 0.18),
            line: write(text, 0.12),
            round: frame.radius.min(8.0),
            base,
            frame,
        }
    }

    pub fn label(&self, rect: [f32; 4], text: &str, size: f32, weight: i32, color: &str) -> Element {
        let color = Some(color.to_string());
        Element { kind: Kind::Text, rect, text: text.into(), size, weight, color, ..self.base.clone() }
    }

    pub fn symbol(&self, rect: [f32; 4], symbol: &str, size: f32) -> Element {
        let font = Some("Segoe MDL2 Assets".to_string());
        Element { font, align: Align::Center, ..self.label(rect, symbol, size, 400, &self.text) }
    }

    pub fn shape(&self, rect: [f32; 4], fill: &str, radius: f32) -> Element {
        Element { rect, fill: Some(Fill::One(fill.into())), radius, ..self.base.clone() }
    }

    /// With edges, if the skin has some.
    pub fn button(&self, rect: [f32; 4], text: &str, on: bool) -> Element {
        let (fill, color) = if on { (&self.accent, &self.on_accent) } else { (&self.plate, &self.text) };
        Element {
            kind: Kind::Button,
            fill: Some(Fill::One(fill.clone())),
            hover: (!on).then(|| Fill::One(self.lit.clone())),
            bevel: self.frame.bevel.clone(),
            inner_bevel: self.frame.inner_bevel.clone(),
            radius: self.round.min(6.0),
            align: Align::Center,
            ..self.label(rect, text, 12.5, 400, color)
        }
    }
}

/// Puts rows below each other. `wide_of` tells how wide a text is, and `focus` is what gets what is
/// typed, which is painted elsewhere.
pub fn lay_out<K: Clone + PartialEq>(
    rows: &[Row<K>],
    look: &Look,
    wide: f32,
    wide_of: impl Fn(&Element) -> f32,
    focus: Option<&K>,
) -> Laid<K> {
    let narrow = wide < NARROW;
    let mut out = Laid { elements: vec![], spots: vec![], high: 0.0 };
    let mut y = 0.0;
    let text_wide = |text: &str, size, weight| wide_of(&look.label([0.0; 4], text, size, weight, &look.text));
    for (n, row) in rows.iter().enumerate() {
        let spot = |knob: &K, rect| Spot { knob: knob.clone(), rect, track: None, field: false };
        // A line between two rows, but not below a title or above one.
        let ruled =
            |r: &Row<K>| matches!(r, Row::Switch { .. } | Row::Choice { .. } | Row::Slider { .. } | Row::Field { .. });
        if n > 0 && ruled(row) && ruled(&rows[n - 1]) {
            out.elements.push(look.shape([0.0, y, wide, 1.0], &look.line, 0.0));
        }
        // What it is, and how much room is left for setting it. Gives where that is.
        let named = |out: &mut Laid<K>, text: &str, about: &str, needs: f32, high: f32| -> ([f32; 4], f32) {
            let own = if about.is_empty() { LOW } else { HIGH };
            let below = narrow && needs > wide * 0.4 || needs > wide * 0.72;
            let room = if below { wide } else { wide - needs - GAP };
            if about.is_empty() {
                out.elements.push(look.label([0.0, y, room, LOW], text, 13.0, 400, &look.text));
            } else {
                out.elements.push(look.label([0.0, y + 5.0, room, 22.0], text, 13.0, 400, &look.text));
                out.elements.push(look.label([0.0, y + 25.0, room, 18.0], about, 11.5, 400, &look.faint));
            }
            if below {
                ([0.0, y + own - 4.0, wide.min(needs.max(wide)), high], own + high + 4.0)
            } else {
                ([wide - needs, y + (own - high) / 2.0, needs, high], own)
            }
        };
        y += match row {
            Row::Title(text) => {
                let above = if n == 0 { 0.0 } else { 16.0 };
                out.elements.push(look.label([0.0, y + above, wide, 28.0], text, 14.0, 700, &look.text));
                above + 30.0
            }
            Row::Note(text) => {
                let lines = broken(text, wide, |t| text_wide(t, 12.0, 400));
                for (i, line) in lines.iter().enumerate() {
                    let rect = [0.0, y + 2.0 + i as f32 * 17.0, wide, 17.0];
                    out.elements.push(look.label(rect, line, 12.0, 400, &look.faint));
                }
                lines.len() as f32 * 17.0 + 8.0
            }
            Row::Switch { knob, text, about, on } => {
                let high = if about.is_empty() { LOW } else { HIGH };
                let own = [0.0, y, wide, high];
                out.elements.push(Element {
                    kind: Kind::Button,
                    fill: Some(Fill::One("#00000000".into())),
                    hover: Some(Fill::One(look.plate.clone())),
                    radius: look.round.min(6.0),
                    ..look.shape([-6.0, y, wide + 12.0, high], "#00000000", 0.0)
                });
                // The switch stays beside its name, however narrow it is.
                let room = wide - 50.0;
                if about.is_empty() {
                    out.elements.push(look.label([0.0, y, room, LOW], text, 13.0, 400, &look.text));
                } else {
                    out.elements.push(look.label([0.0, y + 5.0, room, 22.0], text, 13.0, 400, &look.text));
                    out.elements.push(look.label([0.0, y + 25.0, room, 18.0], about, 11.5, 400, &look.faint));
                }
                let [x, top] = [wide - 40.0, y + (high - 20.0) / 2.0];
                let round = if look.round > 0.0 { 10.0 } else { 0.0 };
                let track = look.shape([x, top, 40.0, 20.0], if *on { &look.accent } else { &look.lit }, round);
                let (bevel, inner_bevel) = (look.frame.bevel.clone(), look.frame.inner_bevel.clone());
                out.elements.push(Element { bevel, inner_bevel, ..track });
                let knob_at = [if *on { x + 23.0 } else { x + 3.0 }, top + 3.0, 14.0, 14.0];
                let color = if *on { &look.on_accent } else { &look.text };
                out.elements.push(look.shape(knob_at, color, if round > 0.0 { 7.0 } else { 0.0 }));
                out.spots.push(spot(knob, own));
                high
            }
            Row::Choice { text, about, all } => {
                let widths: Vec<f32> = all.iter().map(|c| text_wide(&c.1, 12.5, 400).ceil() + 24.0).collect();
                let needs = widths.iter().sum::<f32>() + 2.0 * (all.len().max(1) - 1) as f32;
                let (area, _) = {
                    let mut probe = Laid { elements: vec![], spots: vec![], high: 0.0 };
                    named(&mut probe, text, about, needs, 28.0)
                };
                // In as many lines as it takes.
                let mut places = Vec::new();
                let (mut x, mut line) = (0.0, 0);
                for w in &widths {
                    if x > 0.0 && x + w > area[2] + 0.5 {
                        (x, line) = (0.0, line + 1);
                    }
                    places.push([x, line as f32 * 30.0, w.min(area[2]), 28.0]);
                    x += w + 2.0;
                }
                let (area, high) = named(&mut out, text, about, needs, 28.0 + line as f32 * 30.0);
                for ((knob, name, on), [x, top, w, h]) in all.iter().zip(places) {
                    let rect = [area[0] + x, area[1] + top, w, h];
                    out.elements.push(look.button(rect, name, *on));
                    out.spots.push(spot(knob, rect));
                }
                high
            }
            Row::Slider { knob, text, at, says, track } => {
                let needs = (wide * 0.52).clamp(200.0, 340.0).min(wide);
                let (area, high) = named(&mut out, text, "", needs, 28.0);
                let line = [area[0], area[1] + 11.0, area[2] - 62.0, 6.0];
                let round = if look.round > 0.0 { 3.0 } else { 0.0 };
                if track.len() > 1 {
                    let fill = Some(Fill::Many(track.clone()));
                    let [x, y, w, h] = line;
                    let bar = look.shape([x, y - 3.0, w, h + 6.0], &look.lit, round * 2.0);
                    out.elements.push(Element { fill, angle: 0.0, stroke: Some(look.line.clone()), ..bar });
                } else {
                    out.elements.push(look.shape(line, &look.lit, round));
                    out.elements.push(look.shape([line[0], line[1], line[2] * at, 6.0], &look.accent, round));
                }
                let grip = [line[0] + line[2] * at - 5.0, line[1] - 6.0, 10.0, 18.0];
                let grip = look.shape(grip, &look.text, if round > 0.0 { 5.0 } else { 0.0 });
                out.elements.push(Element {
                    kind: Kind::Button,
                    // To be seen on any color.
                    stroke: Some(write(rgba_of(&look.on_accent), 0.8)),
                    ..grip
                });
                let place = [area[0] + area[2] - 56.0, area[1], 56.0, 28.0];
                let label = look.label(place, says, 12.0, 400, &look.faint);
                out.elements.push(Element { align: Align::Right, ..label });
                let rect = [line[0] - 6.0, area[1], line[2] + 12.0, 28.0];
                out.spots.push(Spot { track: Some(line), ..spot(knob, rect) });
                high
            }
            Row::Field { knob, text, value, hint } => {
                let needs = (wide * 0.55).clamp(200.0, 420.0).min(wide);
                let (area, high) = named(&mut out, text, "", needs, 28.0);
                let (rect, high) = (area, high + 2.0);
                let typed = focus == Some(knob);
                let edge = if typed { &look.accent } else { &look.line };
                out.elements.push(Element {
                    kind: Kind::Button,
                    stroke: Some(edge.clone()),
                    hover: (!typed).then(|| Fill::One(look.lit.clone())),
                    ..look.shape(rect, &look.plate, look.round.min(6.0))
                });
                let inner = [rect[0] + 8.0, rect[1], rect[2] - 16.0, rect[3]];
                let (shown, color) = if value.is_empty() { (hint, &look.faint) } else { (value, &look.text) };
                let label = look.label(inner, shown, 12.5, 400, color);
                if typed {
                    let dim = Some(look.faint.clone());
                    let color = Some(look.text.clone());
                    let text = hint.clone();
                    out.elements.push(Element { kind: Kind::Search, dim, color, text, ..label });
                } else {
                    out.elements.push(label);
                }
                out.spots.push(Spot { track: Some(inner), field: true, ..spot(knob, rect) });
                high
            }
            Row::Buttons(all) => {
                let (mut x, mut top) = (0.0, y + 5.0);
                for (knob, text) in all {
                    let w = (text_wide(text, 12.5, 400).ceil() + 28.0).min(wide);
                    if x > 0.0 && x + w > wide {
                        (x, top) = (0.0, top + 34.0);
                    }
                    let rect = [x, top, w, 29.0];
                    out.elements.push(look.button(rect, text, false));
                    out.spots.push(spot(knob, rect));
                    x += w + 6.0;
                }
                top - y + 38.0
            }
            Row::Colors(all) => {
                let columns = ((wide + 6.0) / (SWATCH + 6.0)).floor().max(1.0);
                let w = (wide + 6.0) / columns - 6.0;
                for (i, (knob, name, color, open)) in all.iter().enumerate() {
                    let (column, line) = (i % columns as usize, i / columns as usize);
                    let rect = [column as f32 * (w + 6.0), y + line as f32 * 34.0, w, 30.0];
                    let [x, top, ..] = rect;
                    let edge = if *open { &look.accent } else { &look.line };
                    let radius = look.round.min(6.0);
                    out.elements.push(Element {
                        kind: Kind::Button,
                        hover: Some(Fill::One(look.lit.clone())),
                        stroke: Some(edge.clone()),
                        stroke_width: if *open { 2.0 } else { 1.0 },
                        ..look.shape(rect, &look.plate, radius)
                    });
                    out.elements.push(Element {
                        stroke: Some(look.faint.clone()),
                        ..look.shape([x + 5.0, top + 5.0, 20.0, 20.0], color, radius.min(4.0))
                    });
                    out.elements.push(look.label([x + 32.0, top, w - 38.0, 30.0], name, 11.5, 400, &look.text));
                    out.spots.push(spot(knob, rect));
                }
                all.len().div_ceil(columns as usize) as f32 * 34.0 + 6.0
            }
            Row::Gallery(all) => {
                let columns = ((wide + GAP) / (TILE + GAP)).floor().max(1.0);
                let w = (wide + GAP) / columns - GAP;
                let picture = (w - 8.0) * 0.62;
                let step = picture + 8.0 + 24.0 + GAP;
                for (i, (knob, name, image, on)) in all.iter().enumerate() {
                    let (column, line) = (i % columns as usize, i / columns as usize);
                    let [x, top] = [column as f32 * (w + GAP), y + line as f32 * step];
                    let rect = [x, top, w, step - GAP];
                    let edge = if *on { &look.accent } else { &look.line };
                    out.elements.push(Element {
                        kind: Kind::Button,
                        hover: Some(Fill::One(look.lit.clone())),
                        stroke: Some(edge.clone()),
                        stroke_width: if *on { 2.0 } else { 1.0 },
                        ..look.shape(rect, &look.plate, look.round)
                    });
                    let rect_of = [x + 4.0, top + 4.0, w - 8.0, picture];
                    let shown = Element { kind: Kind::Image, image: Some(image.clone()), ..look.base.clone() };
                    out.elements.push(Element { rect: rect_of, opacity: 1.0, slice: None, ..shown });
                    let below = [x + 6.0, top + picture + 6.0, w - 12.0, 22.0];
                    let label = look.label(below, name, 12.0, if *on { 700 } else { 400 }, &look.text);
                    out.elements.push(Element { align: Align::Center, ..label });
                    out.spots.push(spot(knob, rect));
                }
                all.len().div_ceil(columns as usize) as f32 * step + 4.0
            }
            Row::Picture(image, high) => {
                let w = wide.min(560.0);
                let rect = [(wide - w) / 2.0, y + 2.0, w, w * high];
                let shown = Element { kind: Kind::Image, image: Some(image.clone()), ..look.base.clone() };
                out.elements.push(Element { rect, opacity: 1.0, slice: None, ..shown });
                w * high + 12.0
            }
        };
    }
    out.high = y;
    out
}

fn rgba_of(text: &str) -> Color {
    let [r, g, b, a] = rgba(text).unwrap_or([0, 0, 0, 255]).map(|v| v as f32 / 255.0);
    Color { r, g, b, a }
}

/// In lines that are not wider than there is room for.
fn broken(text: &str, wide: f32, wide_of: impl Fn(&str) -> f32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in text.lines() {
        let mut line = String::new();
        for word in part.split(' ') {
            let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && wide_of(&longer) > wide {
                out.push(std::mem::replace(&mut line, word.to_string()));
            } else {
                line = longer;
            }
        }
        out.push(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin;

    fn rows() -> Vec<Row<usize>> {
        let s = |t: &str| t.to_string();
        vec![
            Row::Title(s("Title")),
            Row::Note(s("Some words that go on and on, so that they do not fit into one line of a narrow window.")),
            Row::Switch { knob: 1, text: s("Switch"), about: s("About it"), on: true },
            Row::Choice {
                text: s("Edge"),
                about: s(""),
                all: (2..9).map(|i| (i, format!("Choice {i}"), i == 3)).collect(),
            },
            Row::Slider { knob: 10, text: s("Size"), at: 1.0, says: s("100 %"), track: vec![] },
            Row::Field { knob: 11, text: s("Name"), value: s(""), hint: s("Any") },
            Row::Buttons((12..20).map(|i| (i, format!("Button {i}"))).collect()),
            Row::Colors((20..31).map(|i| (i, s("Color"), s("#ff0000"), i == 21)).collect()),
            Row::Gallery((31..50).map(|i| (i, s("Skin"), s("thumb:x"), i == 33)).collect()),
            Row::Picture(s("thumb:y"), 0.5),
        ]
    }

    #[test]
    fn everything_fits_into_any_width() {
        let look = Look::of(&skin::load(skin::DEFAULT).unwrap());
        for wide in [240.0, 300.0, 429.0, 500.0, 700.0, 1500.0] {
            let laid = lay_out(&rows(), &look, wide, |e| e.text.chars().count() as f32 * 6.5, Some(&11));
            for s in &laid.spots {
                let [x, y, w, h] = s.rect;
                assert!(x >= -6.0 && x + w <= wide + 6.5 && y >= 0.0 && y + h <= laid.high, "{wide}: {s:?}");
            }
            let on =
                |a: [f32; 4], b: [f32; 4]| (0..2).all(|i| a[i] + 0.1 < b[i] + b[i + 2] && b[i] + 0.1 < a[i] + a[i + 2]);
            for (i, a) in laid.spots.iter().enumerate() {
                assert!(laid.spots[..i].iter().all(|b| !on(a.rect, b.rect)), "{wide}: {a:?}");
            }
            let knobs: Vec<usize> = laid.spots.iter().map(|s| s.knob).collect();
            assert_eq!(knobs, [1].into_iter().chain(2..9).chain(10..50).collect::<Vec<_>>());
            assert_eq!(laid.elements.iter().filter(|e| e.kind == Kind::Search).count(), 1);
        }
    }

    #[test]
    fn every_skin_can_be_read_on() {
        for skin in skin::built_in() {
            let look = Look::of(&skin);
            let of = |t: &str| skin.color(t).unwrap();
            let Some(Fill::One(back)) = look.frame.fill.clone().map(|f| match f {
                Fill::Many(all) => Fill::One(all[all.len() / 2].clone()),
                one => one,
            }) else {
                panic!()
            };
            let backs = contrast(of(&look.text), of(&back));
            assert!(backs >= 3.0, "{}: {backs}", skin.name);
            assert!(contrast(of(&look.accent), of(&look.on_accent)) >= 2.9, "{}", skin.name);
        }
    }
}
