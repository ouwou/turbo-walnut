//! The panel at any edge of the screen. Skins draw it lying at the bottom. At the left and the right
//! its parts are the same, one below the other: each button with all that is drawn on it.

use serde::{Deserialize, Serialize};

use crate::paint::{across, columns, down};
use crate::skin::{Element, Fill, Kind, Panel, When};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
}

impl Edge {
    pub const ALL: [Self; 4] = [Self::Bottom, Self::Top, Self::Left, Self::Right];

    pub fn is_side(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// What a skin says about a panel at the left or the right.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Side {
    pub width: f32,
    /// How far the parts stay away from the edge of the screen, the top, the desktop and the bottom.
    #[serde(default = "margin")]
    pub margin: [f32; 4],
    /// What is behind the parts, for one at the left. Everything is mirrored at the right.
    #[serde(rename = "element", default)]
    pub elements: Vec<Element>,
}

fn margin() -> [f32; 4] {
    [4.0; 4]
}

/// Between two parts, and between two buttons in a row.
const GAP: f32 = 4.0;
const CLOSE: f32 = 2.0;
/// The most a frame is larger than what is in it.
const FRAME: f32 = 5.0;
const DRAWER: f32 = 16.0;
/// The most a button with one letter is high.
const BUTTON: f32 = 28.0;
/// Icons of the tray there is room for, if the skin has that many.
const ICONS: usize = 12;
/// The least that is left for windows.
const WINDOWS: f32 = 110.0;
/// Of what is pinned, before all of it gets smaller.
const PINS: usize = 12;
/// How wide the panel is that parts are taken from, if it is as wide as the screen.
const FLAT: f32 = 1600.0;

/// What belongs together.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Group {
    Menu,
    Pinned,
    Windows,
    Media,
    Desktops,
    Tray,
    Drawer,
    Tasks,
    Other,
    Clock,
    Calendar,
}

fn group_of(e: &Element) -> Option<Group> {
    Some(match (e.kind, &*e.action) {
        (Kind::Pinned, _) => Group::Pinned,
        (Kind::Windows, _) => Group::Windows,
        (Kind::Tray, _) => Group::Tray,
        (_, "menu") => Group::Menu,
        (_, "drawer") => Group::Drawer,
        (_, "tasks") => Group::Tasks,
        (_, "calendar") => Group::Calendar,
        (_, a) if a.starts_with("media:") => Group::Media,
        (_, a) if a.starts_with("desktop:") => Group::Desktops,
        (_, "") => return None,
        _ => Group::Other,
    })
}

fn union(all: impl Iterator<Item = [f32; 4]>) -> [f32; 4] {
    let ends = all.fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |a, [x, y, w, h]| {
        [a[0].min(x), a[1].min(y), a[2].max(x + w), a[3].max(y + h)]
    });
    if ends[0] > ends[2] { [0.0; 4] } else { [ends[0], ends[1], ends[2] - ends[0], ends[3] - ends[1]] }
}

/// How far each side of a rect is outside of another, if none is inside.
fn around([x, y, w, h]: [f32; 4], [l, t, r, b]: [f32; 4]) -> Option<[f32; 4]> {
    let by = [l - x, t - y, x + w - l - r, y + h - t - b];
    by.iter().all(|v| *v >= -0.5).then(|| by.map(|v| v.clamp(0.0, FRAME)))
}

/// Whether it can have any size.
fn stretches(e: &Element) -> bool {
    let plain = matches!(e.kind, Kind::Shape | Kind::Button) && e.points.is_empty() && e.images().next().is_none();
    plain && e.radius < e.rect[3].min(e.rect[2]) / 2.0 - 1.0
}

/// A button, with what is drawn on it.
struct Tile {
    elements: Vec<Element>,
    size: [f32; 2],
    /// It is as wide as there is room for.
    wide: bool,
}

