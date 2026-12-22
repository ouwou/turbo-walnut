//! Small pictures of skins for the settings: the taskbar with the menu over it, and nothing in them
//! that is of this computer.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use windows::Win32::System::Com::*;

use crate::apps::Picture;
use crate::audio::BANDS;
use crate::paint::{Now, Painter, Task, View};
use crate::panel::joined;
use crate::results::{Action, Item};
use crate::shape::Shape;
use crate::side::{Edge, pack};
use crate::skin::{self, Skin};
use crate::tweak::Tweak;

/// How high they are, compared to how wide.
pub const HIGH: f32 = 0.62;
/// How wide the screen in them is, if the taskbar is as wide as that.
const SCREEN: f32 = 1280.0;
/// The same for a bar, of which one would see little otherwise.
const BAR_SCREEN: f32 = 1200.0;
const BAR_PART: f32 = 700.0;
const IDLE: Duration = Duration::from_millis(700);
/// From the top to the bottom of the desktop: blue, green, red.
const DESKTOP: [[f32; 3]; 2] = [[122.0, 96.0, 70.0], [74.0, 52.0, 38.0]];

#[derive(Clone)]
pub struct Wanted {
    pub name: String,
    pub id: String,
    pub tweak: Tweak,
    pub shape: Shape,
    /// In pixels.
    pub wide: u32,
}

/// Paints one after the other until nobody wants any more. Of several with the same name, only the last.
pub fn paint_all(wanted: Receiver<Wanted>, done: Sender<(String, Picture)>, tell: impl Fn()) {
    let there = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    // What it paints with is only there while something is wanted, as that is a lot.
    while let Ok(first) = wanted.recv() {
        let Ok(painter) = ready() else { break };
        if !paint_with(painter, first, &wanted, &done, &tell) {
            break;
        }
        give_back();
    }
    if there.is_ok() {
        unsafe { CoUninitialize() };
    }
    give_back();
}

/// Heaps keep what was in use, in case it is needed again. This much is not.
pub fn give_back() {
    use windows::Win32::System::Memory::*;
    // A HEAP_OPTIMIZE_RESOURCES_INFORMATION: its version, and no flags.
    let all = [1u32, 0];
    let size = size_of_val(&all);
    let _ = unsafe { HeapSetInformation(None, HeapOptimizeResources, Some((&raw const all).cast()), size) };
}

/// With the made-up apps.
fn ready() -> windows::core::Result<Painter> {
    let mut painter = Painter::alone()?;
    for (i, color) in ICONS.into_iter().enumerate() {
        painter.add_icon(i.to_string(), Some(icon(color)));
        painter.add_icon(format!(r"shell:AppsFolder\{i}"), Some(icon(color)));
    }
    Ok(painter)
}

/// Until nothing was wanted for a while. False if nobody can want anything any more.
fn paint_with(
    mut painter: Painter,
    first: Wanted,
    wanted: &Receiver<Wanted>,
    done: &Sender<(String, Picture)>,
    tell: &impl Fn(),
) -> bool {
    let mut waiting = vec![first];
    loop {
        if waiting.is_empty() {
            match wanted.recv_timeout(IDLE) {
                Ok(w) => waiting.push(w),
                Err(why) => return why == RecvTimeoutError::Timeout,
            }
        }
        while let Ok(w) = wanted.try_recv() {
            waiting.retain(|o| o.name != w.name);
            waiting.push(w);
        }
        // What was asked for last is what somebody is waiting for, and there is only one of that.
        let at = waiting.iter().position(|w| w.wide > 400).unwrap_or(0);
        let next = waiting.remove(at);
        if let Some(picture) = paint(&mut painter, &next) {
            if done.send((next.name, picture)).is_err() {
                return false;
            }
            tell();
        }
    }
}

