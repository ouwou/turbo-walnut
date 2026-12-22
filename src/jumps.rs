//! Jump lists: what was opened last with an app, and what else it offers. Windows and the apps
//! themselves keep these; nothing of them is written down here.

use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::*;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Shell::Common::{IObjectArray, ITEMIDLIST};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::*;

const MOST: u32 = 10;
const ITEM: GUID = GUID::from_u128(0x9ac9fbe1_e0a2_4ad6_b4ee_e212013ea917);
const LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
const TITLE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9), pid: 2 };

#[derive(Clone, Debug, PartialEq)]
pub enum Open {
    /// A file or folder, with the app.
    File(String),
    /// Its item as Windows writes it, and its icon as `apps::icon` knows it.
    Link { item: Vec<u8>, args: String, folder: String, icon: Option<String> },
}

/// Groups with their names.
pub type Lists = Vec<(String, Vec<Jump>)>;

/// Of the file of an app.
enum Part {
    /// One that Windows fills: 1 is what is opened often, 2 what was opened last.
    Known(u32),
    Named(String, Vec<Jump>),
    Tasks(Vec<Jump>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Jump {
    pub title: String,
    pub open: Open,
}

/// Of an app, by its id, in the order it wants. COM has to be initialised.
fn of(id: &str) -> Lists {
    const FREQUENT: u32 = 1;
    let known = |kind| if kind == FREQUENT { ("Frequent", ADLT_FREQUENT) } else { ("Recent", ADLT_RECENT) };
    let read = own(id);
    // Without groups of its own, there is what was opened last.
    let bare = !read.iter().any(|p| matches!(p, Part::Known(_) | Part::Named(..)));
    let recent = bare.then_some(Part::Known(0));
    let group = |part| match part {
        Part::Known(kind) => {
            let (name, list) = known(kind);
            (name.to_string(), documents(id, list).unwrap_or_default())
        }
        Part::Named(name, jumps) => (name, jumps),
        Part::Tasks(jumps) => ("Tasks".into(), jumps),
    };
    // Some write their tasks first, but they belong at the end.
    let (tasks, groups): (Vec<Part>, Vec<Part>) = read.into_iter().partition(|p| matches!(p, Part::Tasks(_)));
    recent.into_iter().chain(groups).chain(tasks).map(group).filter(|g| !g.1.is_empty()).collect()
}

fn documents(id: &str, kind: APPDOCLISTTYPE) -> Result<Vec<Jump>> {
    let mut out = Vec::new();
    unsafe {
        let lists: IApplicationDocumentLists = CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_ALL)?;
        lists.SetAppID(&HSTRING::from(id))?;
        let list: IObjectArray = lists.GetList(kind, MOST)?;
        for i in 0..list.GetCount()? {
            if let Ok(item) = list.GetAt::<IShellItem>(i) {
                out.extend(jump_to(&item));
            } else if let Ok(link) = list.GetAt::<IShellLinkW>(i)
                && let (Some(title), Some(open)) = (title(&link), read_link(&link))
            {
                out.push(Jump { title, open });
            }
        }
    }
    Ok(out)
}

fn jump_to(item: &IShellItem) -> Option<Jump> {
    let title = unsafe { name(item, SIGDN_NORMALDISPLAY) }?;
    let path = unsafe { name(item, SIGDN_DESKTOPABSOLUTEPARSING) }?;
    Some(Jump { title, open: Open::File(path) })
}

/// All of a link that is needed later. `None` if it leads nowhere.
fn read_link(link: &IShellLinkW) -> Option<Open> {
    let text = |units: &[u16]| {
        let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
        String::from_utf16_lossy(&units[..end])
    };
    let (mut args, mut folder) = ([0u16; 4096], [0u16; 1024]);
    let (mut file, mut number, mut long) = ([0u16; 260], 0, [0u16; 260]);
    unsafe {
        // By its item, as apps of the Store have no path.
        let list: *mut ITEMIDLIST = link.GetIDList().ok().filter(|l| !l.is_null())?;
        let item = std::slice::from_raw_parts(list as *const u8, ILGetSize(Some(list)) as usize).to_vec();
        CoTaskMemFree(Some(list.cast()));
        let _ = link.GetArguments(&mut args);
        let _ = link.GetWorkingDirectory(&mut folder);
        let icon = if link.GetIconLocation(&mut file, &mut number).is_ok() && file[0] != 0 {
            let whole = ExpandEnvironmentStringsW(PCWSTR(file.as_ptr()), Some(&mut long)) as usize;
            (1..=long.len()).contains(&whole).then(|| format!("in:{},{number}", text(&long)))
        } else {
            let there = link.GetPath(&mut file, std::ptr::null_mut(), 0).is_ok();
            Some(text(&file)).filter(|p| there && !p.is_empty())
        };
        Some(Open::Link { item, args: text(&args), folder: text(&folder), icon })
    }
}

unsafe fn name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    unsafe {
        let text = item.GetDisplayName(kind).ok()?;
        let out = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const _));
        out.filter(|t| !t.is_empty())
    }
}

