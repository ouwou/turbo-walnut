//! How bright the screens are: the one of a laptop, and others by their cable.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::mpsc::{Sender, channel};
use std::thread;

use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    /// The screen, or `BUILT_IN`.
    pub id: isize,
    pub name: String,
    pub level: f32,
}

const BUILT_IN: isize = 0;
const SUPPORTED: u32 = 0x0023_0494;
const QUERY: u32 = 0x0023_0498;
const SET: u32 = 0x0023_049C;
/// Plugged in, and on battery.
const BOTH: u8 = 3;

/// Those that can be changed. Asking a screen takes some 50 ms, so not on the thread of a window.
pub fn read() -> Vec<Light> {
    let mut out: Vec<(isize, f32)> = Vec::new();
    if let Some(level) = Laptop::open().and_then(|l| l.level()) {
        out.push((BUILT_IN, level));
    }
    let known = screens().into_iter().filter_map(|id| {
        Some((id, {
            let screen = Outside::open(id)?;
            // Some do not always hear it the first time.
            screen.range().or_else(|| screen.range())?.level()
        }))
    });
    out.extend(known);
    let many = out.len() > 1;
    let name = |n: usize| if many { format!("Brightness {}", n + 1) } else { "Brightness".into() };
    out.into_iter().enumerate().map(|(n, (id, level))| Light { id, name: name(n), level }).collect()
}

/// Returns at once. While a slider moves, only the last of what is wanted is sent to the screen.
pub fn set(id: isize, level: f32) {
    static TO: OnceLock<Sender<(isize, f32)>> = OnceLock::new();
    let to = TO.get_or_init(|| {
        let (to, wanted) = channel::<(isize, f32)>();
        thread::spawn(move || {
            while let Ok((id, level)) = wanted.recv() {
                let mut last = HashMap::from([(id, level)]);
                last.extend(wanted.try_iter());
                for (id, level) in last {
                    change(id, level.clamp(0.0, 1.0));
                }
            }
        });
        to
    });
    let _ = to.send((id, level));
}

fn change(id: isize, level: f32) -> Option<()> {
    if id == BUILT_IN {
        return Laptop::open()?.set(level);
    }
    let screen = Outside::open(id)?;
    let value = screen.range()?.value(level);
    (unsafe { SetMonitorBrightness(screen.0.hPhysicalMonitor, value) } != 0).then_some(())
}

fn screens() -> Vec<isize> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, all: LPARAM) -> BOOL {
        unsafe { (*(all.0 as *mut Vec<isize>)).push(m.0 as isize) };
        TRUE
    }
    let mut all: Vec<isize> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut all as isize)) };
    all
}

/// What a screen counts in.
#[derive(Clone, Copy, Debug)]
struct Range {
    least: u32,
    now: u32,
    most: u32,
}

impl Range {
    fn level(self) -> f32 {
        self.now.saturating_sub(self.least) as f32 / (self.most.saturating_sub(self.least)).max(1) as f32
    }

    fn value(self, level: f32) -> u32 {
        self.least + (self.most.saturating_sub(self.least) as f32 * level).round() as u32
    }
}

/// One at the end of a cable.
struct Outside(PHYSICAL_MONITOR);

impl Outside {
    fn open(id: isize) -> Option<Self> {
        let screen = HMONITOR(id as _);
        let mut count = 0;
        unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(screen, &mut count) }.ok()?;
        let mut all = vec![PHYSICAL_MONITOR::default(); count as usize];
        unsafe { GetPhysicalMonitorsFromHMONITOR(screen, &mut all) }.ok()?;
        // All of them are closed again, though more than one only happens with copies of a picture.
        let mut all: Vec<Self> = all.into_iter().map(Self).collect();
        (!all.is_empty()).then(|| all.swap_remove(0))
    }

    fn range(&self) -> Option<Range> {
        let mut r = Range { least: 0, now: 0, most: 0 };
        let done = unsafe { GetMonitorBrightness(self.0.hPhysicalMonitor, &mut r.least, &mut r.now, &mut r.most) } != 0;
        (done && r.most > r.least).then_some(r)
    }
}

impl Drop for Outside {
    fn drop(&mut self) {
        let _ = unsafe { DestroyPhysicalMonitor(self.0.hPhysicalMonitor) };
    }
}

struct Laptop(HANDLE);

impl Laptop {
    fn open() -> Option<Self> {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let access = (GENERIC_READ | GENERIC_WRITE).0;
        let flags = FILE_FLAGS_AND_ATTRIBUTES::default();
        unsafe { CreateFileW(w!(r"\\.\LCD"), access, share, None, OPEN_EXISTING, flags, None) }.ok().map(Self)
    }

    fn ask(&self, what: u32, with: &[u8], answer: &mut [u8]) -> Option<usize> {
        let mut got = 0;
        let to = (!answer.is_empty()).then_some(answer.as_mut_ptr() as *mut c_void);
        let from = (!with.is_empty()).then_some(with.as_ptr() as *const c_void);
        let (wide, room) = (with.len() as u32, answer.len() as u32);
        unsafe { DeviceIoControl(self.0, what, from, wide, to, room, Some(&mut got), None) }.ok()?;
        Some(got as usize)
    }

    /// From 0 to 100, the darkest first.
    fn steps(&self) -> Option<Vec<u8>> {
        let mut all = [0; 256];
        let count = self.ask(SUPPORTED, &[], &mut all)?;
        let mut steps = all.get(..count)?.to_vec();
        steps.sort();
        (steps.len() > 1).then_some(steps)
    }

    fn level(&self) -> Option<f32> {
        self.steps()?;
        let mut now = [0; 3];
        self.ask(QUERY, &[], &mut now)?;
        let [_, plugged, battery] = now;
        let mut power = windows::Win32::System::Power::SYSTEM_POWER_STATUS::default();
        let _ = unsafe { windows::Win32::System::Power::GetSystemPowerStatus(&mut power) };
        Some(if power.ACLineStatus == 0 { battery } else { plugged } as f32 / 100.0)
    }

    fn set(&self, level: f32) -> Option<()> {
        let value = nearest(&self.steps()?, level)?;
        self.ask(SET, &[BOTH, value, value], &mut []).map(|_| ())
    }
}

impl Drop for Laptop {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn nearest(steps: &[u8], level: f32) -> Option<u8> {
    let wanted = (level * 100.0).round() as i32;
    steps.iter().copied().min_by_key(|&s| (s as i32 - wanted).abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_what_a_screen_counts_in() {
        let r = Range { least: 20, now: 60, most: 100 };
        assert_eq!((r.level(), r.value(0.0), r.value(0.5), r.value(1.0)), (0.5, 20, 60, 100));
        assert_eq!((nearest(&[0, 10, 40, 100], 0.3), nearest(&[], 0.3)), (Some(40), None));
    }

    #[test]
    #[ignore = "asks the screens of this computer"]
    fn reads_the_screens() {
        let start = std::time::Instant::now();
        let all = read();
        println!("{} can be changed, asked in {:?}", all.len(), start.elapsed());
        assert!(all.iter().all(|l| (0.0..=1.0).contains(&l.level)));
    }
}
