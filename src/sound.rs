//! How loud everything is, how loud each program is, and where sound comes out.

#![allow(non_snake_case)]

use std::ffi::c_void;

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::core::*;

use crate::apps;

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub used: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// Its file, or empty for the sounds of Windows.
    pub file: String,
    pub level: f32,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub level: f32,
    pub muted: bool,
    pub devices: Vec<Device>,
    pub programs: Vec<Program>,
}

// Not documented, and the same since Windows 7. Only the last of these is used.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn GetMixFormat(&self) -> HRESULT;
    unsafe fn GetDeviceFormat(&self) -> HRESULT;
    unsafe fn ResetDeviceFormat(&self) -> HRESULT;
    unsafe fn SetDeviceFormat(&self) -> HRESULT;
    unsafe fn GetProcessingPeriod(&self) -> HRESULT;
    unsafe fn SetProcessingPeriod(&self) -> HRESULT;
    unsafe fn GetShareMode(&self) -> HRESULT;
    unsafe fn SetShareMode(&self) -> HRESULT;
    unsafe fn GetPropertyValue(&self) -> HRESULT;
    unsafe fn SetPropertyValue(&self) -> HRESULT;
    unsafe fn SetDefaultEndpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
}
const POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };

fn all() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn used() -> Result<IMMDevice> {
    unsafe { all()?.GetDefaultAudioEndpoint(eRender, eMultimedia) }
}

fn volume() -> Result<IAudioEndpointVolume> {
    unsafe { used()?.Activate(CLSCTX_ALL, None) }
}

unsafe fn text(from: PWSTR) -> String {
    unsafe {
        let out = from.to_string().unwrap_or_default();
        CoTaskMemFree(Some(from.0 as *const c_void));
        out
    }
}

/// COM has to be initialised, as for all of this.
pub fn read() -> Result<Sound> {
    unsafe {
        let volume = volume()?;
        let now = text(used()?.GetId()?);
        let list = all()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut devices = Vec::new();
        for i in 0..list.GetCount()? {
            let device = list.Item(i)?;
            let id = text(device.GetId()?);
            let name = device.OpenPropertyStore(STGM_READ)?.GetValue(&NAME)?.to_string();
            devices.push(Device { used: id == now, id, name });
        }
        let programs = programs()?;
        let (level, muted) = (volume.GetMasterVolumeLevelScalar()?, volume.GetMute()?.as_bool());
        Ok(Sound { level, muted, devices, programs })
    }
}

/// Those that can be heard.
pub fn programs() -> Result<Vec<Program>> {
    let mut programs: Vec<Program> = Vec::new();
    each_program(|file, volume, active| unsafe {
        // Programs may have several, and keep some they are done with.
        if active && !programs.iter().any(|p| p.file == file) {
            let (level, muted) = (volume.GetMasterVolume()?, volume.GetMute()?.as_bool());
            programs.push(Program { file, level, muted });
        }
        Ok(())
    })?;
    programs.sort_by_key(|p| p.file.to_lowercase());
    Ok(programs)
}

fn each_program(mut f: impl FnMut(String, ISimpleAudioVolume, bool) -> Result<()>) -> Result<()> {
    unsafe {
        let sessions: IAudioSessionManager2 = used()?.Activate(CLSCTX_ALL, None)?;
        let list = sessions.GetSessionEnumerator()?;
        for i in 0..list.GetCount()? {
            let one = list.GetSession(i)?;
            let state = one.GetState()?;
            let about: IAudioSessionControl2 = one.cast()?;
            let of_windows = about.IsSystemSoundsSession() == HRESULT(0);
            let file = if of_windows {
                String::new()
            } else {
                match about.GetProcessId().ok().and_then(apps::program_of_process) {
                    Some(file) => file,
                    None => continue,
                }
            };
            f(file, one.cast()?, state != AudioSessionStateExpired)?;
        }
        Ok(())
    }
}

/// Of a program, or of everything.
pub fn set_level(of: Option<&str>, level: f32) -> Result<()> {
    let level = level.clamp(0.0, 1.0);
    let Some(of) = of else {
        return unsafe {
            let volume = volume()?;
            volume.SetMasterVolumeLevelScalar(level, std::ptr::null())?;
            // Turned up is meant to be heard.
            if level > 0.0 && volume.GetMute()?.as_bool() { volume.SetMute(false, std::ptr::null()) } else { Ok(()) }
        };
    };
    each_program(|file, volume, _| unsafe {
        if file == of { volume.SetMasterVolume(level, std::ptr::null()) } else { Ok(()) }
    })
}

pub fn mute(of: Option<&str>, on: bool) -> Result<()> {
    let Some(of) = of else { return unsafe { volume()?.SetMute(on, std::ptr::null()) } };
    each_program(|file, volume, _| unsafe { if file == of { volume.SetMute(on, std::ptr::null()) } else { Ok(()) } })
}

/// A bit louder or quieter, as the wheel over the icon does.
pub fn change(by: f32) -> Result<f32> {
    let now = unsafe { volume()?.GetMasterVolumeLevelScalar()? };
    set_level(None, now + by)?;
    Ok((now + by).clamp(0.0, 1.0))
}

pub fn use_device(id: &str) -> Result<()> {
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY, None, CLSCTX_ALL)?;
        let id = HSTRING::from(id);
        for role in [eConsole, eMultimedia, eCommunications] {
            policy.SetDefaultEndpoint(PCWSTR(id.as_ptr()), role).ok()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "reads the sound devices of this computer"]
    fn reads_the_sound() {
        let _ = unsafe { super::CoInitializeEx(None, super::COINIT_MULTITHREADED) };
        println!("{:#?}", super::read());
    }
}