fn title(link: &IShellLinkW) -> Option<String> {
    let store: IPropertyStore = link.cast().ok()?;
    let text = unsafe { store.GetValue(&TITLE) }.ok()?.to_string();
    readable(text)
}

fn readable(text: String) -> Option<String> {
    if !text.starts_with('@') {
        return Some(text).filter(|t| !t.is_empty());
    }
    // It is in a file of the app, in the language of Windows.
    let mut out = [0u16; 256];
    unsafe { SHLoadIndirectString(&HSTRING::from(text), &mut out, None) }.ok()?;
    let end = out.iter().position(|&u| u == 0)?;
    Some(String::from_utf16_lossy(&out[..end]))
}

/// The name of the file an app's own list is in: CRC-64 of its id.
fn file_of(id: &str) -> String {
    let bytes = id.to_uppercase().encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let hash = bytes.iter().fold(u64::MAX, |hash, &b| {
        (0..8).fold(hash ^ b as u64, |h, _| h >> 1 ^ if h & 1 != 0 { 0x92c6_4265_d321_39a4 } else { 0 })
    });
    format!("{hash:x}.customDestinations-ms")
}

fn own(id: &str) -> Vec<Part> {
    let folder = std::env::var_os("APPDATA").unwrap_or_default();
    let folder = std::path::Path::new(&folder).join(r"Microsoft\Windows\Recent\CustomDestinations");
    let data = std::fs::read(folder.join(file_of(id))).unwrap_or_default();
    let mut out = Vec::new();
    // It may end too early, which leaves what was before.
    let _ = read(&data, &mut out);
    out
}

/// A file with groups. The tasks come last.
fn read(data: &[u8], out: &mut Vec<Part>) -> Option<()> {
    const GROUP: u32 = 0;
    const KNOWN: u32 = 1;
    const TASKS: u32 = 2;
    unsafe {
        let stream = SHCreateMemStream(Some(data))?;
        let take = |to: &mut [u8]| {
            let mut got = 0;
            let ok = stream.Read(to.as_mut_ptr().cast(), to.len() as u32, Some(&mut got)).is_ok();
            (ok && got as usize == to.len()).then_some(())
        };
        let number = || {
            let mut b = [0u8; 4];
            take(&mut b).map(|_| u32::from_le_bytes(b))
        };
        let (_version, groups, _) = (number()?, number()?, number()?);
        for _ in 0..groups.min(50) {
            let kind = number()?;
            let mut named = String::new();
            match kind {
                GROUP => {
                    let mut len = [0u8; 2];
                    take(&mut len)?;
                    let mut text = vec![0u8; u16::from_le_bytes(len) as usize * 2];
                    take(&mut text)?;
                    let units: Vec<u16> = text.chunks_exact(2).map(|u| u16::from_le_bytes([u[0], u[1]])).collect();
                    named = readable(String::from_utf16_lossy(&units)).unwrap_or_default();
                }
                KNOWN => {
                    out.push(Part::Known(number()?));
                    number()?;
                    continue;
                }
                TASKS => {}
                _ => return None,
            }
            let mut jumps = Vec::new();
            for _ in 0..number()?.min(200) {
                let mut id = [0u8; 16];
                take(&mut id)?;
                // Something else has another length, which nobody says.
                if id == ITEM.to_bytes() {
                    let item: IShellItem = CoCreateInstance(&ITEM, None, CLSCTX_ALL).ok()?;
                    item.cast::<IPersistStream>().ok()?.Load(&stream).ok()?;
                    jumps.extend(jump_to(&item));
                    continue;
                }
                if id != LINK.to_bytes() {
                    return None;
                }
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL).ok()?;
                link.cast::<IPersistStream>().ok()?.Load(&stream).ok()?;
                // Lines between them have no title.
                if let (Some(title), Some(open)) = (title(&link), read_link(&link)) {
                    jumps.push(Jump { title, open });
                }
            }
            out.push(if kind == TASKS { Part::Tasks(jumps) } else { Part::Named(named, jumps) });
            // The end of each group.
            number()?;
        }
    }
    Some(())
}

