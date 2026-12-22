//! What somebody changed about a skin: colors, corners, texts. The text of the skin is written anew
//! before it is read, so that the same thing makes a skin of its own out of it.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::store;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Tweak {
    /// Turns all colors, in degrees.
    pub hue: f32,
    /// How strong colors are. 0 is gray, 1 as they were.
    pub strength: f32,
    /// From -1, which is black, to 1, which is white.
    pub light: f32,
    /// Of corners and of texts, compared to what they were.
    pub round: f32,
    pub text: f32,
    /// In place of all fonts but those with symbols.
    pub font: String,
    /// By "$name", or by what the skin has: "#rrggbb".
    pub colors: BTreeMap<String, String>,
}

impl Default for Tweak {
    fn default() -> Self {
        Self {
            hue: 0.0,
            strength: 1.0,
            light: 0.0,
            round: 1.0,
            text: 1.0,
            font: String::new(),
            colors: BTreeMap::new(),
        }
    }
}

/// Of all skins, by their ids.
pub type Tweaks = HashMap<String, Tweak>;

const SYMBOLS: [&str; 5] = ["mdl2", "fluent icons", "symbol", "webdings", "wingdings"];

fn path() -> PathBuf {
    crate::home().join("looks.toml")
}

pub fn load() -> Tweaks {
    store::load(&path())
}

pub fn save(all: &Tweaks) -> std::io::Result<()> {
    let changed: BTreeMap<_, _> = all.iter().filter(|t| *t.1 != Tweak::default()).collect();
    let mut table = toml::Table::try_from(changed).map_err(std::io::Error::other)?;
    store::round(&mut table);
    store::save(&path(), &table)
}

/// Red, green, blue and how solid, each from 0 to 255.
pub fn rgba(hex: &str) -> Option<[u8; 4]> {
    let hex = hex.strip_prefix('#').filter(|h| h.is_ascii())?;
    let long = if hex.len() == 3 { hex.chars().flat_map(|c| [c, c]).collect() } else { hex.to_string() };
    let part = |i: usize| u8::from_str_radix(long.get(i..i + 2)?, 16).ok();
    match long.len() {
        6 => Some([part(0)?, part(2)?, part(4)?, 255]),
        8 => Some([part(0)?, part(2)?, part(4)?, part(6)?]),
        _ => None,
    }
}

pub fn hex([r, g, b, a]: [u8; 4]) -> String {
    let solid = if a == 255 { String::new() } else { format!("{a:02x}") };
    format!("#{r:02x}{g:02x}{b:02x}{solid}")
}

/// Hue in degrees, and saturation and value from 0 to 1.
pub fn hsv([r, g, b, _]: [u8; 4]) -> [f32; 3] {
    let [r, g, b] = [r, g, b].map(|v| v as f32 / 255.0);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let by = most - least;
    let hue = match by {
        0.0 => 0.0,
        _ if most == r => ((g - b) / by).rem_euclid(6.0),
        _ if most == g => (b - r) / by + 2.0,
        _ => (r - g) / by + 4.0,
    };
    [hue * 60.0, if most > 0.0 { by / most } else { 0.0 }, most]
}

pub fn of_hsv([h, s, v]: [f32; 3], a: u8) -> [u8; 4] {
    let part = |n: f32| {
        let k = (n + h.rem_euclid(360.0) / 60.0) % 6.0;
        ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8
    };
    [part(5.0), part(3.0), part(1.0), a]
}

impl Tweak {
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    fn tints(&self) -> bool {
        self.hue != 0.0 || self.strength != 1.0 || self.light != 0.0
    }

    /// A color of the skin, as it is with the changes that are for all of them.
    pub fn tint(&self, color: [u8; 4]) -> [u8; 4] {
        if !self.tints() {
            return color;
        }
        // As light as before for the eye, also when it is turned or gray.
        let light_of = |c: [f32; 3]| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
        let [r, g, b, a] = color;
        let c = [r, g, b].map(|v| v as f32 / 255.0);
        let light = light_of(c);
        let [h, s, v] = hsv(color);
        let turned = of_hsv([h + self.hue, s, v], a);
        let turned = [turned[0], turned[1], turned[2]].map(|v| v as f32 / 255.0);
        let own = light_of(turned);
        let out = turned.map(|v| {
            let v = light + (v - own) * self.strength.max(0.0);
            let to = if self.light > 0.0 { 1.0 } else { 0.0 };
            v + (to - v) * self.light.abs().min(1.0)
        });
        let [r, g, b] = out.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
        [r, g, b, a]
    }