impl Tile {
    /// Puts it in the middle of a place.
    fn put(self, [x, y, w, h]: [f32; 4], out: &mut Vec<Element>) {
        let [wide, high] = self.size;
        let narrower = (w / wide).min(1.0);
        let (left, top) = (x + (w - wide * narrower) / 2.0, y + (h - high) / 2.0);
        for mut e in self.elements {
            if self.wide && (!e.action.is_empty() || stretches(&e) && e.rect == [0.0, 0.0, wide, high]) {
                e.rect = [x, y, w, h];
            } else {
                // What is round stays round.
                let round = e.kind == Kind::Clock || e.image.is_some() || !e.points.is_empty() || e.radius > 0.0;
                let own = if round { 1.0 } else { narrower };
                let middle = left + (e.rect[0] + e.rect[2] / 2.0) * narrower;
                e.rect = [middle - e.rect[2] * own / 2.0, top + e.rect[1], e.rect[2] * own, e.rect[3]];
            }
            out.push(e);
        }
    }
}

/// One of the parts, from the top down.
struct Block {
    frames: Vec<(Element, [f32; 4])>,
    rows: Vec<Vec<Tile>>,
    /// In place of rows: a list that takes this much.
    list: Option<(Element, f32)>,
}

impl Block {
    /// What frames need at each side.
    fn inset(&self) -> [f32; 4] {
        self.frames.iter().fold([0.0; 4], |a, (_, b)| std::array::from_fn(|i| a[i].max(b[i])))
    }

    fn high(&self) -> f32 {
        let [_, top, _, bottom] = self.inset();
        let row = |r: &Vec<Tile>| r.iter().map(|t| t.size[1]).fold(0.0, f32::max);
        let rows = self.rows.iter().map(row).sum::<f32>() + CLOSE * self.rows.len().saturating_sub(1) as f32;
        top + bottom + self.list.as_ref().map_or(rows, |l| l.1)
    }

    fn put(self, [x, y, w, h]: [f32; 4], out: &mut Vec<Element>) {
        let [l, t, r, b] = self.inset();
        let inner = [x + l, y + t, w - l - r, h - t - b];
        for (mut e, [l, t, r, b]) in self.frames {
            e.rect = [inner[0] - l, inner[1] - t, inner[2] + l + r, inner[3] + t + b];
            out.push(e);
        }
        if let Some((mut e, _)) = self.list {
            e.rect = inner;
            if e.kind == Kind::Tray {
                let wide = (inner[2] / e.row).floor().max(1.0) * e.row;
                e.rect = [inner[0] + (inner[2] - wide) / 2.0, inner[1], wide, inner[3]];
            } else {
                e.column = true;
            }
            out.push(e);
            return;
        }
        let mut top = inner[1];
        for row in self.rows {
            let high = row.iter().map(|t| t.size[1]).fold(0.0, f32::max);
            let wide = (inner[2] + CLOSE) / row.len() as f32;
            for (i, tile) in row.into_iter().enumerate() {
                tile.put([inner[0] + wide * i as f32, top, wide - CLOSE, high], out);
            }
            top += high + CLOSE;
        }
    }
}

/// The parts of a panel, as it is at the bottom.
struct Parts {
    flat: Vec<Element>,
    /// All that is no decoration.
    main: Vec<(usize, Group)>,
}

impl Parts {
    fn new(panel: &Panel, media: bool) -> Self {
        let wide = if panel.size[0] > 0.0 { panel.size[0] } else { FLAT };
        let flat = panel.laid_out(wide, media);
        let mut main: Vec<_> = flat.iter().enumerate().filter_map(|(i, e)| Some((i, group_of(e)?))).collect();
        // Clocks that are not on a button.
        for (i, e) in flat.iter().enumerate().filter(|(_, e)| e.kind == Kind::Clock && e.action.is_empty()) {
            let [x, y, w, h] = e.rect;
            if !main.iter().any(|m| flat[m.0].contains(x + w / 2.0, y + h / 2.0)) {
                main.push((i, Group::Clock));
            }
        }
        Self { flat, main }
    }

    fn of(&self, group: Group) -> Vec<usize> {
        self.main.iter().filter(|m| m.1 == group).map(|m| m.0).collect()
    }

    fn rect(&self, all: &[usize]) -> [f32; 4] {
        union(all.iter().map(|&i| self.flat[i].rect))
    }

