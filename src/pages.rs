//! The pages of the Settings app, so that they can be searched for like anything else.

use std::sync::LazyLock;

use crate::rank::Name;

pub struct Page {
    /// Behind "ms-settings:".
    pub id: &'static str,
    pub title: &'static str,
    pub name: Name,
    /// What else people call it.
    pub others: Vec<Name>,
}

/// Taken apart once, as they are compared with every letter that is typed.
pub static PAGES: LazyLock<Vec<Page>> = LazyLock::new(|| {
    let page = |&(id, title, others): &(&'static str, &'static str, &str)| Page {
        id,
        title,
        name: Name::new(title),
        others: others.split(',').filter(|o| !o.is_empty()).map(Name::new).collect(),
    };
    ALL.iter().map(page).collect()
});

const ALL: &[(&str, &str, &str)] = &[
    ("display", "Display", "Screen,Monitor,Resolution,Scaling,Brightness,HDR"),
    ("nightlight", "Night light", "Blue light"),
    ("display-advanced", "Advanced display", "Refresh rate,Hertz,Hz"),
    ("display-advancedgraphics", "Graphics settings", "GPU,Hardware acceleration"),
    ("screenrotation", "Screen rotation", "Orientation"),
    ("sound", "Sound settings", "Audio,Speakers,Volume,Microphone,Headphones"),
    ("sound-devices", "Sound devices", "Audio devices"),
    ("apps-volume", "App volume and device preferences", "Volume mixer"),
    ("notifications", "Notifications & actions", "Toasts,Action center"),
    ("quiethours", "Focus assist", "Do not disturb,Quiet hours"),
    ("powersleep", "Power & sleep", "Screen timeout,Energy"),
    ("batterysaver", "Battery", "Battery saver"),
    ("storagesense", "Storage", "Disk space,Free up space,Temporary files"),
    ("storagepolicies", "Storage Sense", "Clean up"),
    ("savelocations", "Where new content is saved", "Default save locations"),
    ("tabletmode", "Tablet mode", ""),
    ("multitasking", "Multitasking", "Snap windows,Virtual desktops,Alt Tab"),
    ("project", "Projecting to this PC", "Wireless display,Miracast"),
    ("crossdevice", "Shared experiences", "Nearby sharing"),
    ("clipboard", "Clipboard", "Clipboard history"),
    ("remotedesktop", "Remote Desktop settings", "RDP"),
    ("about", "About this PC", "System information,Specs,Windows version,Computer name,Rename PC"),
    ("bluetooth", "Bluetooth & other devices", "Pair,Headset,Controller"),
    ("printers", "Printers & scanners", "Print"),
    ("mousetouchpad", "Mouse", "Pointer speed,Scrolling"),
    ("devices-touchpad", "Touchpad", "Gestures"),
    ("wheel", "Wheel", "Surface Dial"),
    ("typing", "Typing", "Autocorrect,Spelling,Emoji"),
    ("pen", "Pen & Windows Ink", "Stylus"),
    ("autoplay", "AutoPlay", ""),
    ("usb", "USB", ""),
    ("mobile-devices", "Phone", "Android,iPhone"),
    ("network-status", "Network status", "Internet,IP address"),
    ("network-wifi", "Wi-Fi", "WiFi,Wireless,WLAN"),
    ("network-wifisettings", "Manage known networks", "Wi-Fi password,Forget network"),
    ("network-ethernet", "Ethernet", "LAN,DNS"),
    ("network-dialup", "Dial-up", ""),
    ("network-vpn", "VPN", ""),
    ("network-airplanemode", "Airplane mode", "Flight mode"),
    ("network-mobilehotspot", "Mobile hotspot", "Tethering"),
    ("network-cellular", "Cellular", "SIM,Mobile data"),
    ("network-proxy", "Proxy", ""),
    ("datausage", "Data usage", "Metered"),
    ("personalization", "Personalization", "Customize"),
    ("personalization-background", "Background", "Wallpaper"),
    ("personalization-colors", "Colors", "Dark mode,Light mode,Accent color,Transparency"),
    ("lockscreen", "Lock screen", "Spotlight,Screen saver"),
    ("themes", "Themes", "Desktop icons,Cursors"),
    ("fonts", "Fonts", ""),
    ("personalization-start", "Start", "Start menu settings"),
    ("taskbar", "Taskbar settings", ""),
    ("appsfeatures", "Apps & features", "Uninstall,Remove programs,Installed apps"),
    ("optionalfeatures", "Optional features", "Windows features"),
    ("defaultapps", "Default apps", "Default browser,File associations"),
    ("maps", "Offline maps", ""),
    ("appsforwebsites", "Apps for websites", ""),
    ("videoplayback", "Video playback", "HDR video"),
    ("startupapps", "Startup apps", "Autostart,Autorun"),
    ("yourinfo", "Your info", "Account picture"),
    ("emailandaccounts", "Email & accounts", ""),
    ("signinoptions", "Sign-in options", "Password,PIN,Windows Hello,Fingerprint,Login"),
    ("workplace", "Access work or school", "Domain"),
    ("otherusers", "Family & other users", "Add user,Accounts"),
    ("sync", "Sync your settings", ""),
    ("dateandtime", "Date & time", "Clock,Time zone"),
    ("regionformatting", "Region", "Date format,Country"),
    ("regionlanguage", "Language", "Keyboard layout,Input language"),
    ("speech", "Speech", "Voice"),
    ("gaming-gamebar", "Xbox Game Bar settings", ""),
    ("gaming-gamedvr", "Captures", "Record screen,Game DVR"),
    ("gaming-gamemode", "Game Mode", ""),
    ("easeofaccess-display", "Make text bigger", "Text size,Font size,Accessibility,Ease of Access"),
    ("easeofaccess-mousepointer", "Mouse pointer size and color", "Cursor size"),
    ("easeofaccess-cursor", "Text cursor", "Caret"),
    ("easeofaccess-magnifier", "Magnifier settings", "Zoom"),
    ("easeofaccess-colorfilter", "Color filters", "Grayscale,Color blind"),
    ("easeofaccess-highcontrast", "High contrast", ""),
    ("easeofaccess-narrator", "Narrator settings", "Screen reader"),
    ("easeofaccess-audio", "Mono audio", ""),
    ("easeofaccess-closedcaptioning", "Closed captions", "Subtitles"),
    ("easeofaccess-speechrecognition", "Speech recognition", "Dictation"),
    ("easeofaccess-keyboard", "Keyboard accessibility", "Sticky keys,Filter keys,On-screen keyboard"),
    ("easeofaccess-mouse", "Mouse keys", ""),
    ("easeofaccess-eyecontrol", "Eye control", ""),
    ("search-permissions", "Search permissions", "SafeSearch"),
    ("cortana-windowssearch", "Searching Windows", "Indexing,Search index"),
    ("privacy", "Privacy", "Advertising ID"),
    ("privacy-speech", "Speech privacy", "Online speech recognition"),
    ("privacy-speechtyping", "Inking & typing personalization", ""),
    ("privacy-feedback", "Diagnostics & feedback", "Telemetry"),
    ("privacy-activityhistory", "Activity history", "Timeline"),
    ("privacy-location", "Location", "GPS"),
    ("privacy-webcam", "Camera privacy", "Webcam"),
    ("privacy-microphone", "Microphone privacy", ""),
    ("privacy-voiceactivation", "Voice activation", ""),
    ("privacy-notifications", "Notification access", ""),
    ("privacy-accountinfo", "Account info access", ""),
    ("privacy-contacts", "Contacts access", ""),
    ("privacy-calendar", "Calendar access", ""),
    ("privacy-phonecalls", "Phone calls access", ""),
    ("privacy-callhistory", "Call history access", ""),
    ("privacy-email", "Email access", ""),
    ("privacy-tasks", "Tasks access", ""),
    ("privacy-messaging", "Messaging access", ""),
    ("privacy-radios", "Radios access", ""),
    ("privacy-customdevices", "Other devices access", ""),
    ("privacy-backgroundapps", "Background apps", ""),
    ("privacy-appdiagnostics", "App diagnostics", ""),
    ("privacy-automaticfiledownloads", "Automatic file downloads", ""),
    ("privacy-documents", "Documents access", ""),
    ("privacy-pictures", "Pictures access", ""),
    ("privacy-videos", "Videos access", ""),
    ("privacy-broadfilesystemaccess", "File system access", ""),
    ("windowsupdate", "Windows Update", "Check for Windows updates"),
    ("windowsupdate-history", "Update history", "Uninstall updates"),
    ("windowsupdate-options", "Windows Update options", "Pause updates"),
    ("windowsupdate-activehours", "Active hours", ""),
    ("windowsupdate-optionalupdates", "Optional updates", "Drivers"),
    ("delivery-optimization", "Delivery Optimization", ""),
    ("windowsdefender", "Windows Security settings", "Antivirus,Defender,Firewall,Virus"),
    ("backup", "Backup", "File History"),
    ("troubleshoot", "Troubleshoot", "Fix problems"),
    ("recovery", "Recovery", "Reset this PC,Advanced startup,Safe mode"),
    ("activation", "Activation", "Product key,License"),
    ("findmydevice", "Find my device", ""),
    ("developers", "For developers", "Developer mode"),
    ("windowsinsider", "Windows Insider Program", ""),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_is_there_once() {
        let mut ids: Vec<_> = PAGES.iter().map(|p| p.id).collect();
        let mut titles: Vec<_> = PAGES.iter().map(|p| p.title).collect();
        for all in [&mut ids, &mut titles] {
            let count = all.len();
            all.sort();
            all.dedup();
            assert_eq!(all.len(), count);
        }
    }
}