    /// The same for the pixels of a picture, which are blue, green, red and how solid, multiplied.
    pub fn tint_pixels(&self, pixels: &mut [u8]) {
        if !self.tints() {
            return;
        }
        // Pictures have few colors, or many that are the same side by side.
        let mut last = ([0; 4], [0; 4]);
        for p in pixels.chunks_exact_mut(4) {
            let before = [p[0], p[1], p[2], p[3]];
            if before != last.0 {
                let a = p[3].max(1) as u32;
                let whole = |v: u8| (v as u32 * 255 / a).min(255) as u8;
                let [r, g, b, _] = self.tint([whole(p[2]), whole(p[1]), whole(p[0]), 255]);
                let part = |v: u8| (v as u32 * p[3] as u32 / 255) as u8;
                last = (before, [part(b), part(g), part(r), p[3]]);
            }
            p.copy_from_slice(&last.1);
        }
    }

    /// The text of a skin with all changes in it.
    pub fn write_into(&self, text: &str) -> String {
        if self.is_none() {
            return text.into();
        }
        let mut out = String::with_capacity(text.len() + 64);
        let mut table = "";
        let has_font = text.lines().take_while(|l| !l.trim_start().starts_with('[')).any(|l| key_of(l) == Some("font"));
        if !self.font.is_empty() && !has_font {
            out += &format!("font = {}\n", toml::Value::from(&*self.font));
        }
        for line in text.lines() {
            let start = line.trim_start();
            if start.starts_with('[') && !start.contains('=') {
                table = start.trim_end();
            }
            let named = key_of(line).filter(|_| table.starts_with("[colors]")).map(|k| format!("${k}"));
            self.write_line(line, named.as_deref(), &mut out);
            out.push('\n');
        }
        out
    }

    fn write_line(&self, line: &str, named: Option<&str>, out: &mut String) {
        let mut rest = line;
        // What is before a value, to know what it is of.
        while let Some(at) = rest.find(['"', '\'', '#', '=']) {
            let (before, found) = rest.split_at(at);
            out.push_str(before);
            let first = found.as_bytes()[0];
            if first == b'#' {
                rest = found;
                break;
            }
            if first == b'=' {
                let gap = found[1..].len() - found[1..].trim_start().len();
                let value = &found[1 + gap..];
                let long = value.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(value.len());
                let key = before.trim_end().rsplit([' ', '{', ',']).next().unwrap_or_default();
                let by = match key {
                    "size" => self.text,
                    "radius" => self.round,
                    _ => 1.0,
                };
                out.push_str(&found[..1 + gap]);
                rest = value;
                if let Some(v) = value[..long].parse::<f32>().ok().filter(|_| by != 1.0) {
                    out.push_str(&format!("{}", (v * by * 100.0).round() / 100.0));
                    rest = &value[long..];
                }
                continue;
            }
            let Some(end) = found[1..].find(first as char).map(|e| e + 1) else {
                rest = found;
                break;
            };
            let value = &found[1..end];
            // It may be of a list, so all that is before it counts.
            let key = before.trim_end().is_empty().then(|| line[..line.len() - found.len()].trim_end());
            let of_font = key.and_then(|k| k.strip_suffix('=')).is_some_and(|k| {
                let k = k.trim_end();
                k.ends_with("font") && !k[..k.len() - 4].ends_with(|c: char| c.is_alphanumeric())
            });
            if of_font && !self.font.is_empty() && !SYMBOLS.iter().any(|s| value.to_lowercase().contains(s)) {
                out.push_str(&toml::Value::from(&*self.font).to_string());
            } else if let Some(both) = value.split('/').map(rgba).collect::<Option<Vec<_>>>().filter(|b| b.len() == 2) {
                let new = |c: [u8; 4]| self.colors.get(&hex(c)).cloned().unwrap_or_else(|| hex(self.tint(c)));
                out.push_str(&format!("\"{}/{}\"", new(both[0]), new(both[1])));
            } else if let Some(color) = rgba(value) {
                let own = named.map_or_else(|| self.colors.get(&hex(color)), |n| self.colors.get(n));
                out.push_str(&format!("\"{}\"", own.cloned().unwrap_or_else(|| hex(self.tint(color)))));
            } else {
                out.push_str(&found[..=end]);
            }
            rest = &found[end + 1..];
        }
        out.push_str(rest);
    }
}

fn key_of(line: &str) -> Option<&str> {
    let line = line.trim_start();
    if line.starts_with('#') {
        return None;
    }
    line.split_once('=').map(|(k, _)| k.trim_end().trim_matches('"'))
}