trait Bytes {
    fn to_bytes(&self) -> [u8; 16];
}

impl Bytes for GUID {
    /// As in files.
    fn to_bytes(&self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[..4].copy_from_slice(&self.data1.to_le_bytes());
        out[4..6].copy_from_slice(&self.data2.to_le_bytes());
        out[6..8].copy_from_slice(&self.data3.to_le_bytes());
        out[8..].copy_from_slice(&self.data4);
        out
    }
}

/// The first of these that has any, read on a thread of its own: a drive or a server that does not
/// answer may keep it for minutes. `tell` first gets nothing if it takes long, and the lists once they are
/// there, with whether they are late.
pub fn read_for(ids: Vec<String>, tell: impl Fn(Lists, bool) + Send + 'static) {
    const PATIENCE: Duration = Duration::from_millis(250);
    let (done, wanted) = channel();
    thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let _ = done.send(ids.iter().map(|id| of(id)).find(|l| !l.is_empty()).unwrap_or_default());
        unsafe { CoUninitialize() };
    });
    thread::spawn(move || {
        if let Ok(lists) = wanted.recv_timeout(PATIENCE) {
            return tell(lists, false);
        }
        tell(vec![], false);
        if let Ok(lists) = wanted.recv() {
            tell(lists, true);
        }
    });
}

/// `program` is that of the app, or empty for apps of the Store.
pub fn open(jump: &Jump, program: &str) -> Result<()> {
    unsafe {
        match &jump.open {
            Open::File(path) => {
                let with = program.to_lowercase();
                let own = with.ends_with(".exe") && !with.ends_with(r"\explorer.exe");
                let (file, args) = if own { (program, format!("\"{path}\"")) } else { (&**path, String::new()) };
                let mut what = SHELLEXECUTEINFOW::default();
                let (file, args) = (HSTRING::from(file), HSTRING::from(args));
                (what.lpFile, what.lpParameters) = (PCWSTR(file.as_ptr()), PCWSTR(args.as_ptr()));
                execute(what)
            }
            Open::Link { item, args, folder, .. } => {
                let (args, folder) = (HSTRING::from(args), HSTRING::from(folder));
                let mut what = SHELLEXECUTEINFOW { fMask: SEE_MASK_IDLIST, ..Default::default() };
                (what.lpIDList, what.lpParameters) = (item.as_ptr() as *mut _, PCWSTR(args.as_ptr()));
                if !folder.is_empty() {
                    what.lpDirectory = PCWSTR(folder.as_ptr());
                }
                execute(what)
            }
        }
    }
}

unsafe fn execute(mut what: SHELLEXECUTEINFOW) -> Result<()> {
    what.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    what.nShow = SW_SHOWNORMAL.0;
    // The thread it is on may end right after.
    what.fMask |= SEE_MASK_NOASYNC;
    unsafe { ShellExecuteExW(&mut what) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_file_of_an_app() {
        assert_eq!(file_of("Microsoft.Windows.Explorer"), "f01b4d95cf55d32a.customDestinations-ms");
        let mut out = vec![];
        assert!(read(&[], &mut out).is_none());
        assert!(read(&[2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0], &mut out).is_none() && out.is_empty());
        // One that Windows fills, and an empty one with the name "Hé".
        let mut file = [2u32, 2, 0, 1, 2, 0].map(u32::to_le_bytes).concat();
        file.extend([0, 0, 0, 0, 2, 0, b'H', 0, 0xe9, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(read(&file, &mut out).is_some());
        assert!(matches!(&out[..], [Part::Known(2), Part::Named(n, j)] if n == "Hé" && j.is_empty()));
        assert_eq!(LINK.to_bytes()[..4], [0x01, 0x14, 0x02, 0x00]);
    }

    #[test]
    fn does_not_wait_forever() {
        let (told, heard) = channel();
        read_for(vec!["Turbo.Walnut.Nobody".into()], move |lists, _| drop(told.send(lists)));
        assert_eq!(heard.recv_timeout(Duration::from_secs(20)), Ok(vec![]));
    }

    /// Counts only: the names are nobody's business.
    #[test]
    #[ignore = "reads the jump lists of this computer"]
    fn reads_jump_lists() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        for app in crate::apps::list() {
            let j = of(&app.id);
            if !j.is_empty() {
                println!("{}: {:?}", app.title, j.iter().map(|(n, g)| (n, g.len())).collect::<Vec<_>>());
            }
        }
    }
}
