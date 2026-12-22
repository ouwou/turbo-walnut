//! Every app there is, as Windows lists them, how often each was used, and their icons.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::paint::decode_png;
use crate::rank::Name;
use crate::results::Memory;

const TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };

pub struct App {
    pub title: String,
    /// What Windows starts it by.
    pub id: String,
    /// The program's path, or empty for those of the Store.
    pub target: String,
    /// Tells it from others of the same title.
    pub about: String,
    pub name: Name,
    pub others: Vec<Name>,
    /// The folder of the start menu it is in, such as "Accessories\\System Tools", or empty.
    pub folder: String,
    /// Something to read or remove rather than to run.
    pub minor: bool,
    /// How much it was used, as Windows counted.
    pub used: f32,
}

/// COM has to be initialised.
pub fn list() -> Vec<App> {
    let counted = counted();
    let folders = folders();
    let pinned = pinned();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let _ = each(|title, id, target| {
        let title = title.trim().to_string();
        if title.is_empty() || !seen.insert(id.to_lowercase()) {
            return;
        }
        let stem = Path::new(&target).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let others = if stem.is_empty() || stem.eq_ignore_ascii_case(&title) { vec![] } else { vec![Name::new(&stem)] };
        out.push(App {
            name: Name::new(&title),
            others,
            minor: is_minor(&title, &target),
            folder: folders.get(&title.to_lowercase()).cloned().unwrap_or_default(),
            used: counted
                .get(&id.to_lowercase())
                .copied()
                .unwrap_or(0.0)
                .max(if pinned.contains(&title.to_lowercase()) { 4.0 } else { 0.0 }),
            about: String::new(),
            title,
            id,
            target,
        });
    });
    tell_apart(&mut out);
    out
}

/// The folder of each shortcut in the start menu, by its title, both as Windows shows them.
fn folders() -> HashMap<String, String> {
    fn shown(path: &Path) -> Option<String> {
        unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
            let text = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
            let out = text.to_string().ok();
            CoTaskMemFree(Some(text.0.cast()));
            out.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
        }
    }
    fn read(path: &Path, name: &str, depth: usize, out: &mut HashMap<String, String>) {
        for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
            let Ok(kind) = e.file_type() else { continue };
            let path = e.path();
            if kind.is_dir() && depth < 5 {
                // Its own would tell folders apart that are not.
                let Some(own) = shown(&path).map(|n| n.replace('\\', " ")) else { continue };
                let inner = if name.is_empty() { own } else { format!(r"{name}\{own}") };
                read(&path, &inner, depth + 1, out);
            } else if kind.is_file()
                && !name.is_empty()
                && !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ini"))
                && let Some(title) = shown(&path)
            {
                out.entry(title.to_lowercase()).or_insert_with(|| name.to_string());
            }
        }
    }
    let mut out = HashMap::new();
    for id in [&FOLDERID_Programs, &FOLDERID_CommonPrograms] {
        if let Ok(path) = crate::setup::known(id) {
            read(&path, "", 0, &mut out);
        }
    }
    out
}

/// Two apps can have one title. Then the folder of each says which it is, and finds it too.
fn tell_apart(apps: &mut [App]) {
    let mut times: HashMap<String, usize> = HashMap::new();
    for a in apps.iter() {
        *times.entry(a.title.to_lowercase()).or_default() += 1;
    }
    for a in apps.iter_mut().filter(|a| times[&a.title.to_lowercase()] > 1) {
        let folder = Path::new(&a.target).parent().and_then(Path::file_name);
        a.about = match folder {
            Some(f) => f.to_string_lossy().into_owned(),
            None if a.id.contains('!') => "Store app".into(),
            None => a.id.clone(),
        };
        a.others.push(Name::new(&a.about));
    }
}

fn is_minor(title: &str, target: &str) -> bool {
    let (title, target) = (title.to_lowercase(), target.to_lowercase());
    [
        "uninstall",
        "readme",
        "read me",
        "documentation",
        "website",
        "license",
        "release notes",
        "manual",
        "changelog",
        " on the web",
    ]
    .iter()
    .any(|w| title.contains(w))
        || target.starts_with("http")
        || [".html", ".htm", ".url", ".txt", ".chm", ".pdf", ".rtf", ".md"].iter().any(|e| target.ends_with(e))
}

