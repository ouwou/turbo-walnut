//! What this computer is connected to, and the wireless networks around it.

use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::Networking::NetworkListManager::*;
use windows::Win32::System::Com::*;
use windows::core::*;

use crate::bluetooth::{self, Bluetooth};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    /// Names of what is connected, and whether the internet can be reached there.
    pub connected: Vec<(String, bool)>,
    /// The strongest first.
    pub around: Vec<Wireless>,
    pub bluetooth: Option<Bluetooth>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wireless {
    pub name: String,
    /// From 0 to 100.
    pub signal: u32,
    pub locked: bool,
    pub connected: bool,
    /// What Windows keeps the password under, if it was connected to before.
    pub profile: String,
    interface: GUID,
}

/// COM has to be initialised.
pub fn read() -> Network {
    Network { connected: connected().unwrap_or_default(), around: around(), bluetooth: bluetooth::read() }
}

fn connected() -> Result<Vec<(String, bool)>> {
    let mut out: Vec<(String, bool)> = Vec::new();
    unsafe {
        let manager: INetworkListManager = CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL)?;
        let list = manager.GetNetworks(NLM_ENUM_NETWORK_CONNECTED)?;
        loop {
            let mut one = [None];
            let mut got = 0;
            list.Next(&mut one, Some(&mut got))?;
            let [Some(network)] = one else { break };
            out.push((network.GetName()?.to_string(), network.IsConnectedToInternet()?.as_bool()));
        }
    }
    out.sort_by_key(|n| !n.1);
    Ok(out)
}

struct Client(HANDLE);

impl Client {
    fn open() -> Option<Self> {
        let (mut version, mut handle) = (0, HANDLE::default());
        // Not there on computers without wireless.
        (unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) } == 0).then_some(Self(handle))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

fn around() -> Vec<Wireless> {
    let mut out: Vec<Wireless> = Vec::new();
    let Some(client) = Client::open() else { return out };
    unsafe {
        let mut interfaces = std::ptr::null_mut();
        if WlanEnumInterfaces(client.0, None, &mut interfaces) != 0 {
            return out;
        }
        let first = (&raw const (*interfaces).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>();
        for i in 0..(*interfaces).dwNumberOfItems as usize {
            let interface = (*first.add(i)).InterfaceGuid;
            let mut networks = std::ptr::null_mut();
            if WlanGetAvailableNetworkList(client.0, &interface, 0, None, &mut networks) != 0 {
                continue;
            }
            let first = (&raw const (*networks).Network).cast::<WLAN_AVAILABLE_NETWORK>();
            for n in 0..(*networks).dwNumberOfItems as usize {
                let network = &*first.add(n);
                let ssid = network.dot11Ssid;
                let name = String::from_utf8_lossy(&ssid.ucSSID[..(ssid.uSSIDLength as usize).min(32)]).into_owned();
                let units = network.strProfileName;
                let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
                out.push(Wireless {
                    name,
                    signal: network.wlanSignalQuality,
                    locked: network.bSecurityEnabled.as_bool(),
                    connected: network.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
                    profile: String::from_utf16_lossy(&units[..end]),
                    interface,
                });
            }
            WlanFreeMemory(networks.cast());
            // For the next look, a few seconds from now.
            WlanScan(client.0, &interface, None, None, None);
        }
        WlanFreeMemory(interfaces.cast());
    }
    tidy(out)
}

/// One for each name: a known network is listed once with and once without its profile.
fn tidy(mut all: Vec<Wireless>) -> Vec<Wireless> {
    all.retain(|w| !w.name.is_empty());
    all.sort_by_key(|w| (!w.connected, w.profile.is_empty(), std::cmp::Reverse(w.signal)));
    let mut out: Vec<Wireless> = Vec::new();
    for w in all {
        if !out.iter().any(|o| o.name == w.name) {
            out.push(w);
        }
    }
    out
}

/// Only to one that Windows knows the password of.
pub fn join(to: &Wireless) -> bool {
    let Some(client) = Client::open().filter(|_| !to.profile.is_empty()) else { return false };
    let profile = HSTRING::from(&to.profile);
    let how = WLAN_CONNECTION_PARAMETERS {
        wlanConnectionMode: wlan_connection_mode_profile,
        strProfile: PCWSTR(profile.as_ptr()),
        dot11BssType: dot11_BSS_type_any,
        ..Default::default()
    };
    unsafe { WlanConnect(client.0, &to.interface, &how, None) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_each_network_once() {
        let one = |name: &str, signal, connected, profile: &str| Wireless {
            name: name.into(),
            signal,
            locked: true,
            connected,
            profile: profile.into(),
            interface: GUID::zeroed(),
        };
        let all =
            vec![one("a", 90, false, ""), one("b", 40, false, "b"), one("a", 90, false, "a"), one("", 99, false, "")];
        let names: Vec<_> = tidy(all).into_iter().map(|w| (w.name, w.profile)).collect();
        assert_eq!(names, [("a".into(), "a".into()), ("b".to_string(), "b".to_string())]);
        assert!(tidy(vec![one("a", 90, false, "a"), one("b", 10, true, "b")])[0].connected);
    }

    #[test]
    #[ignore = "looks at the networks of this computer"]
    fn reads_the_network() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let n = read();
        println!(
            "{} connected, internet: {:?}; {} around",
            n.connected.len(),
            n.connected.iter().map(|c| c.1).collect::<Vec<_>>(),
            n.around.len()
        );
    }
}
