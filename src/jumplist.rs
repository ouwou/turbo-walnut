//! What a right click on an app opens: its jump list, and what can be done with it.

use crate::jumps::{Jump, Lists, Open};
use crate::skin::{Align, Element, Fill, Kind};

const WIDE: f32 = 250.0;
const EDGE: f32 = 6.0;
/// Around the line between both parts, or above and below the lower one if it has a color of its own.
const APART: f32 = 5.0;
/// Of each group. Windows shows as many.
const MOST: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Does {
    /// Opens one of those of the app.
    Jump(usize),
    New,
    Pin,
    Unpin,
    About,
    More,
    Close,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Head(String),
    Entry { text: String, icon: Option<String>, symbol: &'static str, does: Does },
}

#[derive(Clone, Debug, PartialEq)]
pub struct JumpList {
    /// Of the app.
    upper: Vec<Row>,
    /// Of the taskbar.
    lower: Vec<Row>,
}

/// One of the lower part.
pub fn entry(text: &str, symbol: &'static str, does: Does) -> Row {
    Row::Entry { text: text.into(), icon: None, symbol, does }
}

impl JumpList {
    /// `icon` is that of the app, for what has none. Also returns what each `Does::Jump` stands for.
    pub fn new(groups: Lists, icon: Option<&str>, lower: Vec<Row>) -> (Self, Vec<Jump>) {
        let (mut upper, mut jumps) = (vec![], vec![]);
        for (name, group) in groups.into_iter().filter(|g| !g.1.is_empty()) {
            upper.push(Row::Head(name));
            for jump in group.into_iter().take(MOST) {
                let text = jump.title.split_whitespace().collect::<Vec<_>>().join(" ");
                let own = match &jump.open {
                    Open::File(path) => Some(path.clone()),
                    Open::Link { icon, .. } => icon.clone(),
                };
                let icon = own.or_else(|| icon.map(str::to_string));
                upper.push(Row::Entry { text, icon, symbol: "\u{E8A5}", does: Does::Jump(jumps.len()) });
                jumps.push(jump);
            }
        }
        (Self { upper, lower }, jumps)
    }

    /// Leaves out the last ones of the longest groups until all of it fits.
    pub fn fit(&mut self, style: &Element, room: f32) {
        while self.size(style)[1] > room {
            let heads: Vec<usize> = (0..self.upper.len()).filter(|i| matches!(self.upper[*i], Row::Head(_))).collect();
            let ends = heads.iter().skip(1).copied().chain([self.upper.len()]);
            // Of equal ones the first, so that tasks stay longer.
            let groups: Vec<_> = heads.iter().copied().zip(ends).collect();
            let longest = groups.into_iter().rev().max_by_key(|(from, to)| to - from);
            let Some((from, to)) = longest else { return };
            self.upper.remove(to - 1);
            if to - from <= 2 {
                self.upper.remove(from);
            }
        }
    }

    fn margin(style: &Element) -> f32 {
        style.inset.map_or(EDGE, |i| i[0])
    }

    pub fn size(&self, style: &Element) -> [f32; 2] {
        let between = if self.upper.is_empty() { 0.0 } else { APART * 2.0 };
        let rows = (self.upper.len() + self.lower.len()) as f32;
        [WIDE, rows * style.row + between + Self::margin(style) * 2.0]
    }

    /// Where each row is.
    fn rows(&self, style: &Element) -> Vec<([f32; 4], &Row)> {
        let margin = Self::margin(style);
        let rect = |y| [margin, y, WIDE - margin * 2.0, style.row];
        let between = if self.upper.is_empty() { 0.0 } else { APART * 2.0 };
        let upper = self.upper.iter().enumerate().map(|(i, r)| (rect(margin + i as f32 * style.row), r));
        let from = margin + self.upper.len() as f32 * style.row + between;
        let lower = self.lower.iter().enumerate().map(|(i, r)| (rect(from + i as f32 * style.row), r));
        upper.chain(lower).collect()
    }

    pub fn icons(&self) -> impl Iterator<Item = String> {
        let all = self.upper.iter().chain(&self.lower);
        all.filter_map(|r| if let Row::Entry { icon, .. } = r { icon.clone() } else { None })
    }

    /// `measure` says how wide a text is.
    pub fn elements(&self, style: &Element, measure: impl Fn(&Element, &str) -> f32) -> Vec<Element> {
        let plain = Element {
            fill: None,
            image: None,
            hover: None,
            hover_image: None,
            selected: None,
            selected_image: None,
            mark_image: None,
            bevel: None,
            inner_bevel: None,
            stroke: None,
            inset: None,
            text: String::new(),
            radius: 0.0,
            ..style.clone()
        };
        let mut out = vec![];
        let line = |rect, color: &Option<String>| Element {
            kind: Kind::Shape,
            rect,
            fill: color.clone().map(Fill::One),
            opacity: 0.25,
            ..plain.clone()
        };
        if !self.upper.is_empty() {
            let margin = Self::margin(style);
            let top = margin + self.upper.len() as f32 * style.row + APART;
            let wide = WIDE - margin * 2.0;
            if let Some(fill) = &style.selected {
                let high = self.lower.len() as f32 * style.row + APART;
                let rect = [margin, top, wide, high];
                out.push(Element { kind: Kind::Shape, rect, fill: Some(fill.clone()), ..plain.clone() });
            }
            out.push(line([margin, top, wide, 1.0], &style.color));
        }
        for (rect, row) in self.rows(style) {
            let [x, y, w, h] = rect;
            match row {
                Row::Head(name) => {
                    let color = style.selected_color.clone().or(style.color.clone());
                    let head = Element { kind: Kind::Text, text: name.clone(), color: color.clone(), ..plain.clone() };
                    let wide = measure(&head, name).min(w - 16.0);
                    out.push(Element { rect: [x + 7.0, y, w - 14.0, h], ..head });
                    let from = x + 7.0 + wide + 7.0;
                    if from < x + w - 7.0 {
                        out.push(line([from, (y + h / 2.0).round() + 1.0, x + w - 5.0 - from, 1.0], &color));
                    }
                }
                Row::Entry { text, icon, symbol, .. } => {
                    out.push(Element {
                        kind: Kind::Button,
                        rect: [x + 1.0, y, w - 2.0, h],
                        text: text.clone(),
                        hover: style.hover.clone(),
                        hover_image: style.hover_image.clone(),
                        inset: Some([16.0 + 16.0, 6.0]),
                        align: Align::Left,
                        radius: style.radius.min(4.0),
                        slice: Some([4.0; 4]),
                        ..plain.clone()
                    });
                    let at = [x + 9.0, y + ((h - 16.0) / 2.0).round(), 16.0, 16.0];
                    out.push(match icon {
                        Some(icon) => Element {
                            kind: Kind::Image,
                            rect: at,
                            image: Some(format!("icon:{icon}")),
                            ..plain.clone()
                        },
                        None => Element {
                            kind: Kind::Text,
                            rect: at,
                            text: (*symbol).into(),
                            font: Some("Segoe MDL2 Assets".into()),
                            size: 12.0,
                            weight: 400,
                            align: Align::Center,
                            ..plain.clone()
                        },
                    });
                }
            }
        }
        out
    }

    pub fn at(&self, style: &Element, x: f32, y: f32) -> Option<Does> {
        let on = |[l, t, w, h]: [f32; 4]| x >= l && x < l + w && y >= t && y < t + h;
        match self.rows(style).into_iter().find(|(rect, _)| on(*rect))?.1 {
            Row::Entry { does, .. } => Some(*does),
            Row::Head(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jumps(names: &[&str]) -> Vec<Jump> {
        names.iter().map(|n| Jump { title: n.to_string(), open: Open::File(format!(r"C:\{n}")) }).collect()
    }

    fn list(recent: usize) -> (JumpList, Vec<Jump>) {
        let names: Vec<String> = (0..recent).map(|i| format!("a  {i}")).collect();
        let recent = jumps(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let groups = vec![("Recent".into(), recent), ("Empty".into(), vec![]), ("Tasks".into(), jumps(&["New"]))];
        JumpList::new(groups, None, vec![entry("Unpin", "", Does::Unpin), entry("Close", "", Does::Close)])
    }

    #[test]
    fn finds_what_is_under_the_mouse() {
        let style = crate::skin::load("win7").unwrap().panel.unwrap().popup;
        let (l, all) = list(3);
        assert_eq!((l.upper.len(), all.len()), (6, 4));
        let y = |row: f32| EDGE + style.row * (row + 0.5);
        let at = |y| l.at(&style, 50.0, y);
        assert_eq!((at(y(0.0)), at(y(1.0)), at(y(5.0))), (None, Some(Does::Jump(0)), Some(Does::Jump(3))));
        assert_eq!(at(y(7.0) + APART * 2.0), Some(Does::Close));
        assert_eq!((l.at(&style, 1.0, y(1.0)), at(900.0)), (None, None));
        // Without a list there is no line either.
        let (l, _) = JumpList::new(vec![], None, vec![entry("Close", "", Does::Close)]);
        assert_eq!(l.at(&style, 50.0, y(0.0)), Some(Does::Close));
        assert_eq!(l.elements(&style, |_, _| 10.0).len(), 2);
    }

    #[test]
    fn fits_on_low_screens() {
        let style = crate::skin::load("win7").unwrap().panel.unwrap().popup;
        let (mut l, _) = list(30);
        assert_eq!(l.upper.len(), MOST + 3);
        let room = style.row * 9.0 + APART * 2.0 + EDGE * 2.0;
        l.fit(&style, room);
        assert!(l.size(&style)[1] <= room);
        assert!(matches!(&l.upper[0], Row::Head(h) if h == "Recent"));
        // What the app itself offers stays.
        assert_eq!(l.at(&style, 50.0, EDGE + style.row * 6.5), Some(Does::Jump(MOST)));
        let [w, h] = l.size(&style);
        let inside = |e: &Element| e.rect[0] + e.rect[2] <= w && e.rect[1] + e.rect[3] <= h;
        assert!(l.elements(&style, |_, _| 9999.0).iter().all(inside));
        // Never so low that it would go on forever.
        l.fit(&style, 1.0);
        assert!(l.upper.is_empty() && l.lower.len() == 2);
    }
}