    /// What is around some of it. Not what is behind half of the panel.
    fn frames(&self, all: &[usize]) -> Vec<(Element, [f32; 4])> {
        let rect = self.rect(all);
        let frame = |(i, e): (usize, &Element)| {
            let plain = matches!(e.kind, Kind::Shape | Kind::Image) && e.points.is_empty();
            // Only behind windows a picture may be stretched, as they are of any length there too.
            let fixed = e.image.is_some() && e.slice.is_none() && self.flat[all[0]].kind != Kind::Windows;
            if !plain || fixed || self.main.iter().any(|m| m.0 == i) {
                return None;
            }
            let by = around(e.rect, rect)?;
            let mut groups: Vec<Group> = Vec::new();
            for (_, group) in self.main.iter().filter(|m| around(e.rect, self.flat[m.0].rect).is_some()) {
                if !groups.contains(group) {
                    groups.push(*group);
                }
            }
            (groups.len() <= 3).then(|| (e.clone(), by))
        };
        self.flat.iter().enumerate().filter_map(frame).collect()
    }

    /// Some buttons that are one, with what is drawn on them.
    fn tile(&self, all: &[usize]) -> Tile {
        let rect @ [x, y, w, h] = self.rect(all);
        let clock = self.flat[all[0]].kind == Kind::Clock;
        let area = |r: [f32; 4]| r[2] * r[3];
        let is_on = |(i, e): &(usize, &Element)| {
            if self.main.iter().any(|m| m.0 == *i) {
                return all.contains(i);
            }
            let (mx, my) = (e.rect[0] + e.rect[2] / 2.0, e.rect[1] + e.rect[3] / 2.0);
            let inside = mx >= x && mx < x + w && my >= y && my < y + h;
            let framed = !clock && around(e.rect, rect).is_some() && stretches(e);
            // Of the smallest button it is on.
            let other = self.main.iter().any(|m| {
                let o = &self.flat[m.0];
                !all.contains(&m.0) && o.contains(mx, my) && area(o.rect) < area(rect)
            });
            inside && !framed && !other && e.rect[2] <= w * 1.3 + 8.0 && e.rect[3] <= h * 1.3 + 8.0
        };
        let mut elements: Vec<Element> = self.flat.iter().enumerate().filter(is_on).map(|(_, e)| e.clone()).collect();
        // With what is around a clock.
        let [x, y, w, h] = if clock { union(elements.iter().map(|e| e.rect)) } else { rect };
        for e in &mut elements {
            (e.rect[0], e.rect[1]) = (e.rect[0] - x, e.rect[1] - y);
        }
        let mut size = [w, h];
        // A clock beside the time goes above it.
        let clock = elements.iter().position(|e| e.kind == Kind::Clock);
        if let Some(clock) = clock.filter(|_| elements.iter().any(|e| e.kind == Kind::Text)) {
            let (face, high) = (elements[clock].rect, elements[clock].rect[3] + GAP);
            let texts = union(elements.iter().filter(|e| e.kind == Kind::Text).map(|e| e.rect));
            size = [texts[2], texts[3] + high + GAP * 1.5];
            for (i, e) in elements.iter_mut().enumerate() {
                let [x, y, w, h] = e.rect;
                let on_clock = around([x - 0.5, y - 0.5, w + 1.0, h + 1.0], face).is_some() && w < face[2] * 1.3
                    || around(face, e.rect).is_some();
                if i == clock || on_clock {
                    (e.rect[0], e.rect[1]) = (x - face[0] + (texts[2] - face[2]) / 2.0, y - face[1] + GAP);
                } else if e.kind == Kind::Text {
                    (e.rect[0], e.rect[1]) = (x - texts[0], y - texts[1] + high + GAP);
                } else {
                    e.rect = [0.0, 0.0, size[0], size[1]];
                }
            }
        }
        let wide = all.len() == 1 && all.iter().all(|&i| stretches(&self.flat[i]));
        // Some are as high as the whole panel, with nothing on them but a letter.
        if wide && elements.len() == 1 {
            size[1] = size[1].min(BUTTON);
            elements[0].rect[3] = size[1];
        }
        Tile { elements, size, wide }
    }