fn paint(painter: &mut Painter, of: &Wanted) -> Option<Picture> {
    painter.skin_changed();
    let bar = of.id.strip_prefix("bar:");
    let skin = match bar {
        Some(id) => skin::load_bar(id, &of.tweak).ok()?,
        None => skin::load_as(&of.id, &of.tweak, &of.shape).ok()?,
    };
    let (width, height) = (of.wide, (of.wide as f32 * HIGH) as u32);
    let pixel = |i: u32| {
        let y = (i / width) as f32 / height as f32;
        let part = |c: usize| (DESKTOP[0][c] + (DESKTOP[1][c] - DESKTOP[0][c]) * y) as u8;
        [part(0), part(1), part(2), 255]
    };
    let mut out = Picture { width, height, pixels: (0..width * height).flat_map(pixel).collect() };
    if bar.is_some() {
        let panel = skin.panel.as_ref()?;
        let size = [if panel.size[0] > 0.0 { panel.size[0] } else { BAR_SCREEN }, panel.size[1]];
        let mut elements =
            if skin.is_bar() { panel.laid_out(size[0], false) } else { panel.arranged(Edge::Top, size, false, &[]) };
        pack(&mut elements, Edge::Top, &[], TRAY);
        // A small one only has its left part, or else nobody could read it.
        let seen = if of.name.starts_with("now:") { size[0] } else { size[0].min(BAR_PART) };
        let bar = picture_of(painter, &skin, &elements, size, width as f32 / seen)?;
        // A window below it, with the space around it.
        let gap = (width / 40).max(4);
        let [left, top] = [gap, bar.height + gap];
        for i in 0..width * height {
            let (x, y) = (i % width, i / width);
            if x >= left && x < width - gap && y >= top && y < height - gap {
                let color = if y < top + height / 14 { [238, 234, 230, 255] } else { [252, 250, 249, 255] };
                out.pixels[i as usize * 4..][..4].copy_from_slice(&color);
            }
        }
        put(&mut out, &bar, 0, 0);
        return Some(out);
    }
    let mut long = SCREEN;
    let mut top = height as i32;
    if let Some(panel) = &skin.panel {
        long = if panel.size[0] > 0.0 { panel.size[0].max(700.0) } else { SCREEN };
        let scale = width as f32 / long;
        let size = [if panel.size[0] > 0.0 { panel.size[0] } else { long }, panel.size[1]];
        let mut elements = panel.arranged(Edge::Bottom, size, false, &[false; ICONS.len()]);
        pack(&mut elements, Edge::Bottom, &[false; ICONS.len()], TRAY);
        let bar = picture_of(painter, &skin, &elements, size, scale)?;
        top -= bar.height as i32;
        put(&mut out, &bar, (width as i32 - bar.width as i32) / 2, top);
    }
    let mut scale = width as f32 / long;
    // One that is higher than the screen is made smaller.
    scale = scale.min((top as f32 - 6.0) / skin.size[1]);
    let menu = picture_of(painter, &skin, &skin.elements, skin.size, scale)?;
    let y = top - menu.height as i32 - 3;
    put(&mut out, &menu, 4, y);
    Some(out)
}

/// How many of them are beside the clock.
const TRAY: usize = 4;
const ICONS: [[u8; 3]; 5] = [[60, 110, 235], [240, 160, 50], [90, 185, 90], [225, 80, 80], [150, 100, 220]];

/// A round tile in one color, as programs have them.
fn icon([r, g, b]: [u8; 3]) -> Picture {
    const SIZE: u32 = 32;
    let pixel = |i: u32| {
        let at = |v: u32| (v as f32 - 15.5).abs().max(9.0) - 9.0;
        let far = at(i % SIZE).hypot(at(i / SIZE));
        let solid = (6.5 - far).clamp(0.0, 1.0);
        [b, g, r, 255].map(|v| (v as f32 * solid) as u8)
    };
    Picture { width: SIZE, height: SIZE, pixels: (0..SIZE * SIZE).flat_map(pixel).collect() }
}

