//! Virtual desktops. Windows only documents how to ask about them, so this uses what Explorer has
//! for itself, and falls back to the shortcuts of Windows where that is not there.

#![allow(non_snake_case)]

use std::ffi::c_void;

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::core::*;

use crate::winkey;

const SHELL: GUID = GUID::from_u128(0xc2f03a33_21f5_47fa_b4bb_156362a2f239);
const MANAGER: GUID = GUID::from_u128(0xc5e0cdca_7b6e_41b2_9fc4_d93975cc467b);

// As in Windows 10 since 2004. Others have other ids, so these are simply not found there.
#[interface("f31574d6-b682-4cdc-bd56-1827860abec6")]
unsafe trait IManager: IUnknown {
    unsafe fn GetCount(&self, count: *mut u32) -> HRESULT;
    unsafe fn MoveViewToDesktop(&self, view: *mut c_void, desktop: *mut c_void) -> HRESULT;
    unsafe fn CanViewMoveDesktops(&self, view: *mut c_void, can: *mut i32) -> HRESULT;
    unsafe fn GetCurrentDesktop(&self, desktop: *mut Option<IDesktop>) -> HRESULT;
    unsafe fn GetDesktops(&self, all: *mut Option<IObjectArray>) -> HRESULT;
    unsafe fn GetAdjacentDesktop(&self, from: *mut c_void, way: i32, to: *mut Option<IDesktop>) -> HRESULT;
    unsafe fn SwitchDesktop(&self, desktop: *mut c_void) -> HRESULT;
    unsafe fn CreateDesktop(&self, desktop: *mut Option<IDesktop>) -> HRESULT;
}

#[interface("ff72ffdd-be7e-43fc-9c03-ad81681e88e4")]
unsafe trait IDesktop: IUnknown {
    unsafe fn IsViewVisible(&self, view: *mut c_void, visible: *mut i32) -> HRESULT;
    unsafe fn GetID(&self, id: *mut GUID) -> HRESULT;
}

#[interface("1841c6d7-4f9d-42c0-af41-8747538f10e5")]
unsafe trait IViews: IUnknown {
    unsafe fn GetViews(&self, all: *mut Option<IObjectArray>) -> HRESULT;
    unsafe fn GetViewsByZOrder(&self, all: *mut Option<IObjectArray>) -> HRESULT;
    unsafe fn GetViewsByAppUserModelId(&self, id: PCWSTR, all: *mut Option<IObjectArray>) -> HRESULT;
    unsafe fn GetViewForHwnd(&self, hwnd: HWND, view: *mut Option<IUnknown>) -> HRESULT;
}

fn service<T: Interface>(id: &GUID) -> Result<T> {
    unsafe {
        let shell: IServiceProvider = CoCreateInstance(&SHELL, None, CLSCTX_LOCAL_SERVER)?;
        shell.QueryService(id)
    }
}

fn got<T>(result: HRESULT, value: Option<T>) -> Result<T> {
    result.ok()?;
    value.ok_or_else(|| E_POINTER.into())
}

fn all(manager: &IManager) -> Result<Vec<IDesktop>> {
    unsafe {
        let mut list = None;
        let list = got(manager.GetDesktops(&mut list), list)?;
        (0..list.GetCount()?).map(|i| list.GetAt(i)).collect()
    }
}

/// Makes those up to it if there are fewer.
fn desktop(manager: &IManager, number: usize) -> Result<IDesktop> {
    let mut there = all(manager)?;
    while there.len() < number {
        let mut new = None;
        there.push(got(unsafe { manager.CreateDesktop(&mut new) }, new)?);
    }
    Ok(there.swap_remove(number - 1))
}

/// The one that is shown, from 1, and how many there are.
pub fn current() -> Option<(usize, usize)> {
    let manager: IManager = service(&MANAGER).ok()?;
    let id = |d: &IDesktop| {
        let mut id = GUID::zeroed();
        unsafe { d.GetID(&mut id) }.ok().map(|_| id).ok()
    };
    let mut now = None;
    let now = id(&got(unsafe { manager.GetCurrentDesktop(&mut now) }, now).ok()?)?;
    let all = all(&manager).ok()?;
    Some((all.iter().position(|d| id(d) == Some(now))? + 1, all.len()))
}

pub fn go_to(number: usize) {
    let number = number.clamp(1, 9);
    let directly = || -> Result<()> {
        let manager: IManager = service(&MANAGER)?;
        let to = desktop(&manager, number)?;
        unsafe { manager.SwitchDesktop(to.as_raw()) }.ok()
    };
    if directly().is_ok() {
        return;
    }
    let (now, count) = crate::panel::desktops_by_registry();
    let (key, times) = match number {
        n if n > count => (VK_D, n - count),
        n if n > now => (VK_RIGHT, n - now),
        n => (VK_LEFT, now - n),
    };
    if times > 0 {
        winkey::combine(&[VK_LWIN, VK_CONTROL], key, times);
    }
}

pub fn send(window: isize, number: usize) -> Result<()> {
    unsafe {
        let views: IViews = service(&IViews::IID)?;
        let manager: IManager = service(&MANAGER)?;
        let mut view = None;
        let view: IUnknown = got(views.GetViewForHwnd(HWND(window as _), &mut view), view)?;
        let to = desktop(&manager, number.clamp(1, 9))?;
        manager.MoveViewToDesktop(view.as_raw(), to.as_raw()).ok()
    }
}