    /// The parts for a width, and how many of them are above the windows.
    fn blocks(&self, edge: Edge, wide: f32, pins: &[bool]) -> Vec<(Group, Block)> {
        use Group::*;
        let mut out = Vec::new();
        for group in [Menu, Pinned, Windows, Media, Desktops, Tray, Drawer, Tasks, Other, Clock, Calendar] {
            let mut all = self.of(group);
            let Some(&first) = all.first() else { continue };
            let mut block = Block { frames: self.frames(&all), rows: vec![], list: None };
            let [l, _, r, _] = block.inset();
            let room = wide - l - r;
            let one = |i: usize| self.tile(&[i]);
            let e = &self.flat[first];
            match group {
                Menu | Tasks => block.rows.push(vec![self.tile(&all)]),
                Pinned if pins.is_empty() => continue,
                Pinned => {
                    block.list = Some((e.clone(), down(e, columns(e, room), pins) * e.row));
                }
                Windows => {
                    let mut e = e.clone();
                    e.row = (e.rect[3] + e.gap).clamp(26.0, 38.0);
                    block.list = Some((e, 0.0));
                }
                Tray => {
                    let columns = |w: f32| (w / e.row).floor().max(1.0) as usize;
                    let most = columns(e.rect[2]) * columns(e.rect[3]);
                    let rows = most.min(ICONS).div_ceil(columns(room));
                    block.list = Some((e.clone(), rows as f32 * e.row));
                }
                Drawer => block.rows.push(vec![self.drawer(first, edge)]),
                Desktops | Other => {
                    let most = all.iter().map(|&i| self.flat[i].rect[2]).fold(0.0, f32::max) + CLOSE;
                    let across = if most * all.len() as f32 <= room + CLOSE { all.len() } else { 2 };
                    block.rows = all.chunks(across).map(|c| c.iter().map(|&i| one(i)).collect()).collect();
                }
                Media => {
                    let (open, rest) = all.iter().partition::<Vec<_>, _>(|&&i| self.flat[i].action == "media:open");
                    block.rows = [open, rest]
                        .into_iter()
                        .filter(|r| !r.is_empty())
                        .map(|r| r.into_iter().map(one).collect())
                        .collect();
                }
                // Beside the small ones of the calendar, if there are any.
                Clock if self.of(Calendar).len() > 1 => continue,
                Clock => (block.frames, block.rows) = (vec![], vec![vec![one(first)]]),
                // The one with the time last, below the small ones.
                Calendar => {
                    all.sort_by(|a, b| self.flat[*a].rect[2].total_cmp(&self.flat[*b].rect[2]));
                    let last = all.pop().map(|i| vec![one(i)]);
                    if !all.is_empty() {
                        all.splice(0..0, self.of(Clock));
                    }
                    block.rows = [all.into_iter().map(one).collect(), last.unwrap_or_default()].into();
                    block.rows.retain(|r: &Vec<Tile>| !r.is_empty());
                }
            }
            out.push((group, block));
        }
        out
    }

    /// Lies flat, and its arrow is where it opens to.
    fn drawer(&self, i: usize, edge: Edge) -> Tile {
        let mut tile = self.tile(&[i]);
        let high = DRAWER;
        for e in &mut tile.elements {
            if !e.action.is_empty() {
                turn_text(e, edge);
                (e.points, e.smooth) = (vec![], false);
                e.radius = e.radius.min(high / 3.0);
                e.rect = [0.0, 0.0, tile.size[0], high];
            } else {
                let [_, _, w, h] = e.rect;
                e.points
                    .iter_mut()
                    .for_each(|p| *p = if edge == Edge::Left { [h - p[1], p[0]] } else { [p[1], w - p[0]] });
                e.rect = [(tile.size[0] - h) / 2.0, (high - w) / 2.0, h, w];
            }
        }
        (tile.size[1], tile.wide) = (high, true);
        tile
    }
}

/// How far from the tray of a bar something may be to go with it.
const BESIDE: f32 = 30.0;

