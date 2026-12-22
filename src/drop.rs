//! Something is dragged from another program: held over a button, its window comes up, so that it
//! can be dropped there. Nothing can be dropped on the panel itself.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::core::*;

use crate::panel::{self, Hit};
use crate::window::with;

/// How long it has to be held there.
const HOLD: Duration = Duration::from_millis(400);

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    /// The strip at the bottom of the screen, which only brings the panel.
    is_edge: bool,
    /// What it is held over since when, until that was brought up.
    over: RefCell<Option<(Hit, Option<Instant>)>>,
}

pub fn accept(hwnd: HWND, is_edge: bool) {
    let target: IDropTarget = Target { hwnd, is_edge, over: RefCell::new(None) }.into();
    let _ = unsafe { RegisterDragDrop(hwnd, &target) };
}

pub fn refuse(hwnd: HWND) {
    let _ = unsafe { RevokeDragDrop(hwnd) };
}

impl Target {
    /// Called again and again while something is held, even if the mouse does not move.
    fn hold(&self, at: &POINTL) {
        if self.is_edge {
            let monitor = unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) }.0 as isize;
            with(|w| w.reveal_panel(monitor));
            return;
        }
        let Some(hit) = with(|w| w.drag_over(self.hwnd, Some(POINT { x: at.x, y: at.y }))) else { return };
        let mut over = self.over.borrow_mut();
        match &mut *over {
            Some((of, since)) if of.same(&hit) => {
                if since.is_some_and(|s| s.elapsed() >= HOLD) {
                    *since = None;
                    drop(over);
                    panel::bring_up(&hit);
                }
            }
            over => *over = Some((hit, Some(Instant::now()))),
        }
    }

    fn leave(&self) {
        self.over.replace(None);
        if !self.is_edge {
            with(|w| w.drag_over(self.hwnd, None));
        }
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.hold(at);
        unsafe { *effect = DROPEFFECT_NONE };
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.hold(at);
        unsafe { *effect = DROPEFFECT_NONE };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.leave();
        Ok(())
    }

    fn Drop(&self, _: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.leave();
        unsafe { *effect = DROPEFFECT_NONE };
        Ok(())
    }
}
