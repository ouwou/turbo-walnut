//! Puts Turbo Walnut on a computer and takes it away again. All of it is for the user who runs it, so
//! nobody has to be an administrator.

use std::error::Error;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, FOLDERID_Programs};
use windows::Win32::UI::Shell::{IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

use crate::{apps, home, issai, window};

type Outcome<T> = std::result::Result<T, Box<dyn Error>>;

const KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\TurboWalnut");
/// What Windows knows files of skins by.
const ENDING: PCWSTR = w!(r"Software\Classes\.walnut");
const SKIN: PCWSTR = w!(r"Software\Classes\TurboWalnut.Skin");

pub fn known(id: &GUID) -> Outcome<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let out = PathBuf::from(path.to_string()?);
        CoTaskMemFree(Some(path.0 as *const _));
        Ok(out)
    }
}

fn program() -> Outcome<PathBuf> {
    Ok(known(&FOLDERID_LocalAppData)?.join(r"Programs\Turbo Walnut\turbo-walnut.exe"))
}

fn shortcut() -> Outcome<PathBuf> {
    Ok(known(&FOLDERID_Programs)?.join("Turbo Walnut.lnk"))
}

/// One that was downloaded is called that.
pub fn is_setup() -> bool {
    let name = std::env::current_exe().ok().and_then(|e| Some(e.file_stem()?.to_string_lossy().to_lowercase()));
    name.is_some_and(|n| n.contains("setup"))
}

fn ask(text: PCWSTR, kind: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe { MessageBoxW(None, text, w!("Turbo Walnut"), kind | MB_SETFOREGROUND) }
}

pub fn install_and_ask() -> Outcome<()> {
    let text = w!("Install Turbo Walnut?\n\nIt replaces the taskbar and Start menu until you quit or uninstall it.");
    if ask(text, MB_YESNO | MB_ICONQUESTION) != IDYES {
        return Ok(());
    }
    let with_windows = ask(w!("Start Turbo Walnut with Windows?"), MB_YESNO | MB_ICONQUESTION) == IDYES;
    install(with_windows)
}

/// Also over an older one. Its settings stay.
pub fn install(with_windows: bool) -> Outcome<()> {
    let to = program()?;
    let from = std::env::current_exe()?;
    std::fs::create_dir_all(to.parent().ok_or("nowhere to install to")?)?;
    let (old, new) = (to.with_extension("old"), to.with_extension("new"));
    let replaces = to.exists() && !same(&from, &to);
    if !same(&from, &to) {
        // Before the old one is ended: whatever starts Turbo Walnut from here on starts the new one. A
        // program can be renamed while it runs, only not deleted.
        std::fs::copy(&from, &new)?;
        if replaces {
            retry(|| std::fs::rename(&to, &old))?;
        }
        if let Err(e) = std::fs::rename(&new, &to) {
            let _ = std::fs::rename(&old, &to);
            return Err(e.into());
        }
    }
    let swap = || stop_running().map_err(|e| e.to_string()).and_then(|()| start(&to));
    let mut started = swap();
    for _ in 0..3 {
        // One that was just being started when its file was renamed is still the old one.
        if started.is_ok() || running().is_none_or(|p| p.eq_ignore_ascii_case(&to.to_string_lossy())) {
            break;
        }
        started = swap();
    }
    if let Err(why) = started {
        if !replaces {
            return Err(format!("Turbo Walnut did not start: {why}.").into());
        }
        let _ = stop_running();
        retry(|| std::fs::rename(&to, &new))?;
        std::fs::rename(&old, &to)?;
        let _ = start(&to);
        let _ = retry(|| std::fs::remove_file(&new));
        return Err(format!(
            "The new version of Turbo Walnut did not start, so the previous version was restored: {why}."
        )
        .into());
    }
    if replaces {
        // The process that watches over the old one needs a moment to end.
        let _ = retry(|| std::fs::remove_file(&old));
    }
    // It always leads to the same place, and a Turbo Walnut that reads it would be in the way.
    if !shortcut()?.exists() {
        write_shortcut(&to)?;
    }
    let size = std::fs::metadata(&to)?.len() / 1024;
    let quoted = format!("\"{}\"", to.display());
    let texts = [
        (w!("DisplayName"), "Turbo Walnut".to_string()),
        (w!("DisplayVersion"), env!("CARGO_PKG_VERSION").into()),
        (w!("DisplayIcon"), to.display().to_string()),
        (w!("InstallLocation"), to.parent().unwrap_or(&to).display().to_string()),
        (w!("UninstallString"), format!("{quoted} --uninstall")),
        (w!("QuietUninstallString"), format!("{quoted} --uninstall --quiet")),
    ];
    for (name, text) in texts {
        write_text(KEY, name, &text)?;
    }
    // Opens skins that others made.
    write_text(ENDING, PCWSTR::null(), "TurboWalnut.Skin")?;
    write_text(SKIN, PCWSTR::null(), "Turbo Walnut skin")?;
    write_text(w!(r"Software\Classes\TurboWalnut.Skin\DefaultIcon"), PCWSTR::null(), &quoted)?;
    let command = format!("{quoted} \"%1\"");
    write_text(w!(r"Software\Classes\TurboWalnut.Skin\shell\open\command"), PCWSTR::null(), &command)?;
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    for (name, number) in [(w!("EstimatedSize"), size as u32), (w!("NoModify"), 1), (w!("NoRepair"), 1)] {
        let number = Some(&raw const number as *const _);
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, KEY, name, REG_DWORD.0, number, 4) }.ok()?;
    }
    if with_windows {
        apps::start_with_windows(Some(&to))?;
    }
    Ok(())
}