/// Leaves no gaps in a panel at the bottom or the top, and gives windows the room. What is pinned and the
/// tray are as wide as their icons where they are to be `snug`. What is between them and the windows moves
/// with that, and what is behind them gets as much shorter. Windows that are joined with what is pinned
/// begin where that ends.
pub fn pack(all: &mut [Element], edge: Edge, pins: &[bool], icons: usize) {
    if edge.is_side() {
        return;
    }
    let find = |all: &[Element], kind| all.iter().position(|e| e.kind == kind);
    let Some(windows) = find(all, Kind::Windows) else {
        // In a bar. The tray stays at its right end, and so does what is around it or right before it.
        let Some(tray) = find(all, Kind::Tray).filter(|&t| all[t].snug) else { return };
        let [x, _, w, _] = all[tray].rect;
        let free = (w - icons as f32 * all[tray].row).max(0.0);
        for (n, e) in all.iter_mut().enumerate() {
            let [l, _, wide, _] = e.rect;
            if n == tray || l <= x && l + wide >= x + w && wide <= w + BESIDE * 2.0 {
                (e.rect[0], e.rect[2]) = (l + free, wide - free);
            } else if l + wide <= x + 0.5 && l + wide > x - BESIDE && wide <= BESIDE {
                e.rect[0] += free;
            }
        }
        return;
    };
    if let Some(tray) = find(all, Kind::Tray).filter(|&t| all[t].snug) {
        let [x, _, w, _] = all[tray].rect;
        let end = all[windows].rect[0] + all[windows].rect[2];
        let free = (w - icons as f32 * all[tray].row).max(0.0);
        (all[tray].rect[0], all[tray].rect[2]) = (x + free, w - free);
        let between = |e: &&mut Element| e.rect[0] >= end && e.rect[0] + e.rect[2] <= x + 0.5;
        all.iter_mut().filter(between).for_each(|e| e.rect[0] += free);
        for e in all.iter_mut().filter(|e| e.rect[0] >= end && e.rect[0] < x && e.rect[0] + e.rect[2] >= x + w) {
            (e.rect[0], e.rect[2]) = (e.rect[0] + free, e.rect[2] - free);
        }
        all[windows].rect[2] += free;
    }
    let Some(pinned) = find(all, Kind::Pinned) else { return };
    let (p, w) = (&all[pinned], &all[windows]);
    let (from, before, start) = (p.rect[0], p.rect[0] + p.rect[2], w.rect[0]);
    let end = start + w.rect[2];
    // There is always a place to drop something on.
    let wanted = across(p, pins).max(1.0) * p.row;
    if p.joined && (p.rect[1], p.rect[3], p.row, p.gap) == (w.rect[1], w.rect[3], w.row, w.gap) {
        let wide = (across(p, pins) * p.row).min(end - from - WINDOWS).max(0.0);
        all[pinned].rect[2] = wide;
        (all[windows].rect[0], all[windows].rect[2]) = (from + wide, end - from - wide);
    } else if p.snug && before <= start {
        let more = (wanted - p.rect[2]).min(w.rect[2] - WINDOWS);
        for e in all.iter_mut() {
            let [x, _, w, _] = e.rect;
            if x >= before - 0.5 && x + w <= start + 0.5 {
                e.rect[0] += more;
            } else if x <= from && x + w >= before && x + w <= start {
                e.rect[2] += more;
            }
        }
        (all[windows].rect[0], all[windows].rect[2]) = (start + more, end - start - more);
    }
}

/// The arrow of the drawer, which skins draw upwards.
fn turn_text(e: &mut Element, edge: Edge) {
    let arrow = match edge {
        Edge::Bottom => return,
        Edge::Top => "\u{e70d}",
        Edge::Left => "\u{e76c}",
        Edge::Right => "\u{e76b}",
    };
    e.text = e.text.replace('\u{e70e}', arrow);
}

impl Panel {
    /// How far it reaches into the screen.
    pub fn thick(&self, edge: Edge) -> f32 {
        if edge.is_side() { self.side().width } else { self.size[1] }
    }

    /// The least height it needs at the left or the right.
    pub fn needs(&self, pins: &[bool]) -> f32 {
        let pins = &pins[..pins.len().min(PINS)];
        let side = self.side();
        let [outer, top, inner, bottom] = side.margin;
        let blocks = Parts::new(self, true).blocks(Edge::Left, side.width - outer - inner, pins);
        top + bottom + WINDOWS + blocks.iter().map(|b| b.1.high() + GAP).sum::<f32>()
    }

