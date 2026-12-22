//! A skin as one file to give to others: a zip archive called .walnut. A skin is only looks. There
//! is nothing in it that could run, and nothing but its text and its pictures is taken out.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::paint::MOST_PIXELS;
use crate::skin::{self, Skin};
use crate::tweak::Tweak;

const MOST_FILES: usize = 64;
const MOST_BYTES: usize = 32 << 20;
const TEXT: &str = "skin.toml";
/// What Windows does not let a folder be called.
const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];

pub type Files = Vec<(String, Vec<u8>)>;

/// Writes a skin to a folder, never over anything, and says where.
pub fn pack(id: &str, tweak: &Tweak, folder: &Path) -> Result<PathBuf, String> {
    let files = skin::files_of(id, tweak)?;
    let path = (1..1000)
        .map(|n| folder.join(if n == 1 { format!("{id}.walnut") } else { format!("{id} ({n}).walnut") }))
        .find(|p| !p.exists())
        .ok_or("There are too many files with this name")?;
    // Whoever gets it has to be able to open it, with everything in it.
    let kept = check(files.clone())?;
    if let Some((lost, _)) = files.iter().find(|f| !kept.contains(f)) {
        return Err(format!("\"{lost}\" cannot be shared. Pictures have to be beside skin.toml, with a plain name."));
    }
    let packed = zip(&files);
    if packed.len() > MOST_BYTES || unzip(&packed, MOST_FILES, MOST_BYTES).is_none() {
        return Err("This skin is too large to be shared.".into());
    }
    std::fs::write(&path, packed).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Adds the skin in a file to those in a folder, and says what it is called there. One of the same
/// name stays as it is. It is only added if `try_it` finds nothing wrong with it.
pub fn unpack(file: &Path, skins: &Path, try_it: impl Fn(Skin) -> Result<(), String>) -> Result<String, String> {
    if std::fs::metadata(file).map_err(|e| e.to_string())?.len() as usize > MOST_BYTES {
        return Err("This file is too large to be a skin.".into());
    }
    let all = unzip(&std::fs::read(file).map_err(|e| e.to_string())?, MOST_FILES, MOST_BYTES)
        .ok_or("This file is not a skin, or it is damaged.")?;
    let files = check(all)?;
    let text = files.iter().find(|f| f.0 == TEXT).map(|f| String::from_utf8_lossy(&f.1).into_owned());
    let name =
        Skin::parse(&text.unwrap_or_default()).map_err(|e| format!("There is an error in this skin:\n{e}"))?.name;
    let base = id_of(&name);
    for n in 1..1000 {
        let id = if n == 1 { base.clone() } else { format!("{base}-{n}") };
        let folder = skins.join(&id);
        if folder.exists() && has(&folder, &files) {
            return Ok(id);
        }
        if folder.exists() || skin::is_built_in(&id) {
            continue;
        }
        // Only complete ones are ever found there.
        let new = skins.join(format!(".{id}.{}.new", std::process::id()));
        std::fs::create_dir_all(&new).map_err(|e| e.to_string())?;
        let write = |(name, bytes): &(String, Vec<u8>)| std::fs::write(new.join(name), bytes);
        let done = files.iter().try_for_each(write).map_err(|e| e.to_string());
        let done = done.and_then(|()| try_it(skin::load_from(&new)?));
        let done = done.and_then(|()| std::fs::rename(&new, &folder).map_err(|e| e.to_string()));
        if done.is_err() {
            let _ = std::fs::remove_dir_all(&new);
        }
        return done.map(|()| id);
    }
    Err("There are too many skins with this name.".into())
}

/// Makes a skin of its own out of one and what was changed about it, and says what it is called there.
pub fn copy_as(id: &str, tweak: &Tweak, name: &str, skins: &Path) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a name for the skin.".into());
    }
    let mut files = skin::files_of(id, tweak)?;
    let text = String::from_utf8_lossy(&files[0].1).into_owned();
    let named = |l: &str| l.split_once('=').is_some_and(|l| l.0.trim() == "name");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let at = lines.iter().position(|l| named(l)).ok_or("The skin has no name.")?;
    lines[at] = format!("name = {}", toml::Value::from(name));
    files[0].1 = (lines.join("\n") + "\n").into_bytes();
    let base = id_of(name);
    let free = |id: &String| !skins.join(id).exists() && !skin::is_built_in(id);
    let id = (1..1000).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(free);
    let id = id.ok_or("There are too many skins with this name.")?;
    let folder = skins.join(&id);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    for (name, bytes) in files {
        std::fs::write(folder.join(name), bytes).map_err(|e| e.to_string())?;
    }
    Ok(id)
}