fn each(mut take: impl FnMut(String, String, String)) -> Result<()> {
    unsafe fn text(p: PWSTR) -> String {
        unsafe {
            let out = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            out
        }
    }
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut one = [None];
            let mut got = 0;
            if items.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
                return Ok(());
            }
            let Some(item) = one[0].take() else { return Ok(()) };
            let (Ok(title), Ok(id)) =
                (item.GetDisplayName(SIGDN_NORMALDISPLAY), item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING))
            else {
                continue;
            };
            let target = item.cast::<IShellItem2>().and_then(|i| i.GetString(&TARGET));
            take(text(title), text(id), target.map(|t| text(t)).unwrap_or_default());
        }
    }
}

fn pinned() -> HashSet<String> {
    pinned_files().iter().filter_map(|f| Some(f.file_stem()?.to_string_lossy().to_lowercase())).collect()
}

/// What is pinned to the taskbar, as Windows keeps it.
pub fn pinned_data() -> Vec<u8> {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband");
    let read = |to: Option<*mut std::ffi::c_void>, size: &mut u32| unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key, w!("Favorites"), RRF_RT_REG_BINARY, None, to, Some(size))
    };
    let mut size = 0;
    let _ = read(None, &mut size);
    let mut data = vec![0u8; size as usize];
    let err = read(Some(data.as_mut_ptr().cast()), &mut size);
    data.truncate(if err.is_ok() { size as usize } else { 0 });
    data
}

/// In its order: shortcuts, and `shell:AppsFolder\\id` for apps of the Store. COM has to be
/// initialised.
pub fn pinned_items(data: &[u8]) -> Vec<String> {
    id_lists(data).into_iter().filter_map(pinned_item).collect()
}

/// Each is a zero, its size, and the list. Anything but a zero is the end.
fn id_lists(data: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut rest = data;
    while let [0, a, b, c, d, more @ ..] = rest {
        let size = u32::from_le_bytes([*a, *b, *c, *d]) as usize;
        let Some((list, after)) = more.split_at_checked(size) else { break };
        if !is_id_list(list) {
            break;
        }
        out.push(list);
        rest = after;
    }
    out
}

/// Whether its parts end within it, as Windows does not check that.
fn is_id_list(mut list: &[u8]) -> bool {
    while let [a, b, ..] = list {
        match u16::from_le_bytes([*a, *b]) as usize {
            0 => return true,
            size if size < 2 || size > list.len() => return false,
            size => list = &list[size..],
        }
    }
    false
}

fn pinned_item(list: &[u8]) -> Option<String> {
    let path = unsafe {
        let item: IShellItem = SHCreateItemFromIDList(list.as_ptr().cast()).ok()?;
        let name = item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING).ok()?;
        let path = name.to_string();
        CoTaskMemFree(Some(name.0 as *const _));
        path.ok()?
    };
    if Path::new(&path).is_absolute() {
        return Path::new(&path).exists().then_some(path);
    }
    let id = path.rsplit('\\').next().filter(|id| id.contains('!'))?;
    Some(format!(r"shell:AppsFolder\{id}"))
}

/// The shortcuts of what is pinned to the taskbar.
pub fn pinned_files() -> Vec<PathBuf> {
    let Some(data) = std::env::var_os("APPDATA") else { return vec![] };
    let folder = Path::new(&data).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut out: Vec<PathBuf> =
        files.map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"))).collect();
    out.sort();
    out
}

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

pub fn starts_with_windows() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, w!("Turbo Walnut"), RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

/// With the program, or no longer.
pub fn start_with_windows(program: Option<&Path>) -> std::result::Result<(), Box<dyn std::error::Error>> {
    unsafe {
        let Some(program) = program else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Turbo Walnut")).ok()?;
            return Ok(());
        };
        let program = HSTRING::from(format!("\"{}\"", program.display()));
        let size = (program.len() as u32 + 1) * 2;
        RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("Turbo Walnut"), REG_SZ.0, Some(program.as_ptr().cast()), size)
            .ok()?;
    }
    Ok(())
}

