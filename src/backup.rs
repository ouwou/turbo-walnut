//! All settings as one file: a zip archive with what is in %APPDATA%\Turbo Walnut, and the skins and bars there.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::share::{self, Files};
use crate::{Config, store};

const SETTINGS: &str = "config.toml";
/// Pictures of icons and what went wrong are not worth keeping.
const TEXTS: [&str; 5] = [SETTINGS, "pins.toml", "learned.toml", "tray.toml", "looks.toml"];
/// Folders with skins or bars, and the text each of them has.
const SHELVES: [(&str, &str); 2] = [("skins", "skin.toml"), ("bars", "bar.toml")];
const MOST_FILES: usize = 4000;
const MOST_BYTES: usize = 256 << 20;

/// Writes it to a folder, never over anything, and says where.
pub fn make(home: &Path, folder: &Path, day: &str) -> Result<PathBuf, String> {
    let files = collect(home)?;
    let packed = share::zip(&files);
    // Whoever needs it has to be able to open it.
    read_packed(&packed)?;
    let name = format!("Turbo Walnut settings {day}");
    let path = (1..1000)
        .map(|n| folder.join(if n == 1 { format!("{name}.zip") } else { format!("{name} ({n}).zip") }))
        .find(|p| !p.exists())
        .ok_or("There are too many files with this name")?;
    std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&path, packed)).map_err(|e| e.to_string())?;
    Ok(path)
}

fn collect(home: &Path) -> Result<Files, String> {
    let mut files = Files::new();
    for name in TEXTS {
        let text = store::read(&home.join(name)).map_err(|e| format!("{name} could not be read: {e}"))?;
        // It is there even if nothing was changed yet, as that tells what the file is.
        if !text.is_empty() || name == SETTINGS {
            files.push((name.into(), text.into_bytes()));
        }
    }
    for (shelf, text) in SHELVES {
        for skin in std::fs::read_dir(home.join(shelf)).into_iter().flatten().flatten() {
            let id = skin.file_name().to_string_lossy().into_owned();
            let mut own = Files::new();
            for file in std::fs::read_dir(skin.path()).into_iter().flatten().flatten().filter(|f| f.path().is_file()) {
                let bytes = std::fs::read(file.path()).map_err(|e| format!("\"{id}\" could not be read: {e}"))?;
                own.push((file.file_name().to_string_lossy().into_owned(), bytes));
            }
            // Other folders may be there too.
            if share::is_plain(&id)
                && let Ok(own) = share::check_as(text, own)
            {
                files.extend(own.into_iter().map(|(name, bytes)| (format!("{shelf}/{id}/{name}"), bytes)));
            }
        }
    }
    Ok(files)
}

/// What is in a backup, if all of it can be used.
pub fn read(file: &Path) -> Result<Files, String> {
    if std::fs::metadata(file).map_err(|e| e.to_string())?.len() as usize > MOST_BYTES {
        return Err("This file is too large to be a backup.".into());
    }
    read_packed(&std::fs::read(file).map_err(|e| e.to_string())?)
}

fn read_packed(packed: &[u8]) -> Result<Files, String> {
    const NOT_ONE: &str = "This file is not a backup of Turbo Walnut settings, or it is damaged.";
    let all = share::unzip(packed, MOST_FILES, MOST_BYTES).ok_or(NOT_ONE)?;
    let (mut out, mut skins) = (Files::new(), BTreeMap::<(usize, String), Files>::new());
    for (name, bytes) in all {
        let shelf = name.split_once('/').and_then(|(s, rest)| Some((SHELVES.iter().position(|a| a.0 == s)?, rest)));
        if let Some((n, (id, file))) = shelf.and_then(|(n, rest)| Some((n, rest.split_once('/')?))) {
            if share::is_plain(id) {
                skins.entry((n, id.into())).or_default().push((file.into(), bytes));
            }
        } else if TEXTS.contains(&&*name) {
            let text = String::from_utf8(bytes).map_err(|_| NOT_ONE)?;
            let mistake = match &*name {
                SETTINGS => Config::read(&text).mistake,
                _ => toml::from_str::<toml::Table>(&text).err().map(|e| e.to_string()),
            };
            if let Some(mistake) = mistake {
                return Err(format!("There is an error in {name}:\n{mistake}"));
            }
            out.push((name, text.into_bytes()));
        }
    }
    if !out.iter().any(|f| f.0 == SETTINGS) {
        return Err(NOT_ONE.into());
    }
    for ((n, id), files) in skins {
        let (shelf, text) = SHELVES[n];
        let files = share::check_as(text, files).map_err(|e| format!("The skin \"{id}\" cannot be used:\n{e}"))?;
        out.extend(files.into_iter().map(|(name, bytes)| (format!("{shelf}/{id}/{name}"), bytes)));
    }
    Ok(out)
}

