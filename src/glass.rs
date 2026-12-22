//! Glass: blurs what is behind a window that is partly see-through.

use std::ffi::c_void;

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Controls::MARGINS;
use windows::core::*;

use crate::paint::Painter;

/// What `SetWindowCompositionAttribute` takes. It is not documented, but the taskbar, Open-Shell and
/// plugins of Rainmeter use it.
#[repr(C)]
struct Attribute {
    kind: u32,
    data: *mut c_void,
    size: usize,
}

const ACCENT: u32 = 19;
const BLUR_BEHIND: u32 = 3;
/// Only where the region of the window is, and not all over its rectangle.
const IN_SHAPE: u32 = 16;

/// A window that is not layered shows what is behind it as well, wherever its picture is see-through.
pub fn see_through(hwnd: HWND, on: bool) {
    let all = if on { -1 } else { 0 };
    let margins = MARGINS { cxLeftWidth: all, cxRightWidth: all, cyTopHeight: all, cyBottomHeight: all };
    let _ = unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) };
}

/// Turns it on or off, for the part of a picture that is shown. The window gets the shape
/// of what is painted, as Windows blurs all of it. Where that does not work, all stays as it was.
pub fn blur(hwnd: HWND, painter: &Painter, shown: RECT, on: bool) {
    let new = if on { outline(painter.pixels(), painter.width, shown) } else { vec![] };
    let mut old = painter.outline.borrow_mut();
    if *old == new {
        return;
    }
    if (old.is_empty() || new.is_empty()) && !set_accent(hwnd, if on { BLUR_BEHIND } else { 0 }) {
        return;
    }
    unsafe {
        let region = (!new.is_empty()).then(|| region(&new));
        // Then it belongs to Windows.
        if SetWindowRgn(hwnd, region, false) == 0
            && let Some(region) = region
        {
            let _ = DeleteObject(region.into());
        }
    }
    *old = new;
}

fn set_accent(hwnd: HWND, state: u32) -> bool {
    type Set = unsafe extern "system" fn(HWND, *mut Attribute) -> BOOL;
    unsafe {
        let user = GetModuleHandleW(w!("user32.dll")).ok();
        let Some(f) = user.and_then(|u| GetProcAddress(u, s!("SetWindowCompositionAttribute"))) else { return false };
        let set: Set = std::mem::transmute(f);
        let mut policy = [state, IN_SHAPE, 0, 0];
        let size = size_of_val(&policy);
        set(hwnd, &mut Attribute { kind: ACCENT, data: policy.as_mut_ptr().cast(), size }).as_bool()
    }
}

/// All that is not fully see-through, as few rectangles, from the top down.
fn outline(pixels: &[u8], width: i32, shown: RECT) -> Vec<RECT> {
    let mut out: Vec<RECT> = Vec::new();
    // Where the last row begins that is another one than that above it.
    let mut last = 0;
    for (y, row) in (shown.top..shown.bottom).map(|y| (y - shown.top, y as usize * width as usize)) {
        let there = |x: i32| x < shown.right && pixels[(row + x as usize) * 4 + 3] > 0;
        let (mut runs, mut x) = (Vec::new(), shown.left);
        while x < shown.right {
            let from = x;
            while there(x) {
                x += 1;
            }
            if x > from {
                runs.push((from - shown.left, x - shown.left));
            }
            x += 1;
        }
        let same = out[last..].iter().map(|r| (r.left, r.right)).eq(runs.iter().copied());
        if same && out[last..].iter().all(|r| r.bottom == y) {
            out[last..].iter_mut().for_each(|r| r.bottom += 1);
            continue;
        }
        last = out.len();
        out.extend(runs.into_iter().map(|(left, right)| RECT { left, top: y, right, bottom: y + 1 }));
    }
    out
}

fn region(rects: &[RECT]) -> HRGN {
    unsafe {
        let all = CreateRectRgn(0, 0, 0, 0);
        for r in rects {
            let one = CreateRectRgnIndirect(r);
            CombineRgn(Some(all), Some(all), Some(one), RGN_OR);
            let _ = DeleteObject(one.into());
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_gets_the_shape_of_its_picture() {
        let picture = ["..##..", "######", "######", "#....#", "......", "#....#"];
        let pixels: Vec<u8> = picture.concat().bytes().flat_map(|c| [0, 0, 0, (c == b'#') as u8]).collect();
        let of = |left, top, right, bottom| -> Vec<_> {
            let all = outline(&pixels, 6, RECT { left, top, right, bottom });
            all.iter().map(|r| [r.left, r.top, r.right, r.bottom]).collect()
        };
        let sides = |y| [[0, y, 1, y + 1], [5, y, 6, y + 1]];
        assert_eq!(of(0, 0, 6, 6), [&[[2, 0, 4, 1], [0, 1, 6, 3]][..], &sides(3), &sides(5)].concat());
        assert_eq!(of(1, 2, 4, 6), [[0, 0, 3, 1]]);
    }
}