/// How often each app was started lately, where Windows is allowed to count that.
fn counted() -> HashMap<String, f32> {
    let mut out = HashMap::new();
    let path = w!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count"
    );
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_READ, &mut key).is_err() {
            return out;
        }
        for i in 0.. {
            let (mut name, mut data) = ([0u16; 1024], [0u8; 256]);
            let (mut name_len, mut data_len) = (name.len() as u32, data.len() as u32);
            let err = RegEnumValueW(
                key,
                i,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            );
            if err == ERROR_MORE_DATA {
                continue;
            }
            if err.is_err() {
                break;
            }
            if data_len < 68 {
                continue;
            }
            let times = u32::from_le_bytes(data[4..8].try_into().unwrap());
            let last = unix(u64::from_le_bytes(data[60..68].try_into().unwrap()));
            let days = crate::now().saturating_sub(last) as f32 / 86_400.0;
            let name = rotated(&String::from_utf16_lossy(&name[..name_len as usize])).to_lowercase();
            out.insert(name, times as f32 * 0.5f32.powf(days / 45.0));
        }
        let _ = RegCloseKey(key);
    }
    out
}

/// Takes over how often each app was opened from Open-Shell, if that was used here.
pub fn import_counts(apps: &[App], memory: &mut Memory) {
    let mut data = vec![0u8; 1 << 16];
    let mut size = data.len() as u32;
    let to = Some(data.as_mut_ptr().cast());
    let key = w!(r"Software\OpenShell\StartMenu");
    let err =
        unsafe { RegGetValueW(HKEY_CURRENT_USER, key, w!("ItemRanks"), RRF_RT_REG_BINARY, None, to, Some(&mut size)) };
    data.truncate(if err.is_ok() { size as usize } else { 0 });
    let counts = open_shell_counts(&data);
    for a in apps {
        // It knows them by their shortcuts, or those of the Store by their ids.
        for name in [format!("{}.lnk", a.title), a.id.clone()] {
            if let Some(&(times, last)) = counts.get(&open_shell_hash(&name)) {
                memory.import(&a.id, times as f32, last);
            }
        }
    }
}

/// A header, then for each its hash, how often, and the upper half of when. In seconds since 1970.
fn open_shell_counts(data: &[u8]) -> HashMap<u32, (u32, u64)> {
    let mut all = data.chunks_exact(12).map(|c| {
        let number = |at: usize| u32::from_le_bytes(c[at..at + 4].try_into().unwrap());
        (number(0), (number(4), unix((number(8) as u64) << 32)))
    });
    match all.next() {
        Some((0x434C_5348, (1, _))) => all.collect(),
        _ => HashMap::new(),
    }
}

/// What a program says it is called, such as "Windows PowerShell".
pub fn description(program: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::*;
    let file = HSTRING::from(program);
    unsafe {
        let size = GetFileVersionInfoSizeW(&file, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&file, None, size, data.as_mut_ptr() as _).ok()?;
        let read = |what: &str| {
            let (mut at, mut long) = (std::ptr::null_mut(), 0);
            let found = VerQueryValueW(data.as_ptr() as _, &HSTRING::from(what), &mut at, &mut long).as_bool();
            (found && long > 0 && !at.is_null()).then_some((at, long as usize))
        };
        let (at, long) = read(r"\VarFileInfo\Translation")?;
        if long < 4 {
            return None;
        }
        // Each is a pair of 16 bits, one after the other.
        let [language, page] = std::ptr::read_unaligned(at as *const [u16; 2]);
        let (at, long) = read(&format!(r"\StringFileInfo\{language:04x}{page:04x}\FileDescription"))?;
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(at as *const u16, long));
        let text = text.trim_end_matches('\0').trim().to_string();
        (!text.is_empty() && text.chars().count() <= 60).then_some(text)
    }
}

fn open_shell_hash(name: &str) -> u32 {
    let bytes = name.to_uppercase().encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
    bytes.iter().fold(2_166_136_261, |h: u32, b| (h ^ *b as u32).wrapping_mul(16_777_619))
}

/// Seconds since 1970, of the time as Windows has it.
fn unix(time: u64) -> u64 {
    (time / 10_000_000).saturating_sub(11_644_473_600)
}

