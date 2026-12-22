//! Jump lists: what was opened last with an app, and what else it offers. Windows and the apps
//! themselves keep these; nothing of them is written down here.

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::{IObjectArray, ITEMIDLIST};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::*;

const MOST: u32 = 8;
const LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
const TITLE: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xf29f85e0_4ff9_1068_ab91_08002b27b3d9), pid: 2 };

#[derive(Clone)]
pub enum Open {
    /// A file or folder, with the app.
    File(String),
    Link(IShellLinkW),
}

#[derive(Clone)]
pub struct Jump {
    pub title: String,
    pub open: Open,
}

#[derive(Default)]
pub struct Jumps {
    pub recent: Vec<Jump>,
    pub tasks: Vec<Jump>,
}

/// Of an app, by its id. COM has to be initialised.
pub fn of(id: &str) -> Jumps {
    Jumps { recent: recent(id).unwrap_or_default(), tasks: tasks(id) }
}

fn recent(id: &str) -> Result<Vec<Jump>> {
    let mut out = Vec::new();
    unsafe {
        let lists: IApplicationDocumentLists = CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_ALL)?;
        lists.SetAppID(&HSTRING::from(id))?;
        let list: IObjectArray = lists.GetList(ADLT_RECENT, MOST)?;
        for i in 0..list.GetCount()? {
            if let Ok(item) = list.GetAt::<IShellItem>(i) {
                let (Some(title), Some(path)) =
                    (name(&item, SIGDN_NORMALDISPLAY), name(&item, SIGDN_DESKTOPABSOLUTEPARSING))
                else {
                    continue;
                };
                out.push(Jump { title, open: Open::File(path) });
            } else if let Ok(link) = list.GetAt::<IShellLinkW>(i)
                && let Some(title) = title(&link)
            {
                out.push(Jump { title, open: Open::Link(link) });
            }
        }
    }
    Ok(out)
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

fn tasks(id: &str) -> Vec<Jump> {
    let folder = std::env::var_os("APPDATA").unwrap_or_default();
    let folder = std::path::Path::new(&folder).join(r"Microsoft\Windows\Recent\CustomDestinations");
    let data = std::fs::read(folder.join(file_of(id))).unwrap_or_default();
    read_tasks(&data).unwrap_or_default()
}

/// The part of the file with tasks. It has groups of files too, which come first.
fn read_tasks(data: &[u8]) -> Option<Vec<Jump>> {
    const GROUP: u32 = 0;
    const KNOWN: u32 = 1;
    const TASKS: u32 = 2;
    let mut out = Vec::new();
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
            match kind {
                GROUP => {
                    let mut len = [0u8; 2];
                    take(&mut len)?;
                    take(&mut vec![0u8; u16::from_le_bytes(len) as usize * 2])?;
                }
                KNOWN => {
                    number()?;
                    number()?;
                    continue;
                }
                TASKS => {}
                _ => return Some(out),
            }
            for _ in 0..number()?.min(200) {
                let mut id = [0u8; 16];
                take(&mut id)?;
                // Something else has another length, which nobody says.
                if id != LINK.to_bytes() {
                    return Some(out);
                }
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL).ok()?;
                link.cast::<IPersistStream>().ok()?.Load(&stream).ok()?;
                // Lines between them have no title.
                if kind == TASKS
                    && let Some(title) = title(&link)
                {
                    out.push(Jump { title, open: Open::Link(link) });
                }
            }
            // The end of each group.
            number()?;
        }
    }
    Some(out)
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
            Open::Link(link) => {
                // By its item, as apps of the Store have no path.
                let item: *mut ITEMIDLIST = link.GetIDList()?;
                let (mut args, mut folder) = ([0u16; 4096], [0u16; 1024]);
                let _ = link.GetArguments(&mut args);
                let _ = link.GetWorkingDirectory(&mut folder);
                let mut what = SHELLEXECUTEINFOW { fMask: SEE_MASK_IDLIST, ..Default::default() };
                (what.lpIDList, what.lpParameters) = (item.cast(), PCWSTR(args.as_ptr()));
                if folder[0] != 0 {
                    what.lpDirectory = PCWSTR(folder.as_ptr());
                }
                let done = execute(what);
                CoTaskMemFree(Some(item.cast()));
                done
            }
        }
    }
}

unsafe fn execute(mut what: SHELLEXECUTEINFOW) -> Result<()> {
    what.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    what.nShow = SW_SHOWNORMAL.0;
    unsafe { ShellExecuteExW(&mut what) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_file_of_an_app() {
        assert_eq!(file_of("Microsoft.Windows.Explorer"), "f01b4d95cf55d32a.customDestinations-ms");
        assert!(read_tasks(&[]).is_none() && read_tasks(&[2, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]).is_none());
        assert_eq!(LINK.to_bytes()[..4], [0x01, 0x14, 0x02, 0x00]);
    }

    /// Counts only: the names are nobody's business.
    #[test]
    #[ignore = "reads the jump lists of this computer"]
    fn reads_jump_lists() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        for app in crate::apps::list() {
            let j = of(&app.id);
            if j.recent.len() + j.tasks.len() > 0 {
                println!(
                    "{}: {} recent, tasks {:?}",
                    app.title,
                    j.recent.len(),
                    j.tasks.iter().map(|t| &t.title).collect::<Vec<_>>()
                );
            }
        }
    }
}
