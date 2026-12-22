//! What is in a folder, as a menu over its button.

use std::os::windows::fs::MetadataExt;
use std::path::Path;

use windows::Win32::UI::Shell::StrCmpLogicalW;
use windows::core::HSTRING;

use crate::results::{Action, Item};
use crate::skin::{Align, Element, Fill, Kind};

/// Enough to look through. The rest is for the Explorer.
const MOST: usize = 400;
const ROWS: usize = 14;
const WIDE: f32 = 300.0;
const EDGE: f32 = 6.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    pub path: String,
    /// The one that is pinned, which is as far back as it goes.
    pub root: String,
    pub items: Vec<Item>,
    /// The first ones are folders.
    folders: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inside {
    /// A folder to go to.
    Go(String),
    /// Something to open, and that is all.
    Open(String),
}

/// `None` if it is not a folder, or cannot be read.
pub fn read(path: &str, root: &str) -> Option<Folder> {
    const HIDDEN: u32 = 2 | 4;
    let mut all: Vec<(bool, String, String)> = std::fs::read_dir(path)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let about = e.metadata().ok()?;
            let shown = about.file_attributes() & HIDDEN == 0;
            let name = e.file_name().to_string_lossy().into_owned();
            shown.then(|| (!about.is_dir(), name, e.path().to_string_lossy().into_owned()))
        })
        .collect();
    // As the Explorer does, with 2 before 10.
    let units: Vec<HSTRING> = all.iter().map(|a| HSTRING::from(&a.1)).collect();
    let mut places: Vec<usize> = (0..all.len()).collect();
    places.sort_by(|&a, &b| {
        let names = || unsafe { StrCmpLogicalW(&units[a], &units[b]) }.cmp(&0);
        all[a].0.cmp(&all[b].0).then_with(names)
    });
    all = places.into_iter().map(|i| std::mem::take(&mut all[i])).collect();
    all.truncate(MOST);
    let folders = all.iter().filter(|a| !a.0).count();
    let items = all.into_iter().map(|(is_file, name, path)| {
        let short = [".lnk", ".url"].iter().find_map(|end| {
            let at = name.len().checked_sub(end.len())?;
            name.get(at..).filter(|e| is_file && e.eq_ignore_ascii_case(end)).map(|_| name[..at].to_string())
        });
        Item {
            title: short.unwrap_or(name),
            marks: vec![],
            about: if is_file { String::new() } else { "\u{203a}".into() },
            action: Action::File(path),
            private: true,
            depth: 0,
        }
    });
    Some(Folder { path: path.into(), root: root.into(), items: items.collect(), folders })
}

impl Folder {
    fn rows(&self, style: &Element, room: f32) -> usize {
        let most = ((room - style.row * 3.0) / style.row).max(3.0) as usize;
        self.items.len().clamp(1, ROWS.min(most))
    }

    pub fn size(&self, style: &Element, room: f32) -> [f32; 2] {
        [WIDE, style.row * (self.rows(style, room) + 1) as f32 + EDGE * 2.0 + 2.0]
    }

    pub fn last_scroll(&self, style: &Element, room: f32) -> usize {
        self.items.len().saturating_sub(self.rows(style, room))
    }

    fn list(&self, style: &Element, room: f32) -> [f32; 4] {
        [EDGE, EDGE + style.row + 2.0, WIDE - EDGE * 2.0, style.row * self.rows(style, room) as f32]
    }

    fn back(&self) -> Option<String> {
        let inside = !self.path.eq_ignore_ascii_case(&self.root);
        Path::new(&self.path).parent().filter(|_| inside).map(|p| p.to_string_lossy().into_owned())
    }