/// The app that was started, if this is its first window.
pub fn started(hwnd: HWND, apps: &[App]) -> Option<&App> {
    const FRESH: u64 = 30;
    // Explorer runs all the time, so its windows count.
    let is_new = || crate::now().saturating_sub(unix(start_of_window(hwnd))) <= FRESH;
    app_of(hwnd, apps).filter(|a| a.id == EXPLORER || is_new())
}

const EXPLORER: &str = "Microsoft.Windows.Explorer";

/// The app a window is of.
pub fn app_of(hwnd: HWND, apps: &[App]) -> Option<&App> {
    let program = app_of_window(hwnd);
    if program.ends_with(r"\windows\explorer.exe") {
        // The desktop and the taskbar are its windows too.
        let mut name = [0u16; 32];
        let n = unsafe { GetClassNameW(hwnd, &mut name) }.max(0) as usize;
        let folder = String::from_utf16_lossy(&name[..n]) == "CabinetWClass";
        return apps.iter().find(|a| folder && a.id == EXPLORER);
    }
    let id = id_of_window(hwnd);
    let same = |a: &&App| a.target.to_lowercase() == program || package_of_id(&a.id) == program;
    // Several can be of one program. The shortest is the plain one.
    let by_id = apps.iter().find(|a| id.as_ref() == Some(&a.id));
    by_id.or_else(|| apps.iter().filter(|a| !a.minor).filter(same).min_by_key(|a| a.title.len()))
}

impl App {
    /// Tells its windows from those of others, as `app_of_window` does.
    pub fn program(&self) -> String {
        if self.id == EXPLORER {
            return format!(r"{}\explorer.exe", std::env::var("WINDIR").unwrap_or_default()).to_lowercase();
        }
        if self.target.is_empty() && self.id.contains('!') {
            return package_of_id(&self.id);
        }
        self.target.to_lowercase()
    }
}

/// Windows writes these names with each letter 13 further on.
fn rotated(name: &str) -> String {
    let turn = |c: char, first: u8| ((c as u8 - first + 13) % 26 + first) as char;
    name.chars()
        .map(|c| match c {
            'a'..='z' => turn(c, b'a'),
            'A'..='Z' => turn(c, b'A'),
            c => c,
        })
        .collect()
}

/// Premultiplied BGRA, top row first.
#[derive(Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Apps of the Store have their icon on a plate in the color of Windows, and one without it that the
/// taskbar shows. Only Windows' own programs get that from it, but it is a file of the app.
fn icon_without_plate(of: &str, size: u32) -> Option<Picture> {
    const LOGO: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x86d40b4d_9069_443c_819a_2a54090dccec), pid: 2 };
    const FOLDER: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 15 };
    if !of.starts_with(r"shell:AppsFolder\") {
        return None;
    }
    let text = |key: &PROPERTYKEY| unsafe {
        let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(of), None).ok()?;
        let text = item.GetString(key).ok()?;
        let out = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        out.filter(|t| !t.is_empty())
    };
    let logo = Path::new(&text(&FOLDER)?).join(text(&LOGO)?);
    let start = format!("{}.targetsize-", logo.file_stem()?.to_string_lossy().to_lowercase());
    let sizes = logo.parent()?.read_dir().ok()?.flatten().filter_map(|f| {
        let name = f.file_name().to_string_lossy().to_lowercase();
        let wide: u32 = name.strip_prefix(&*start)?.strip_suffix("_altform-unplated.png")?.parse().ok()?;
        // A small one would be blurred.
        (wide * 3 >= size * 2).then_some((wide < size, wide.abs_diff(size), f.path()))
    });
    let picture = decode_png(&std::fs::read(sizes.min()?.2).ok()?, 1 << 20)?;
    (!is_white(&picture)).then_some(picture)
}

/// Whether it is only a white sign, which could not be seen everywhere without a plate.
fn is_white(p: &Picture) -> bool {
    let seen = || p.pixels.chunks_exact(4).filter(|p| p[3] > 127);
    let white = seen().filter(|p| p[..3].iter().all(|&c| c as u32 * 255 >= p[3] as u32 * 215)).count();
    white * 10 >= seen().count() * 9
}

/// What Windows shows for a file, or for `shell:AppsFolder\id`.
pub fn icon(of: &str, size: i32) -> Option<Picture> {
    icon_without_plate(of, size as u32).or_else(|| icon_of_windows(of, size))
}

