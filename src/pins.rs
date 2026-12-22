//! What is pinned to the panel. It starts as what was pinned to the taskbar of Windows, and what is
//! pinned or unpinned there later is followed, while the order is one's own.

use serde::{Deserialize, Serialize};

use crate::{apps, store};

/// What is between two of them, and no app at all.
pub const SEPARATOR: &str = "separator";

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Pins {
    /// Shortcuts, programs, folders and files, or `shell:AppsFolder\id`.
    pub items: Vec<String>,
    /// What was pinned in Windows when it was last looked at.
    known: Vec<String>,
    #[serde(skip)]
    data: Vec<u8>,
}

fn has(all: &[String], item: &str) -> bool {
    all.iter().any(|i| i.eq_ignore_ascii_case(item))
}

impl Pins {
    pub fn load() -> Self {
        store::load(&crate::home().join("pins.toml"))
    }

    pub fn save(&self) -> std::io::Result<()> {
        store::save(&crate::home().join("pins.toml"), self)
    }

    /// Whether anything changed since. COM has to be initialised.
    pub fn look(&mut self) -> bool {
        let data = apps::pinned_data();
        if data == self.data && !data.is_empty() {
            return false;
        }
        let windows = apps::pinned_items(&data);
        self.data = data;
        let changed = if windows.is_empty() && self.items.is_empty() && self.known.is_empty() {
            self.items = apps::pinned_files().iter().map(|f| f.to_string_lossy().into_owned()).collect();
            !self.items.is_empty()
        } else {
            self.follow(windows)
        };
        if changed {
            let _ = self.save();
        }
        changed
    }

    fn follow(&mut self, windows: Vec<String>) -> bool {
        // Nothing at all is rather something that could not be read.
        if windows.is_empty() || windows == self.known {
            return false;
        }
        let known = std::mem::replace(&mut self.known, windows);
        self.items.retain(|i| !has(&known, i) || has(&self.known, i));
        for new in self.known.iter().filter(|w| !has(&known, w)) {
            if !has(&self.items, new) {
                self.items.push(new.clone());
            }
        }
        true
    }

    pub fn add(&mut self, item: &str) {
        if !has(&self.items, item) {
            self.items.push(item.into());
            let _ = self.save();
        }
    }

    /// There may be many, so they are only told apart by their place.
    pub fn add_separator(&mut self) {
        self.items.push(SEPARATOR.into());
        let _ = self.save();
    }

    pub fn remove_separator(&mut self, at: usize) {
        if self.items.get(at).is_some_and(|i| i == SEPARATOR) {
            self.items.remove(at);
            let _ = self.save();
        }
    }

    pub fn remove(&mut self, item: &str) {
        self.items.retain(|i| !i.eq_ignore_ascii_case(item));
        let _ = self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn keeps_its_order_and_follows_windows() {
        let mut p = Pins::default();
        assert!(p.follow(list("a b c")) && p.items == list("a b c"));
        assert!(!p.follow(list("a b c")));
        // One's own order, one more, and one less.
        p.items = list("c x a");
        assert!(p.follow(list("a B c d")));
        assert_eq!(p.items, list("c x a d"));
        assert!(p.follow(list("a b d")));
        assert_eq!(p.items, list("x a d"));
        assert!(!p.follow(vec![]) && p.items.len() == 3);
        let text = toml::to_string(&p).unwrap();
        assert_eq!(toml::from_str::<Pins>(&text).unwrap().items, p.items);
    }
}
