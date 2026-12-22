//! Whether Bluetooth is on, and what is connected by it.

use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::Devices::Bluetooth::*;
use windows::core::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bluetooth {
    pub on: bool,
    pub connected: Vec<String>,
}

fn radio() -> Result<Option<Radio>> {
    let all = Radio::GetRadiosAsync()?.join()?;
    Ok(all.into_iter().find(|r| r.Kind() == Ok(RadioKind::Bluetooth)))
}

/// `None` on computers without it. COM has to be initialised.
pub fn read() -> Option<Bluetooth> {
    let on = radio().ok()??.State().ok()? == RadioState::On;
    Some(Bluetooth { on, connected: if on { connected() } else { vec![] } })
}

/// There is no way to turn it off here, as a mouse may need it.
pub fn turn_on() -> Result<()> {
    if let Some(radio) = radio()? {
        Radio::RequestAccessAsync()?.join()?;
        radio.SetStateAsync(RadioState::On)?.join()?;
    }
    Ok(())
}

/// Only what Windows knows already. Nothing is looked for around here.
fn connected() -> Vec<String> {
    let wanted = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnConnected: true.into(),
        ..Default::default()
    };
    let mut one = BLUETOOTH_DEVICE_INFO { dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32, ..Default::default() };
    let mut out = Vec::new();
    unsafe {
        let Ok(search) = BluetoothFindFirstDevice(&wanted, &mut one) else { return out };
        loop {
            let end = one.szName.iter().position(|&u| u == 0).unwrap_or(one.szName.len());
            if one.fConnected.as_bool() && end > 0 {
                out.push(String::from_utf16_lossy(&one.szName[..end]));
            }
            if BluetoothFindNextDevice(search, &mut one).is_err() {
                break;
            }
        }
        let _ = BluetoothFindDeviceClose(search);
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads the Bluetooth of this computer"]
    fn reads_bluetooth() {
        let start = std::time::Instant::now();
        let found = read().map(|b| (b.on, b.connected.len()));
        println!("on and how many are connected: {found:?}, asked in {:?}", start.elapsed());
    }
}
