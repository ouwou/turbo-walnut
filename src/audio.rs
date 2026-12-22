//! The spectrum of whatever the computer plays, for visualizers. Sound is only looked at while
//! the window is open, and never kept.

use std::f32::consts::PI;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

pub const BANDS: usize = 64;
const SIZE: usize = 2048;

pub struct Audio {
    levels: Arc<Mutex<[f32; BANDS]>>,
    on: Arc<AtomicBool>,
    thread: thread::JoinHandle<()>,
}

impl Audio {
    pub fn new() -> Self {
        let levels = Arc::new(Mutex::new([0.0; BANDS]));
        let on = Arc::new(AtomicBool::new(false));
        let (to, wanted) = (levels.clone(), on.clone());
        let thread = thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            loop {
                while !wanted.load(Ordering::Relaxed) {
                    thread::park();
                }
                // No sound device, or it went away: try again a bit later.
                if listen(&wanted, &to).is_err() {
                    *to.lock().unwrap() = [0.0; BANDS];
                    thread::park_timeout(Duration::from_secs(1));
                }
            }
        });
        Self { levels, on, thread }
    }

    pub fn listen(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
        self.thread.thread().unpark();
    }

    /// From 0 to 1, low sounds first.
    pub fn levels(&self) -> [f32; BANDS] {
        *self.levels.lock().unwrap()
    }
}

fn listen(wanted: &AtomicBool, to: &Mutex<[f32; BANDS]>) -> windows::core::Result<()> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = client.GetMixFormat()?;
        let (channels, rate, bits) = ((*format).nChannels as usize, (*format).nSamplesPerSec, (*format).wBitsPerSample);
        let started =
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, format, None);
        CoTaskMemFree(Some(format as *const _));
        started?;
        if bits != 32 || channels == 0 {
            return Err(windows::core::Error::from(AUDCLNT_E_UNSUPPORTED_FORMAT));
        }
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let mut sound = vec![0.0f32; SIZE];
        let mut heard = Instant::now();
        while wanted.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(16));
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    sound.extend(std::iter::repeat_n(0.0, frames as usize));
                } else {
                    let all = std::slice::from_raw_parts(data as *const f32, frames as usize * channels);
                    sound.extend(all.chunks_exact(channels).map(|c| c.iter().sum::<f32>() / channels as f32));
                }
                capture.ReleaseBuffer(frames)?;
                heard = Instant::now();
            }
            // Nothing comes at all while nothing plays.
            if heard.elapsed() > Duration::from_millis(100) {
                sound.extend([0.0; 512]);
            }
            sound.drain(..sound.len() - SIZE);
            let new = spectrum(&sound, rate as f32);
            let mut levels = to.lock().unwrap();
            for (level, new) in levels.iter_mut().zip(new) {
                *level = if new > *level { *level + (new - *level) * 0.6 } else { (*level - 0.035).max(new) };
            }
        }
        client.Stop()?;
        *to.lock().unwrap() = [0.0; BANDS];
        Ok(())
    }
}

fn spectrum(sound: &[f32], rate: f32) -> [f32; BANDS] {
    let window = |i: usize| 0.5 - 0.5 * (2.0 * PI * i as f32 / SIZE as f32).cos();
    let mut re: Vec<f32> = sound.iter().enumerate().map(|(i, s)| s * window(i)).collect();
    let mut im = vec![0.0; SIZE];
    fft(&mut re, &mut im);
    let power = |i: usize| (re[i] * re[i] + im[i] * im[i]).sqrt() / (SIZE as f32 / 4.0);
    let (low, high) = (40.0f32, 16_000.0f32.min(rate / 2.0));
    let bin = |band: usize| low * (high / low).powf(band as f32 / BANDS as f32) * SIZE as f32 / rate;
    std::array::from_fn(|band| {
        let first = (bin(band) as usize).clamp(1, SIZE / 2 - 1);
        let last = (bin(band + 1) as usize).clamp(first, SIZE / 2 - 1);
        let most = (first..=last).map(power).fold(0.0, f32::max);
        // High sounds are quieter, but should be seen as well.
        let decibels = 20.0 * (most + 1e-7).log10() + band as f32 * 0.35;
        ((decibels + 62.0) / 58.0).clamp(0.0, 1.0)
    })
}

fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (sin, cos) = (-2.0 * PI * k as f32 / len as f32).sin_cos();
                let (a, b) = (start + k, start + k + len / 2);
                let (r, i) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                (re[b], im[b]) = (re[a] - r, im[a] - i);
                (re[a], im[a]) = (re[a] + r, im[a] + i);
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_one_peak() {
        let tone = |hz: f32| -> Vec<f32> { (0..SIZE).map(|i| (2.0 * PI * hz * i as f32 / 48_000.0).sin()).collect() };
        let peak = |hz| {
            let s = spectrum(&tone(hz), 48_000.0);
            (0..BANDS).max_by(|&a, &b| s[a].total_cmp(&s[b])).unwrap()
        };
        assert!(peak(200.0) < peak(1000.0) && peak(1000.0) < peak(6000.0));
        assert_eq!(spectrum(&vec![0.0; SIZE], 48_000.0), [0.0; BANDS]);
    }
}