    /// Its name, which opens it in the Explorer, and the way back. Then what is in it.
    pub fn elements(&self, style: &Element, room: f32, scroll: usize) -> Vec<Element> {
        let plain =
            Element { fill: None, bevel: None, inner_bevel: None, stroke: None, text: String::new(), ..style.clone() };
        let row = style.row;
        let mut out = Vec::new();
        let name = Path::new(&self.path).file_name().map_or(self.path.clone(), |n| n.to_string_lossy().into_owned());
        let button = |rect| Element { kind: Kind::Button, rect, radius: style.radius.min(6.0), ..plain.clone() };
        let symbol = |rect, text: &str| Element {
            text: text.into(),
            font: Some("Segoe MDL2 Assets".into()),
            size: style.size * 0.95,
            weight: 400,
            align: Align::Center,
            ..button(rect)
        };
        let left = if self.back().is_some() { row } else { 0.0 };
        out.push(button([EDGE + left, EDGE, WIDE - EDGE * 2.0 - left, row]));
        if left > 0.0 {
            out.push(symbol([EDGE, EDGE, row, row], "\u{E76B}"));
        }
        let text = [EDGE + left + 8.0, EDGE, WIDE - EDGE * 2.0 - left - row - 8.0, row];
        out.push(Element { kind: Kind::Text, rect: text, text: name, weight: 700, hover: None, ..plain.clone() });
        out.push(Element { hover: None, ..symbol([WIDE - EDGE - row, EDGE, row, row], "\u{E8A7}") });
        let list = self.list(style, room);
        if self.items.is_empty() {
            let text = "This folder is empty".into();
            out.push(Element {
                kind: Kind::Text,
                rect: list,
                text,
                opacity: 0.6,
                align: Align::Center,
                hover: None,
                ..plain
            });
            return out;
        }
        out.push(Element { kind: Kind::List, rect: list, radius: style.radius.min(6.0), ..plain.clone() });
        let (all, shown) = (self.items.len(), self.rows(style, room));
        if all > shown {
            let high = list[3] * shown as f32 / all as f32;
            let top = list[1] + list[3] * scroll as f32 / all as f32;
            let fill = style.color.clone().map(Fill::One);
            let rect = [WIDE - 5.0, top, 2.0, high];
            out.push(Element { kind: Kind::Shape, rect, fill, opacity: 0.4, hover: None, radius: 0.0, ..plain });
        }
        out
    }

    pub fn at(&self, style: &Element, room: f32, scroll: usize, x: f32, y: f32) -> Option<Inside> {
        if y < EDGE + style.row {
            let back = self.back().filter(|_| x < EDGE + style.row);
            return Some(back.map_or(Inside::Open(self.path.clone()), Inside::Go));
        }
        let [l, t, w, h] = self.list(style, room);
        if x < l || x >= l + w || y < t || y >= t + h {
            return None;
        }
        let n = scroll + ((y - t) / style.row) as usize;
        let Action::File(path) = &self.items.get(n)?.action else { return None };
        Some(if n < self.folders { Inside::Go(path.clone()) } else { Inside::Open(path.clone()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_into_folders_and_back() {
        let root = std::env::temp_dir().join(format!("walnut-folder-{}", std::process::id()));
        std::fs::create_dir_all(root.join("b")).unwrap();
        for name in ["a10.txt", "a2.txt", "C.LNK"] {
            std::fs::write(root.join(name), "").unwrap();
        }
        let path = root.to_string_lossy().into_owned();
        let f = read(&path, &path).unwrap();
        let names: Vec<_> = f.items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!((names, f.folders), (vec!["b", "a2.txt", "a10.txt", "C"], 1));
        assert!(read(&root.join("a2.txt").to_string_lossy(), &path).is_none());
        let style = crate::skin::load(crate::skin::DEFAULT).unwrap().panel.unwrap().popup;
        let row = |n: f32| EDGE + 2.0 + style.row * (n + 0.5);
        let at = |f: &Folder, n| f.at(&style, 900.0, 0, 12.0, row(n));
        let inner = root.join("b").to_string_lossy().into_owned();
        assert_eq!(at(&f, 1.0), Some(Inside::Go(inner.clone())));
        assert_eq!(at(&f, 2.0), Some(Inside::Open(root.join("a2.txt").to_string_lossy().into_owned())));
        // Not further back than what is pinned.
        assert_eq!(at(&f, 0.0), Some(Inside::Open(path.clone())));
        let deeper = read(&inner, &path).unwrap();
        assert_eq!(at(&deeper, 0.0), Some(Inside::Go(path.clone())));
        let [w, h] = f.size(&style, 900.0);
        let fits = |e: &Element| e.rect[0] + e.rect[2] <= w && e.rect[1] + e.rect[3] <= h;
        assert!(f.elements(&style, 900.0, 0).iter().all(fits) && deeper.elements(&style, 900.0, 0).iter().all(fits));
        for name in ["a10.txt", "a2.txt", "C.LNK"] {
            std::fs::remove_file(root.join(name)).unwrap();
        }
        std::fs::remove_dir(root.join("b")).unwrap();
        std::fs::remove_dir(&root).unwrap();
    }
}