    /// The elements for a panel of a size at an edge, with so much pinned to it.
    pub fn arranged(&self, edge: Edge, [w, h]: [f32; 2], media: bool, pins: &[bool]) -> Vec<Element> {
        match edge {
            Edge::Bottom => self.laid_out(w, media),
            Edge::Top => {
                let mut all = self.laid_out(w, media);
                let drawer = all.iter().find(|e| e.action == "drawer").map(|e| e.rect);
                for e in &mut all {
                    let [x, y, w, h] = e.rect;
                    turn_text(e, edge);
                    // What stands out at the bottom does so here.
                    if y >= self.over {
                        e.rect[1] -= self.over;
                    }
                    let on = |d: [f32; 4]| x >= d[0] && y >= d[1] && x + w <= d[0] + d[2] && y + h <= d[1] + d[3];
                    if e.action.is_empty() && drawer.is_some_and(on) {
                        e.points.iter_mut().for_each(|p| p[1] = h - p[1]);
                    }
                }
                all
            }
            Edge::Left | Edge::Right => self.upright(edge, [w, h], media, pins),
        }
    }

    fn upright(&self, edge: Edge, [w, h]: [f32; 2], media: bool, pins: &[bool]) -> Vec<Element> {
        let side = self.side();
        let mut out = side.elements;
        out.retain(|e| e.when.is_none_or(|w| (w == When::Media) == media));
        for e in &mut out {
            for (at, long, all) in [(0, 2, w), (1, 3, h)] {
                if e.rect[at] < 0.0 {
                    e.rect[at] += all;
                }
                if e.rect[long] <= 0.0 {
                    e.rect[long] = (all - e.rect[at] + e.rect[long]).max(0.0);
                }
            }
            if edge == Edge::Right {
                let wide = e.rect[2];
                e.rect[0] = w - e.rect[0] - wide;
                e.points.iter_mut().for_each(|p| p[0] = wide - p[0]);
                e.angle = 180.0 - e.angle;
            }
        }
        let [outer, top, inner, bottom] = side.margin;
        let left = if edge == Edge::Left { outer } else { inner };
        let wide = w - outer - inner;
        let blocks = Parts::new(self, media).blocks(edge, wide, pins);
        let fixed: f32 = blocks.iter().map(|b| b.1.high() + GAP).sum::<f32>() - GAP;
        // Very many that are pinned get smaller.
        let missing = (WINDOWS - (h - top - bottom - fixed)).max(0.0);
        let mut y = top;
        for (group, block) in blocks {
            let own = block.high();
            let high = match group {
                Group::Windows => own + (h - top - bottom - fixed).max(WINDOWS),
                Group::Pinned => (own - missing).max(own.min(40.0)),
                _ => own,
            };
            block.put([left, y, wide, high], &mut out);
            y += high + GAP;
        }
        out
    }

    /// What the skin says, or else something in its look.
    fn side(&self) -> Side {
        if let Some(side) = &self.side {
            return side.clone();
        }
        let wide = if self.size[0] > 0.0 { self.size[0] } else { FLAT };
        let flat = self.laid_out(wide, false);
        let widest = |group| flat.iter().filter(|e| group_of(e) == Some(group)).map(|e| e.rect[2]).fold(0.0, f32::max);
        let width = [Group::Menu, Group::Tasks, Group::Calendar].map(widest).into_iter().fold(0.0, f32::max);
        // What is behind all of it.
        let behind = |e: &&Element| {
            let long = e.rect[2] >= wide * 0.6 && e.rect[3] >= self.size[1] * 0.6;
            e.kind == Kind::Shape && e.fill.is_some() && e.points.is_empty() && long
        };
        let mut back = flat.iter().find(behind).unwrap_or(&self.popup).clone();
        (back.kind, back.rect, back.hover, back.when) = (Kind::Shape, [0.0; 4], None, None);
        back.text.clear();
        if let Some(Fill::Many(_)) = back.fill {
            // From the desktop to the edge of the screen, as it is at the bottom.
            back.angle += 90.0;
        }
        Side { width: width.clamp(60.0, 140.0) + margin()[0] + margin()[2], margin: margin(), elements: vec![back] }
    }
}
