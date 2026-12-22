//! How busy the computer is.

use std::collections::VecDeque;

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

/// Looks that are kept, one a second.
const KEPT: usize = 60;

#[derive(Default)]
pub struct Meter {
    before: Option<[u64; 3]>,
    /// The processor, from 0 to 1. The newest last.
    pub past: VecDeque<f32>,
    /// The part of the memory that is in use, and all of it in bytes.
    pub memory: f32,
    pub room: u64,
}

impl Meter {
    /// Once a second.
    pub fn look(&mut self) {
        let mut times = [FILETIME::default(); 3];
        let [idle, kernel, user] = &mut times;
        if unsafe { GetSystemTimes(Some(idle), Some(kernel), Some(user)) }.is_ok() {
            let now = times.map(|t| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64);
            if let Some(before) = self.before.replace(now) {
                self.past.push_back(busy(before, now));
                if self.past.len() > KEPT {
                    self.past.pop_front();
                }
            }
        }
        let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if unsafe { GlobalMemoryStatusEx(&mut memory) }.is_ok() {
            (self.memory, self.room) = (memory.dwMemoryLoad as f32 / 100.0, memory.ullTotalPhys);
        }
    }

    pub fn processor(&self) -> f32 {
        self.past.back().copied().unwrap_or(0.0)
    }

    pub fn about(&self) -> String {
        let room = self.room as f32 / (1u64 << 30) as f32;
        format!(
            "Processor {:.0} %\nMemory {:.0} %, {:.1} of {:.0} GB",
            self.processor() * 100.0,
            self.memory * 100.0,
            room * self.memory,
            room
        )
    }
}

/// Of idle, kernel and user time. That of the kernel has the idle time in it.
fn busy(before: [u64; 3], now: [u64; 3]) -> f32 {
    let [idle, kernel, user] = std::array::from_fn(|i| now[i].saturating_sub(before[i]) as f32);
    if kernel + user > 0.0 { (1.0 - idle / (kernel + user)).clamp(0.0, 1.0) } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_what_is_not_idle() {
        assert_eq!(busy([0; 3], [50, 60, 40]), 0.5);
        assert_eq!((busy([1; 3], [1; 3]), busy([0; 3], [100, 100, 0])), (0.0, 0.0));
        let mut m = Meter::default();
        (0..100).for_each(|_| m.look());
        assert!(m.past.len() <= KEPT && m.room > 0 && (0.0..=1.0).contains(&m.memory));
    }
}