fn write_text(key: PCWSTR, name: PCWSTR, text: &str) -> Result<()> {
    let text = HSTRING::from(text);
    let size = (text.len() as u32 + 1) * 2;
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(text.as_ptr().cast()), size) }.ok()
}

/// Returns once it is there and answers, or says why it is not.
fn start(program: &Path) -> std::result::Result<(), String> {
    let folder = program.parent().unwrap_or(program);
    let mut process = Command::new(program).current_dir(folder).spawn().map_err(|e| e.to_string())?;
    let mut ended = 0;
    for _ in 0..400 {
        std::thread::sleep(Duration::from_millis(50));
        if answers(program) {
            return Ok(());
        }
        if let Ok(Some(code)) = process.try_wait() {
            // Right after signing in, Windows may have started another one at the same moment.
            ended += 1;
            if ended > 20 {
                return Err(format!("it ended with {code}"));
            }
        }
    }
    let _ = process.kill();
    Err("it did not answer in time".into())
}

/// The program of the Turbo Walnut that runs.
fn running() -> Option<String> {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(FindWindowW(w!("TurboWalnut"), None).ok()?, Some(&mut id)) };
    apps::program_of_process(id)
}

/// Whether the Turbo Walnut that runs is this program, and ready.
fn answers(program: &Path) -> bool {
    unsafe {
        let Ok(window) = FindWindowW(w!("TurboWalnut"), None) else { return false };
        let mut answer = 0;
        let (none, wait) = (LPARAM(0), SMTO_ABORTIFHUNG);
        let got = SendMessageTimeoutW(window, window::WM_READY, WPARAM(0), none, wait, 500, Some(&mut answer));
        let this = running().is_some_and(|p| p.eq_ignore_ascii_case(&program.to_string_lossy()));
        got.0 != 0 && answer != 0 && this
    }
}

pub fn uninstall(quiet: bool) -> Outcome<()> {
    if !quiet
        && ask(
            w!("Uninstall Turbo Walnut? The Windows taskbar and Start menu will be restored."),
            MB_YESNO | MB_ICONQUESTION,
        ) != IDYES
    {
        return Ok(());
    }
    let text = w!("Also delete your settings, custom skins and search history?");
    let all = !quiet && ask(text, MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES;
    stop_running()?;
    let _ = apps::start_with_windows(None);
    crate::update::clean();
    let _ = std::fs::remove_file(shortcut()?);
    let program = program()?;
    issai::no_more_pins(&program);
    for key in [KEY, ENDING, SKIN] {
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key) };
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    if all {
        let _ = std::fs::remove_dir_all(home());
    }
    if program.exists() {
        // A program cannot delete itself while it runs. The folder only goes if nothing else is in it.
        let folder = program.parent().unwrap_or(&program);
        let line = format!(
            "/d /c \"for /l %i in (1,1,20) do @if exist \"{0}\" (del /q \"{0}\" 2>nul & if exist \"{0}\" ping -n 2 127.0.0.1 >nul) & rmdir \"{1}\"\"",
            program.display(),
            folder.display()
        );
        let mut command = Command::new("cmd.exe");
        command.raw_arg(line).current_dir(std::env::temp_dir()).creation_flags(CREATE_NO_WINDOW.0).spawn()?;
    }
    if !quiet {
        ask(w!("Turbo Walnut was uninstalled."), MB_OK | MB_ICONINFORMATION);
    }
    Ok(())
}

fn same(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn retry(mut f: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    for _ in 0..100 {
        if f().is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    f()
}

/// Lets it bring the taskbar back by itself, and waits for that.
fn stop_running() -> Outcome<()> {
    unsafe {
        let Ok(window) = FindWindowW(w!("TurboWalnut"), None) else { return Ok(()) };
        let mut id = 0;
        GetWindowThreadProcessId(window, Some(&mut id));
        let process = OpenProcess(PROCESS_SYNCHRONIZE, false, id)?;
        PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0))?;
        let ended = WaitForSingleObject(process, 10_000) == WAIT_OBJECT_0;
        let _ = CloseHandle(process);
        if ended { Ok(()) } else { Err("The running copy of Turbo Walnut could not be closed".into()) }
    }
}

fn write_shortcut(to: &Path) -> Outcome<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL)?;
        link.SetPath(&HSTRING::from(to))?;
        link.SetWorkingDirectory(&HSTRING::from(to.parent().unwrap_or(to)))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(&*shortcut()?), true)?;
    }
    Ok(())
}