fn has(folder: &Path, files: &Files) -> bool {
    files.iter().all(|(name, bytes)| std::fs::read(folder.join(name)).is_ok_and(|b| b == *bytes))
}

fn is_reserved(name: &str) -> bool {
    let name = name.trim_end().to_lowercase();
    let port = |p: &str| name.strip_prefix(p).is_some_and(|n| n.chars().count() == 1 && n != "0");
    RESERVED.contains(&&*name) || port("com") || port("lpt")
}

/// The name of a folder, whatever a skin is called.
fn id_of(name: &str) -> String {
    let mut id = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            id.push(c);
        } else if !id.is_empty() && !id.ends_with('-') {
            id.push('-');
        }
    }
    id.truncate(40);
    let id = id.trim_end_matches('-');
    match id {
        "" => "skin".into(),
        id if is_reserved(id) => format!("skin-{id}"),
        id => id.into(),
    }
}

/// Whether a file or a folder can be called that everywhere, and is where it says.
pub fn is_plain(name: &str) -> bool {
    let odd = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c);
    let ends = name.is_empty() || name.starts_with('.') || name.ends_with(['.', ' ']);
    !ends && !name.contains(odd) && !is_reserved(name.split('.').next().unwrap_or(name))
}

/// The text and the pictures beside it, whatever folder they are in.
pub fn check(all: Files) -> Result<Files, String> {
    check_as(TEXT, all)
}

/// The same for a bar, where the file with the text has another name.
pub fn check_as(what: &str, all: Files) -> Result<Files, String> {
    let at = |name: &str| name.replace('\\', "/");
    let of_text = all.iter().map(|f| at(&f.0)).filter(|n| n == what || n.ends_with(&format!("/{what}")));
    let text = of_text.min_by_key(String::len).ok_or("There is no skin in this file.")?;
    let folder = &text[..text.len() - what.len()];
    let (mut out, mut room) = (Files::new(), MOST_PIXELS);
    for (name, bytes) in &all {
        let name = at(name);
        let Some(name) = name.strip_prefix(folder) else { continue };
        let picture = name.to_lowercase().ends_with(".png");
        if !is_plain(name) || name != what && !picture || out.iter().any(|o| o.0.eq_ignore_ascii_case(name)) {
            continue;
        }
        if picture {
            let info = png::Decoder::new(std::io::Cursor::new(bytes)).read_info();
            let pixels = info.ok().and_then(|r| r.info().width.checked_mul(r.info().height));
            room = pixels
                .ok_or_else(|| format!("{name} is not a picture that can be used."))
                .and_then(|p| room.checked_sub(p).ok_or_else(|| "The pictures of this skin are too large.".into()))?;
        }
        out.push((name.into(), bytes.clone()));
    }
    Ok(out)
}

fn sum(bytes: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(bytes);
    crc.sum()
}

/// Pictures are small already, so everything is stored as it is.
pub fn zip(files: &Files) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    let (two, four) = (|n: usize| (n as u16).to_le_bytes(), |n: usize| (n as u32).to_le_bytes());
    for (name, bytes) in files {
        // Version 2.0, names in UTF-8, stored, midnight of the first day of 1980.
        let mut about = vec![20, 0, 0, 8, 0, 0, 0, 0, 0x21, 0];
        about.extend(sum(bytes).to_le_bytes());
        about.extend([four(bytes.len()), four(bytes.len())].concat());
        about.extend([two(name.len()), two(0)].concat());
        let start = out.len();
        out.extend([b"PK\x03\x04", &about[..], name.as_bytes(), bytes].concat());
        list.extend([b"PK\x01\x02\x14\x00", &about[..], &[0; 10], &four(start), name.as_bytes()].concat());
    }
    let start = out.len();
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend([two(files.len()), two(files.len())].concat());
    out.extend([four(list.len()), four(start)].concat());
    out.extend([0, 0]);
    out
}

