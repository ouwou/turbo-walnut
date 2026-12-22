//! The files of settings and of what was learned. One that could not be read is never written over.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Result, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Those left alone until the next start.
static UNREADABLE: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

/// Nothing if there is no such file.
pub fn read(path: &Path) -> Result<String> {
    match fs::read(path) {
        Ok(bytes) => text_of(&bytes).ok_or_else(|| Error::new(ErrorKind::InvalidData, "It has to be saved as UTF-8.")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// As Notepad may have saved it: with a mark in front, or as "Unicode".
fn text_of(bytes: &[u8]) -> Option<String> {
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        [0xFF, 0xFE, rest @ ..] => {
            let units: Vec<u16> = rest.chunks(2).map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect();
            String::from_utf16(&units).ok()
        }
        _ => String::from_utf8(bytes.to_vec()).ok(),
    }
}

/// Set once other settings took the place of those that are used, until it starts again.
static CLOSED: AtomicBool = AtomicBool::new(false);

pub fn close() {
    CLOSED.store(true, Ordering::Relaxed);
}

pub fn write(path: &Path, text: &str) -> Result<()> {
    if CLOSED.load(Ordering::Relaxed) {
        return Err(Error::other("Turbo Walnut starts again"));
    }
    write_bytes(path, text.as_bytes())
}

/// All of it or nothing, also if the power goes in between.
pub fn write_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    // It may be a link to where someone keeps their settings.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.into());
    let new = path.with_extension("new");
    let mut file = File::create(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(new, path)
}

/// What Turbo Walnut keeps for itself. If it is damaged, it is put aside as .bad.
pub fn load<T: Default + DeserializeOwned>(path: &Path) -> T {
    let read = read(path);
    if let Ok(Ok(all)) = read.as_ref().map(|t| toml::from_str(t)) {
        return all;
    }
    let damaged = read.is_ok() || read.is_err_and(|e| e.kind() == ErrorKind::InvalidData);
    if !damaged || fs::rename(path, path.with_extension("bad")).is_err() {
        let mut all = UNREADABLE.lock().unwrap_or_else(|e| e.into_inner());
        all.get_or_insert_default().insert(path.into());
    }
    T::default()
}

pub fn save(path: &Path, all: &impl Serialize) -> Result<()> {
    let unreadable = UNREADABLE.lock().unwrap_or_else(|e| e.into_inner());
    if unreadable.as_ref().is_some_and(|u| u.contains(path)) {
        return Err(Error::other("it could not be read before"));
    }
    write(path, &toml::to_string(all).map_err(Error::other)?)
}

/// Numbers as people would write them: 1.15, not 1.149999976158142.
pub fn round(table: &mut toml::Table) {
    for value in table.iter_mut().map(|v| v.1) {
        match value {
            toml::Value::Float(f) => *f = (*f * 1000.0).round() / 1000.0,
            toml::Value::Table(inner) => round(inner),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pins::Pins;

    #[test]
    fn nothing_is_lost() {
        let at = std::env::temp_dir().join(format!("walnut-store-{}", std::process::id()));
        fs::create_dir_all(&at).unwrap();
        let path = at.join("pins.toml");
        assert_eq!(read(&path).unwrap(), "");
        let mut pins = Pins::default();
        pins.items.push("a".into());
        save(&path, &pins).unwrap();
        assert_eq!(load::<Pins>(&path).items, ["a"]);
        // Someone else has it open for themselves: it is not replaced later either.
        {
            use std::os::windows::fs::OpenOptionsExt;
            let _held = fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
            assert!(load::<Pins>(&path).items.is_empty());
        }
        assert!(save(&path, &Pins::default()).is_err());
        assert_eq!(load::<Pins>(&path).items, ["a"]);
        // Damaged: put aside.
        let other = at.join("other.toml");
        fs::write(&other, "items = [").unwrap();
        assert!(load::<Pins>(&other).items.is_empty());
        assert_eq!(fs::read_to_string(at.join("other.bad")).unwrap(), "items = [");
        save(&other, &pins).unwrap();
        fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn notepad_is_understood() {
        let wide: Vec<u8> = "\u{feff}a \u{b0}".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(text_of(&wide).unwrap(), "a \u{b0}");
        assert_eq!(text_of("\u{feff}a \u{b0}".as_bytes()).unwrap(), "a \u{b0}");
        assert_eq!(text_of(b"a \xB0"), None);
    }
}