fn picture_of(
    painter: &mut Painter,
    skin: &Skin,
    elements: &[skin::Element],
    [w, h]: [f32; 2],
    scale: f32,
) -> Option<Picture> {
    let names: Vec<String> = (0..ICONS.len()).map(|i| i.to_string()).collect();
    let titles = ["Calculator", "Mail", "Maps", "Music", "Notes", "Paint", "Photos", "Weather"];
    let item = |(i, title): (usize, &&str)| Item {
        title: title.to_string(),
        marks: vec![],
        about: String::new(),
        action: Action::App((i % ICONS.len()).to_string(), String::new()),
        private: false,
        depth: 0,
    };
    let items: Vec<Item> = titles.iter().enumerate().map(item).collect();
    let task = |i: usize| Task {
        window: i as isize,
        title: titles[i].into(),
        icon: names[i].clone(),
        active: i == 0,
        minimized: false,
        flashing: false,
        progress: None,
        badge: None,
        count: 1,
    };
    let mut tasks = vec![task(0), task(3)];
    let mut open = Vec::new();
    if joined(elements) {
        open = (0..ICONS.len()).map(|n| tasks.iter().find(|t| t.window == n as isize).cloned()).collect();
        tasks.clear();
    }
    let busy: Vec<f32> = (0..60).map(|i| 0.4 + 0.3 * (i as f32 * 0.31).sin()).collect();
    let levels = std::array::from_fn::<f32, BANDS, _>(|i| 0.4 + 0.35 * (i as f32 * 0.4).sin());
    let view = View {
        now: Now { hour: 10, minute: 9, day: 24, weekday: "Fri", month: "Jul", ..Default::default() },
        items: &items,
        pinned: &names,
        running: &[true, false, false, false, false],
        open: &open,
        tasks: &tasks,
        tray: &names[..TRAY],
        language: "EN",
        levels,
        peaks: levels,
        busy: &busy,
        memory: 0.5,
        window: "Letter to Santa - Notes",
        app: "Notes",
        ..Default::default()
    };
    painter.resize(((w * scale) as i32).max(1), ((h * scale) as i32).max(1)).ok()?;
    painter.paint(skin, elements, &view, scale).ok()?;
    Some(Picture { width: painter.width as u32, height: painter.height as u32, pixels: painter.pixels().to_vec() })
}

/// On top of another, as far as it is inside.
fn put(to: &mut Picture, of: &Picture, left: i32, top: i32) {
    for y in 0..of.height as i32 {
        for x in 0..of.width as i32 {
            let (tx, ty) = (x + left, y + top);
            if tx < 0 || ty < 0 || tx >= to.width as i32 || ty >= to.height as i32 {
                continue;
            }
            let from = &of.pixels[(y * of.width as i32 + x) as usize * 4..][..4];
            let into = &mut to.pixels[(ty * to.width as i32 + tx) as usize * 4..][..4];
            let rest = 255 - from[3] as u32;
            for (into, from) in into.iter_mut().zip(from) {
                *into = (*from as u32 + *into as u32 * rest / 255).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_skin_has_a_picture() {
        let mut painter = ready().unwrap();
        for id in skin::built_in_ids() {
            let wanted =
                Wanted { name: id.into(), id: id.into(), tweak: Tweak::default(), shape: Shape::default(), wide: 200 };
            let p = paint(&mut painter, &wanted).unwrap_or_else(|| panic!("{id}"));
            assert_eq!((p.width, p.height, p.pixels.len()), (200, 124, 200 * 124 * 4));
            assert!(p.pixels.chunks_exact(4).all(|p| p[3] == 255), "{id}");
        }
    }

    #[test]
    #[ignore = "measures memory"]
    fn gives_memory_back() {
        use windows::Win32::System::ProcessStatus::*;
        use windows::Win32::System::Threading::GetCurrentProcess;
        let private = || unsafe {
            let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
            let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast(), size).unwrap();
            c.PrivateUsage as f32 / 1048576.0
        };
        println!("at first {:.1} MB", private());
        for _ in 0..5 {
            drop(Painter::new().unwrap());
        }
        println!("after 5 painters {:.1} MB", private());
        let mut after = Vec::new();
        for _ in 0..4 {
            std::thread::spawn(|| {
                let (wanted, all) = std::sync::mpsc::channel();
                let (done, pictures) = std::sync::mpsc::channel();
                for id in skin::built_in_ids() {
                    let new = Wanted {
                        name: id.into(),
                        id: id.into(),
                        tweak: Tweak::default(),
                        shape: Shape::default(),
                        wide: 290,
                    };
                    wanted.send(new).unwrap();
                }
                drop(wanted);
                paint_all(all, done, || {});
                assert!(pictures.iter().count() > 10);
            })
            .join()
            .unwrap();
            after.push(private());
        }
        println!("after all pictures, each time: {after:.1?} MB");
        assert!(after[3] < after[1] + 5.0);
    }
}