/// `None` if anything about it is odd.
pub fn unzip(all: &[u8], most_files: usize, most_bytes: usize) -> Option<Files> {
    let two = |at: usize| Some(u16::from_le_bytes(all.get(at..at.checked_add(2)?)?.try_into().ok()?) as usize);
    let four = |at: usize| Some(u32::from_le_bytes(all.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize);
    let part = |at: usize, len: usize| all.get(at..at.checked_add(len)?);
    // The end has a note of up to 64 KB behind it.
    let end = (all.len().saturating_sub(65_557)..=all.len().checked_sub(22)?).rev();
    let end = end.into_iter().find(|&i| all[i..].starts_with(b"PK\x05\x06"))?;
    let (count, mut at) = (two(end + 10)?, four(end + 16)?);
    let (mut out, mut room) = (Files::new(), most_bytes);
    for _ in 0..count {
        if part(at, 4)? != b"PK\x01\x02" || out.len() >= most_files {
            return None;
        }
        let (how, crc, packed, size) = (two(at + 10)?, four(at + 16)?, four(at + 20)?, four(at + 24)?);
        let (name, extra, note, from) = (two(at + 28)?, two(at + 30)?, two(at + 32)?, four(at + 42)?);
        let named = String::from_utf8_lossy(part(at + 46, name)?).into_owned();
        at += 46 + name + extra + note;
        if named.ends_with(['/', '\\']) {
            continue;
        }
        room = room.checked_sub(size)?;
        if part(from, 4)? != b"PK\x03\x04" {
            return None;
        }
        let bytes = part(from + 30 + two(from + 26)? + two(from + 28)?, packed)?;
        let bytes = match how {
            0 => bytes.to_vec(),
            8 => {
                let mut out = Vec::new();
                flate2::read::DeflateDecoder::new(bytes).take(size as u64 + 1).read_to_end(&mut out).ok()?;
                out
            }
            _ => return None,
        };
        if bytes.len() != size || sum(&bytes) as usize != crc {
            return None;
        }
        out.push((named, bytes));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("walnut-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn write(at: &Path, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
        let files: Files = files.iter().map(|f| (f.0.to_string(), f.1.to_vec())).collect();
        std::fs::write(at.join(name), zip(&files)).unwrap();
        at.join(name)
    }

    #[test]
    fn a_skin_goes_there_and_back() {
        let at = folder("share");
        let skins = at.join("skins");
        let file = pack("hifi", &Tweak::default(), &at).unwrap();
        assert_eq!(pack("hifi", &Tweak::default(), &at).unwrap().file_name().unwrap(), "hifi (2).walnut");
        // It is not put in place of the built-in one, and only added once.
        assert_eq!(unpack(&file, &skins, |_| Ok(())).unwrap(), "hi-fi");
        assert_eq!(unpack(&file, &skins, |_| Ok(())).unwrap(), "hi-fi");
        let there = std::fs::read_dir(skins.join("hi-fi")).unwrap().count();
        assert_eq!(there, skin::files_of("hifi", &Tweak::default()).unwrap().len());
        let skin = |name: &str| {
            format!(
                "name='{name}'\nsize=[99,99]\n[[element]]\ntype='search'\nrect=[0,0,9,4]\n[[element]]\ntype='list'\nrect=[0,4,9,5]"
            )
        };
        let (one, two) = (skin("CDE"), skin("CDE") + "\n# another");
        assert_eq!(unpack(&write(&at, "1", &[(TEXT, one.as_bytes())]), &skins, |_| Ok(())).unwrap(), "cde-2");
        assert_eq!(unpack(&write(&at, "2", &[(TEXT, two.as_bytes())]), &skins, |_| Ok(())).unwrap(), "cde-3");
        // In a folder, as Windows packs them, and with what does not belong there.
        let odd: [(&str, &[u8]); 5] = [
            ("mine/skin.toml", two.as_bytes()),
            ("mine/run.exe", b"MZ"),
            ("mine/../../up.png", b""),
            ("other.png", b""),
            ("mine/C:up.png", b""),
        ];
        assert_eq!(unpack(&write(&at, "3", &odd), &skins, |_| Ok(())).unwrap(), "cde-3");
        for bad in
            [&[("skin.toml", b"name=" as &[u8])][..], &[("a.png", b"")], &[(TEXT, one.as_bytes()), ("a.png", b"x")]]
        {
            assert!(unpack(&write(&at, "4", bad), &skins, |_| Ok(())).is_err());
        }
        // One that cannot be drawn leaves nothing behind.
        let three = skin("CDE") + "\n# a third";
        assert!(unpack(&write(&at, "5", &[(TEXT, three.as_bytes())]), &skins, |_| Err("no".into())).is_err());
        assert_eq!(std::fs::read_dir(&skins).unwrap().count(), 3);
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn a_changed_skin_becomes_an_own_one() {
        let at = folder("own");
        let tweak = Tweak { hue: 120.0, ..Default::default() };
        let id = copy_as("hifi", &tweak, "My \"best\"", &at).unwrap();
        assert_eq!((&*id, &*copy_as("hifi", &tweak, "my best", &at).unwrap()), ("my-best", "my-best-2"));
        let new = skin::load_from(&at.join(&id)).unwrap();
        assert_eq!(new.name, "My \"best\"");
        let files = skin::files_of("hifi", &Tweak::default()).unwrap();
        for (name, bytes) in &files[1..] {
            let now = std::fs::read(at.join(&id).join(name)).unwrap();
            assert!(now != *bytes && crate::paint::decode_png(&now, MOST_PIXELS).is_some());
        }
        assert!(copy_as("hifi", &tweak, " ", &at).is_err());
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn damaged_files_are_refused() {
        let files = vec![("skin.toml".to_string(), b"some text, some text".to_vec()), ("a".into(), vec![])];
        let whole = zip(&files);
        assert_eq!(unzip(&whole, MOST_FILES, MOST_BYTES), Some(files));
        // Whatever is cut off or changed, it never does more than say no.
        for n in 0..whole.len() {
            assert_eq!(unzip(&whole[..n], MOST_FILES, MOST_BYTES), None);
            for bit in [1, 0x80] {
                let mut odd = whole.clone();
                odd[n] ^= bit;
                let _ = unzip(&odd, MOST_FILES, MOST_BYTES);
            }
        }
        // Packed by something else.
        let mut packed = Vec::new();
        let text = b"some text, some text";
        flate2::read::DeflateEncoder::new(&text[..], flate2::Compression::best()).read_to_end(&mut packed).unwrap();
        let mut odd = zip(&vec![("a".into(), packed)]);
        let list = odd.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        odd[list + 10] = 8;
        odd[list + 16..list + 20].copy_from_slice(&sum(text).to_le_bytes());
        odd[list + 24] = text.len() as u8;
        assert_eq!(unzip(&odd, MOST_FILES, MOST_BYTES), Some(vec![("a".into(), text.to_vec())]));
    }

    #[test]
    fn only_plain_names_are_taken() {
        let png =
            skin::files_of("hifi", &Tweak::default()).unwrap().into_iter().find(|f| f.0.ends_with(".png")).unwrap().1;
        let names = ["bg@2x.png", "a+b (1).png", "\u{e9}.png", "con.png", "LPT1.a.png", "x/y.png", "a?.png", ".a.png"];
        let all: Files =
            [(TEXT.to_string(), vec![])].into_iter().chain(names.map(|n| (n.into(), png.clone()))).collect();
        let kept: Vec<String> = check(all).unwrap().into_iter().map(|f| f.0).collect();
        assert_eq!(kept, [TEXT, "bg@2x.png", "a+b (1).png", "\u{e9}.png"]);
    }

    #[test]
    fn names_become_folders() {
        let ids = ["Hi-Fi", "../../x", "CON", "com1", "\u{e9}", "a  b!", ""].map(id_of);
        assert_eq!(ids, ["hi-fi", "x", "skin-con", "skin-com1", "skin", "a-b", "skin"]);
    }
}