/// The commands that widgets in it would run.
pub fn commands(files: &Files) -> Vec<String> {
    let text = files.iter().find(|f| f.0 == SETTINGS).map(|f| String::from_utf8_lossy(&f.1)).unwrap_or_default();
    let widgets = Config::read(&text).widgets;
    widgets.into_iter().flat_map(|w| [w.run, w.open]).filter(|c| !c.trim().is_empty()).collect()
}

/// Puts everything in its place. Skins that are not in it stay.
pub fn restore(files: &Files, home: &Path) -> Result<(), String> {
    for (name, bytes) in files {
        let to = home.join(name);
        let folder = to.parent().unwrap_or(home);
        let done = std::fs::create_dir_all(folder).and_then(|()| store::write_bytes(&to, bytes));
        done.map_err(|e| format!("{name} could not be written: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_go_there_and_back() {
        let at = std::env::temp_dir().join(format!("walnut-backup-{}", std::process::id()));
        let (home, other) = (at.join("home"), at.join("other"));
        std::fs::create_dir_all(home.join("skins/mine")).unwrap();
        std::fs::create_dir_all(home.join("skins/empty")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let write = |name: &str, text: &str| std::fs::write(home.join(name), text).unwrap();
        write(SETTINGS, "# mine\nskin = \"mine\"\n[[widget]]\nrun = \"date /t\"\n");
        write("pins.toml", "items = [\"a\", \"separator\"]\nknown = []\n");
        write("crash.txt", "no");
        write("skins/mine/skin.toml", "name = 'x'");
        write("skins/mine/evil.exe", "no");
        std::fs::create_dir_all(home.join("bars/top")).unwrap();
        write("bars/top/bar.toml", "name = 'y'");
        let file = make(&home, &at, "2026-12-22").unwrap();
        assert!(make(&home, &at, "2026-12-22").unwrap().ends_with("Turbo Walnut settings 2026-12-22 (2).zip"));
        let files = read(&file).unwrap();
        let names: Vec<&str> = files.iter().map(|f| &*f.0).collect();
        assert_eq!(names, [SETTINGS, "pins.toml", "skins/mine/skin.toml", "bars/top/bar.toml"]);
        assert_eq!(commands(&files), ["date /t"]);
        restore(&files, &other).unwrap();
        for name in names {
            assert_eq!(std::fs::read(home.join(name)).unwrap(), std::fs::read(other.join(name)).unwrap());
        }
        // Nothing gets out of the folder, and nothing that cannot be used gets in.
        let one = |name: &str, text: &str| (name.to_string(), text.as_bytes().to_vec());
        let odd = share::zip(&vec![one(SETTINGS, ""), one("skins/../../x/skin.toml", ""), one("../y.toml", "")]);
        assert_eq!(read_packed(&odd).unwrap().len(), 1);
        for bad in [vec![one("pins.toml", "")], vec![one(SETTINGS, "skin = cde")], vec![]] {
            assert!(read_packed(&share::zip(&bad)).is_err());
        }
        assert!(read_packed(b"PK").is_err());
        std::fs::remove_dir_all(at).unwrap();
    }
}
