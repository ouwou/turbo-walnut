//! The programs that run, to end those that do not do so themselves.

use std::collections::BTreeMap;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::*;

/// Parts of Windows that come back at once or take the desktop with them, and this program.
const NOT_THESE: [&str; 18] = [
    "applicationframehost",
    "audiodg",
    "conhost",
    "csrss",
    "ctfmon",
    "dllhost",
    "dwm",
    "explorer",
    "fontdrvhost",
    "runtimebroker",
    "searchapp",
    "shellexperiencehost",
    "sihost",
    "startmenuexperiencehost",
    "svchost",
    "taskhostw",
    "textinputhost",
    "turbo-walnut",
];

fn processes() -> Vec<(String, u32)> {
    let mut out = Vec::new();
    unsafe {
        let mut own = 0;
        let _ = ProcessIdToSessionId(std::process::id(), &mut own);
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(all, &mut entry).is_ok();
        while more {
            let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let file = String::from_utf16_lossy(&entry.szExeFile[..end]);
            let name = file.strip_suffix(".exe").or(file.strip_suffix(".EXE")).unwrap_or(&file);
            let mut session = u32::MAX;
            let _ = ProcessIdToSessionId(entry.th32ProcessID, &mut session);
            if session == own && !NOT_THESE.contains(&&*name.to_lowercase()) {
                out.push((name.to_string(), entry.th32ProcessID));
            }
            more = Process32NextW(all, &mut entry).is_ok();
        }
        let _ = CloseHandle(all);
    }
    out
}

/// What may be ended, and how many processes each has.
pub fn programs() -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for (name, id) in processes() {
        // Those of the administrator are not offered, as it would not work.
        if let Ok(process) = unsafe { OpenProcess(PROCESS_TERMINATE, false, id) } {
            let _ = unsafe { CloseHandle(process) };
            *out.entry(name).or_default() += 1;
        }
    }
    out
}

/// Ends all processes of a program, and is true if none is left that could not be.
pub fn end(program: &str) -> bool {
    let mut all = true;
    for (_, id) in processes().into_iter().filter(|p| p.0 == program) {
        unsafe {
            // Often gone already, together with the first one.
            if let Ok(process) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, id) {
                all &= TerminateProcess(process, 1).is_ok() || WaitForSingleObject(process, 0).0 == 0;
                let _ = CloseHandle(process);
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn ends_only_what_it_is_told_to() {
        assert!(programs().keys().all(|p| !NOT_THESE.contains(&&*p.to_lowercase())));
        // A program nobody else has.
        let folder = std::env::temp_dir().join(format!("walnut-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let name = format!("walnut-test-{}", std::process::id());
        let program = folder.join(format!("{name}.exe"));
        std::fs::copy(r"C:\Windows\System32\ping.exe", &program).unwrap();
        let run = || {
            let mut command = Command::new(&program);
            command.args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap()
        };
        let mut both = [run(), run()];
        assert_eq!(programs().get(&name), Some(&2));
        assert!(end(&name));
        assert!(both.iter_mut().all(|p| !p.wait().unwrap().success()));
        assert_eq!(programs().get(&name), None);
        let _ = std::fs::remove_dir_all(folder);
    }
}