/// One of those in a file of Windows.
pub fn icon_in(file: &HSTRING, number: i32, size: i32) -> Option<Picture> {
    let mut path = [0u16; 260];
    unsafe {
        for (to, from) in path[..259].iter_mut().zip(file.iter()) {
            *to = *from;
        }
        let mut icon = [HICON::default()];
        if PrivateExtractIconsW(&path, number, size, size, Some(&mut icon), None, 0) != 1 || icon[0].is_invalid() {
            return None;
        }
        let picture = picture_of(icon[0], size);
        let _ = DestroyIcon(icon[0]);
        picture
    }
}

/// The name of whoever is logged in. Pictures for others must not show it.
pub fn user() -> String {
    let made_up = std::env::var("WALNUT_USER").ok().filter(|_| cfg!(debug_assertions));
    made_up.or_else(|| std::env::var("USERNAME").ok()).unwrap_or_default()
}

/// The picture of the account, as the lock screen shows it.
pub fn picture_of_user() -> Option<Picture> {
    type Ask = unsafe extern "system" fn(PCWSTR, u32, PWSTR, u32) -> HRESULT;
    const MAKE: u32 = 0x8000_0000;
    let common = PathBuf::from(std::env::var_os("ProgramData")?).join(r"Microsoft\User Account Pictures\user.png");
    let mut path = [0u16; 260];
    let own = unsafe {
        // It has no name.
        let ask = GetProcAddress(GetModuleHandleW(w!("shell32.dll")).ok()?, PCSTR(261 as _));
        ask.and_then(|f| {
            let ask: Ask = std::mem::transmute(f);
            ask(PCWSTR::null(), MAKE, PWSTR(path.as_mut_ptr()), path.len() as u32).is_ok().then_some(())
        })
    };
    let end = path.iter().position(|c| *c == 0).unwrap_or(0);
    let made_up = cfg!(debug_assertions) && std::env::var_os("WALNUT_USER").is_some();
    let own = own.filter(|_| !made_up).map(|_| PathBuf::from(String::from_utf16_lossy(&path[..end])));
    [own, Some(common)]
        .into_iter()
        .flatten()
        .find_map(|p| picture_of_file(&p.to_string_lossy(), 96, SIIGBF_RESIZETOFIT))
}

fn icon_of_windows(of: &str, size: i32) -> Option<Picture> {
    picture_of_file(of, size, SIIGBF_ICONONLY)
}

fn picture_of_file(of: &str, size: i32, kind: SIIGBF) -> Option<Picture> {
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(of), None).ok()?;
        let bitmap = factory.GetImage(SIZE { cx: size, cy: size }, kind).ok()?;
        let mut info = BITMAP::default();
        GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut _));
        let (width, height) = (info.bmWidth, info.bmHeight.abs());
        let mut header = BITMAPINFO::default();
        header.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        header.bmiHeader.biWidth = width;
        header.bmiHeader.biHeight = -height;
        header.bmiHeader.biPlanes = 1;
        header.bmiHeader.biBitCount = 32;
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let dc = GetDC(None);
        let lines =
            GetDIBits(dc, bitmap, 0, height as u32, Some(pixels.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(bitmap.into());
        if lines == 0 {
            return None;
        }
        if pixels.chunks_exact(4).all(|p| p[3] == 0) {
            pixels.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        } else if pixels.chunks_exact(4).any(|p| p[..3].iter().any(|&c| c > p[3])) {
            // Some come with their colors not multiplied yet.
            for p in pixels.chunks_exact_mut(4) {
                let a = p[3] as u16;
                p[..3].iter_mut().for_each(|c| *c = (*c as u16 * a / 255) as u8);
            }
        }
        Some(Picture { width: width as u32, height: height as u32, pixels })
    }
}

