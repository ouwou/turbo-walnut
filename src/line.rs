//! One line of text that somebody types into.

use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Debug, Default)]
pub struct Line {
    pub text: Vec<char>,
    pub caret: usize,
    /// The other end of what is selected, or the same place.
    pub anchor: usize,
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Did {
    Nothing,
    Moved,
    Changed,
}

impl Line {
    /// All of it is selected, so that typing starts over.
    pub fn of(text: &str) -> Self {
        let text: Vec<char> = text.chars().collect();
        Self { caret: text.len(), anchor: 0, text }
    }

    pub fn text(&self) -> String {
        self.text.iter().collect()
    }

    pub fn put(&mut self, text: &str, most: usize) {
        let (from, to) = self.marked();
        let room = (most + to - from).saturating_sub(self.text.len());
        let new: Vec<char> = text.chars().filter(|c| !c.is_control()).take(room).collect();
        let count = new.len();
        self.text.splice(from..to, new);
        self.go(from + count, false);
    }

    pub fn erase(&mut self, from: usize, to: usize) {
        self.text.drain(from..to);
        self.go(from, false);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn mark_all(&mut self) {
        (self.anchor, self.caret) = (0, self.text.len());
    }

    /// From where to where it is selected.
    pub fn marked(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn marked_text(&self) -> String {
        let (from, to) = self.marked();
        self.text[from..to].iter().collect()
    }

    pub fn go(&mut self, to: usize, selects: bool) {
        self.caret = to;
        if !selects {
            self.anchor = to;
        }
    }

    /// Where a letter is in UTF-16, and the other way round.
    pub fn units(&self, at: usize) -> u32 {
        self.text[..at].iter().map(|c| c.len_utf16() as u32).sum()
    }

    pub fn letter(&self, units: u32) -> usize {
        (0..self.text.len()).find(|&i| self.units(i) >= units).unwrap_or(self.text.len())
    }

    fn word_after(&self) -> usize {
        let rest = &self.text[self.caret..];
        let word = rest.iter().position(|c| *c == ' ').unwrap_or(rest.len());
        let gap = rest[word..].iter().take_while(|c| **c == ' ').count();
        self.caret + word + gap
    }

    fn word_before(&self) -> usize {
        let mut at = self.caret;
        while at > 0 && self.text[at - 1] == ' ' {
            at -= 1;
        }
        while at > 0 && self.text[at - 1] != ' ' {
            at -= 1;
        }
        at
    }

    pub fn key(&mut self, key: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Did {
        let (from, to) = self.marked();
        match key {
            VK_A if ctrl => self.mark_all(),
            // Out of what is selected, to that end of it.
            VK_LEFT if !shift && !ctrl && from < to => self.go(from, false),
            VK_RIGHT if !shift && !ctrl && from < to => self.go(to, false),
            VK_LEFT => self.go(if ctrl { self.word_before() } else { self.caret.saturating_sub(1) }, shift),
            VK_RIGHT => self.go(if ctrl { self.word_after() } else { (self.caret + 1).min(self.text.len()) }, shift),
            VK_HOME => self.go(0, shift),
            VK_END => self.go(self.text.len(), shift),
            VK_BACK | VK_DELETE => {
                let (from, to) = match key {
                    _ if from < to => (from, to),
                    VK_BACK if ctrl => (self.word_before(), self.caret),
                    VK_BACK => (self.caret.saturating_sub(1), self.caret),
                    _ if ctrl => (self.caret, self.word_after()),
                    _ => (self.caret, (self.caret + 1).min(self.text.len())),
                };
                if from == to {
                    return Did::Nothing;
                }
                self.erase(from, to);
                return Did::Changed;
            }
            _ => return Did::Nothing,
        }
        Did::Moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_do_what_they_do_everywhere() {
        let mut l = Line::default();
        l.put("one two\n three", 200);
        assert_eq!((l.text(), l.caret), ("one two three".into(), 13));
        assert_eq!(l.key(VK_BACK, true, false), Did::Changed);
        assert_eq!(l.text(), "one two ");
        assert_eq!(l.key(VK_LEFT, true, true), Did::Moved);
        assert_eq!(l.marked_text(), "two ");
        l.put("\u{1f600}", 200);
        assert_eq!((l.text(), l.units(l.caret), l.letter(6)), ("one \u{1f600}".into(), 6, 5));
        assert_eq!(l.key(VK_A, true, false), Did::Moved);
        assert_eq!(l.key(VK_RIGHT, false, false), Did::Moved);
        assert_eq!((l.caret, l.anchor), (5, 5));
        assert_eq!(l.key(VK_DELETE, false, false), Did::Nothing);
        l.mark_all();
        l.put("abcdef", 4);
        assert_eq!(l.text(), "abcd");
        l.put("x", 4);
        assert_eq!(l.text(), "abcd");
        assert_eq!(l.key(VK_RETURN, false, false), Did::Nothing);
        let l = Line::of("hey");
        assert_eq!(l.marked_text(), "hey");
    }
}