/// The colors a skin has: what each is known by, and what it is. Those with a name come first, then
/// the others, the most used first.
pub fn colors_of(text: &str) -> Vec<(String, [u8; 4])> {
    let mut named = Vec::new();
    let mut others: Vec<(String, [u8; 4], usize)> = Vec::new();
    let mut table = "";
    for line in text.lines() {
        let start = line.trim_start();
        if start.starts_with('[') && !start.contains('=') {
            table = start.trim_end();
        }
        let mut rest = line;
        while let Some(at) = rest.find(['"', '\'', '#']) {
            let found = &rest[at..];
            let first = found.as_bytes()[0] as char;
            let Some(end) = found[1..].find(first).filter(|_| first != '#').map(|e| e + 1) else { break };
            // Two of them are a checkerboard.
            for color in found[1..end].split('/').filter_map(rgba) {
                match key_of(line).filter(|_| table.starts_with("[colors]")) {
                    Some(name) => named.push((format!("${name}"), color)),
                    None => match others.iter_mut().find(|o| o.1 == color) {
                        Some(o) => o.2 += 1,
                        None => others.push((hex(color), color, 1)),
                    },
                }
            }
            rest = &found[end + 1..];
        }
    }
    others.sort_by_key(|o| std::cmp::Reverse(o.2));
    named.into_iter().chain(others.into_iter().map(|o| (o.0, o.1))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::{self, Skin};

    #[test]
    fn colors_go_there_and_back() {
        for c in [[0, 0, 0, 255], [255, 255, 255, 255], [12, 200, 77, 255], [200, 12, 77, 128], [9, 8, 250, 255]] {
            assert_eq!(of_hsv(hsv(c), c[3]), c);
            assert_eq!(rgba(&hex(c)), Some(c));
            assert_eq!(Tweak::default().tint(c), c);
        }
        assert_eq!((rgba("#f0a"), rgba("#12"), rgba("$x"), rgba("#éé")), (Some([255, 0, 170, 255]), None, None, None));
        let gray = Tweak { strength: 0.0, ..Default::default() }.tint([200, 12, 77, 128]);
        assert!(gray[0] == gray[1] && gray[1] == gray[2] && gray[3] == 128);
        assert_eq!(Tweak { light: 1.0, ..Default::default() }.tint([200, 12, 77, 255]), [255; 4]);
    }

    #[test]
    fn a_skin_is_written_anew() {
        let text = "size = [300, 400] # \"#ffffff\"\n[colors]\nred = \"#f00\" # \"#0f0\"\n[[element]]\nfill = [\"$red\", '#0f0']\n\
                    font = \"Segoe MDL2 Assets\"\nsize = 10\nradius = 4\n[[element]]\nfont = \"Tahoma\"\ntext = \"size = 3 #fff\"\n\
                    { size = 20, x = \"#0f0\" }\nfont_size = 3\n";
        let colors = [("$red".to_string(), "#0000ff".to_string()), ("#00ff00".into(), "#123456".into())];
        let t = Tweak { font: "Arial".into(), text: 1.5, round: 0.5, colors: colors.into(), ..Default::default() };
        let new = t.write_into(text);
        let wanted = "font = \"Arial\"\nsize = [300, 400] # \"#ffffff\"\n[colors]\nred = \"#0000ff\" # \"#0f0\"\n[[element]]\n\
                      fill = [\"$red\", \"#123456\"]\nfont = \"Segoe MDL2 Assets\"\nsize = 15\nradius = 2\n[[element]]\n\
                      font = \"Arial\"\ntext = \"size = 3 #fff\"\n{ size = 30, x = \"#123456\" }\nfont_size = 3\n";
        assert_eq!(new, wanted);
        assert_eq!(Tweak::default().write_into(text), text);
        let all: Vec<String> = colors_of(text).into_iter().map(|c| c.0).collect();
        assert_eq!(all, ["$red", "#00ff00"]);
        // Two of them are a checkerboard.
        assert_eq!(t.write_into("fill = \"#0f0/#fff\"\n"), "font = \"Arial\"\nfill = \"#123456/#ffffff\"\n");
        assert_eq!(colors_of("fill = \"#0f0/#fff\"").len(), 2);
    }

    #[test]
    fn every_skin_can_be_changed() {
        let t = Tweak { hue: 90.0, strength: 1.4, light: -0.2, round: 2.0, text: 1.2, ..Default::default() };
        let t = Tweak { font: "Arial \"x\"".into(), ..t };
        for id in skin::built_in_ids() {
            let text = skin::text_of(id).unwrap();
            assert!(!colors_of(&text).is_empty(), "{id}");
            let new = Skin::parse(&t.write_into(&text)).unwrap_or_else(|e| panic!("{id}: {e}"));
            let old = Skin::parse(&text).unwrap();
            assert_eq!((new.size, new.elements.len()), (old.size, old.elements.len()), "{id}");
            assert!(new.font.unwrap() == "Arial \"x\"");
        }
    }
}