/// Draws it, which also gets the transparency right.
pub fn picture_of(icon: HICON, size: i32) -> Option<Picture> {
    unsafe {
        let mut header = BITMAPINFO::default();
        header.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        header.bmiHeader.biWidth = size;
        header.bmiHeader.biHeight = -size;
        header.bmiHeader.biPlanes = 1;
        header.bmiHeader.biBitCount = 32;
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &header, DIB_RGB_COLORS, &mut bits, None, 0);
        let mut out = None;
        if let Ok(bitmap) = &bitmap {
            let before = SelectObject(dc, (*bitmap).into());
            if DrawIconEx(dc, 0, 0, icon, size, size, 0, None, DI_NORMAL).is_ok() {
                let _ = GdiFlush();
                let mut pixels = std::slice::from_raw_parts(bits as *const u8, (size * size * 4) as usize).to_vec();
                if pixels.chunks_exact(4).all(|p| p[3] == 0) {
                    // An old one without transparency of its own: what was drawn is solid.
                    pixels.chunks_exact_mut(4).filter(|p| p[..3] != [0; 3]).for_each(|p| p[3] = 255);
                }
                if pixels.iter().any(|&p| p != 0) {
                    out = Some(Picture { width: size as u32, height: size as u32, pixels });
                }
            }
            SelectObject(dc, before);
            let _ = DeleteObject((*bitmap).into());
        }
        let _ = DeleteDC(dc);
        out
    }
}

pub fn id_of_window(hwnd: HWND) -> Option<String> {
    const ID: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        Some(store.GetValue(&ID).ok()?.to_string()).filter(|id| !id.is_empty())
    }
}

/// Tells the windows of one app from those of others: the package of those of the Store, and the
/// program of the rest. In lower case.
pub fn app_of_program(program: &str) -> String {
    let program = program.to_lowercase();
    package_of_program(&program).unwrap_or(program)
}

/// The same for a window.
pub fn app_of_window(hwnd: HWND) -> String {
    let program = program_of_window(hwnd).unwrap_or_default().to_lowercase();
    let id = || id_of_window(hwnd).filter(|id| id.contains('!'));
    package_of_program(&program).or_else(|| id().map(|id| package_of_id(&id))).unwrap_or(program)
}

/// `name_publisher!app` is of the package `name_publisher`.
pub fn package_of_id(id: &str) -> String {
    format!("package:{}", id.split('!').next().unwrap_or_default().to_lowercase())
}

/// The folder is `name_version_processor__publisher`.
fn package_of_program(program: &str) -> Option<String> {
    let folder = program.split_once(r"\windowsapps\")?.1.split('\\').next()?;
    let (name, publisher) = (folder.split('_').next()?, folder.rsplit_once('_')?.1);
    Some(format!("package:{name}_{publisher}"))
}

/// When its program was started, or 0.
pub fn start_of_window(hwnd: HWND) -> u64 {
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut process));
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else { return 0 };
        let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
        let done = GetProcessTimes(handle, &mut start, &mut end, &mut kernel, &mut user);
        let _ = CloseHandle(handle);
        if done.is_ok() { (start.dwHighDateTime as u64) << 32 | start.dwLowDateTime as u64 } else { 0 }
    }
}

pub fn program_of_window(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut process));
        program_of_process(process)
    }
}

pub fn program_of_process(process: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        let done = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len);
        let _ = CloseHandle(handle);
        done.ok()?;
        Some(String::from_utf16_lossy(&path[..len as usize]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_say_what_they_are_called() {
        let windows = std::env::var("windir").unwrap();
        // In the language of Windows.
        let name = description(&format!(r"{windows}\explorer.exe"));
        assert!(name.is_some_and(|n| !n.is_empty() && !n.contains(['\0', '\\'])));
        assert!(description(r"C:\nothing\here.exe").is_none() && description("").is_none());
    }

    #[test]
    fn reads_lists_of_pinned_things() {
        let one = [0, 6, 0, 0, 0, 4, 0, 1, 2, 0, 0];
        let two = [one, one].concat();
        assert_eq!(id_lists(&[&two[..], &[0xff]].concat()), [&one[5..], &one[5..]]);
        // Cut off, and with a part that is longer than the list.
        assert_eq!(id_lists(&two[..15]).len(), 1);
        assert!(id_lists(&[0, 6, 0, 0, 0, 9, 0, 1, 2, 0, 0]).is_empty());
        assert!(id_lists(&[]).is_empty());
    }

    #[test]
    fn reads_the_counts_of_open_shell() {
        let entry = |hash: u32, times: u32, last: u32| [hash, times, last].map(u32::to_le_bytes).concat();
        let name = open_shell_hash("OBS Studio (64bit).lnk");
        let data = [entry(0x434C_5348, 1, 0), entry(name, 116, 0x01DD_0000)].concat();
        let counts = open_shell_counts(&data);
        assert_eq!(counts[&open_shell_hash("obs studio (64BIT).LNK")].0, 116);
        assert!((1_700_000_000..1_900_000_000).contains(&counts[&name].1));
        assert!(open_shell_counts(&data[12..]).is_empty() && open_shell_counts(&[]).is_empty());
    }

    #[test]
    fn knows_the_package_of_a_program() {
        let program =
            r"c:\program files\windowsapps\microsoft.windowsterminal_1.18.0.0_x64__8wekyb3d8bbwe\windowsterminal.exe";
        let package = package_of_id("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App");
        assert_eq!(package_of_program(program), Some(package));
        assert_eq!(package_of_program(r"c:\windows\explorer.exe"), None);
    }

    #[test]
    #[ignore = "prints what is pinned here"]
    fn prints_what_is_pinned() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
        for p in pinned_items(&pinned_data()) {
            println!("{p}  icon: {}", icon(&p, 32).is_some());
        }
    }

    #[test]
    fn white_signs_keep_their_plate() {
        let picture = |pixels: &[[u8; 4]]| Picture { width: pixels.len() as u32, height: 1, pixels: pixels.concat() };
        assert!(is_white(&picture(&[[255; 4], [200; 4], [0; 4], [0, 0, 0, 90]])));
        assert!(!is_white(&picture(&[[255; 4], [20, 30, 200, 255]])));
    }

    #[test]
    #[ignore = "draws the icons of the apps of the Store here, with and without a plate, to WALNUT_SHEET"]
    fn draws_icons() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
        let of = |a: &App| format!(r"shell:AppsFolder\{}", a.id);
        let all: Vec<_> = list().into_iter().filter(|a| a.id.contains('!')).collect();
        let (wide, mut sheet) = (all.len() * 52, vec![0xC0u8; all.len() * 52 * 104 * 4]);
        for (n, a) in all.iter().enumerate() {
            let new = icon(&of(a), 48);
            println!("{n:2} {} {}", icon_without_plate(&of(a), 48).is_some(), a.title);
            for (row, p) in [icon_of_windows(&of(a), 48), new].into_iter().enumerate() {
                let Some(p) = p else { continue };
                for (i, c) in p.pixels.chunks_exact(4).enumerate() {
                    let (x, y) = (i % p.width as usize, i / p.width as usize);
                    if x < 52 && y < 52 {
                        let at = ((row * 52 + y) * wide + n * 52 + x) * 4;
                        for (to, from) in [(0, 2), (1, 1), (2, 0)] {
                            sheet[at + to] = c[from] + (sheet[at + to] as u32 * (255 - c[3] as u32) / 255) as u8;
                        }
                    }
                }
            }
        }
        sheet.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        let file = std::fs::File::create(std::env::var_os("WALNUT_SHEET").unwrap()).unwrap();
        let mut png = png::Encoder::new(file, wide as u32, 104);
        png.set_color(png::ColorType::Rgba);
        png.write_header().unwrap().write_image_data(&sheet).unwrap();
    }

    #[test]
    fn lists_apps_with_icons() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let all = list();
        assert!(all.len() > 5, "{}", all.len());
        let icon = icon(&format!(r"shell:AppsFolder\{}", all[0].id), 32).unwrap();
        assert_eq!(icon.pixels.len(), (icon.width * icon.height * 4) as usize);
    }

    #[test]
    fn tells_apps_of_one_title_apart() {
        let app = |title: &str, target: &str| App {
            title: title.into(),
            id: target.into(),
            target: target.into(),
            about: String::new(),
            name: Name::new(title),
            others: vec![],
            folder: String::new(),
            minor: false,
            used: 0.0,
        };
        let mut all = [
            app("Telegram", r"O:\64Gram\Telegram.exe"),
            app("Telegram", r"C:\Telegram Desktop\Telegram.exe"),
            app("OBS", r"C:\obs\obs.exe"),
        ];
        tell_apart(&mut all);
        assert_eq!([&*all[0].about, &*all[1].about, &*all[2].about], ["64Gram", "Telegram Desktop", ""]);
    }
}
