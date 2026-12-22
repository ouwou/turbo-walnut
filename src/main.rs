//! A start menu that looks however you want.

#![windows_subsystem = "windows"]

mod apps;
mod audio;
mod bluetooth;
mod calendar;
mod desktops;
mod drop;
mod flyout;
mod folder;
mod issai;
mod jumps;
mod light;
mod math;
mod media;
mod meter;
mod network;
mod pages;
mod paint;
mod panel;
mod pins;
mod rank;
mod results;
mod running;
mod setup;
mod share;
mod skin;
mod sound;
mod takeover;
mod tray;
mod update;
mod widget;
mod window;
mod winkey;

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Where the settings, own skins and what was learned are.
fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Turbo Walnut")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Place {
    /// In the corner, over the start button.
    #[default]
    Corner,
    Center,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
struct Config {
    skin: String,
    hotkey: String,
    place: Place,
    /// Of the size of skins, besides what Windows is set to.
    scale: f32,
    /// Whether the panel of the skin takes the place of the taskbar.
    panel: bool,
    /// Whether it hides while it is not used. As the taskbar did, unless it is set.
    autohide: Option<bool>,
    /// Whether the Windows key opens the menu.
    windows_key: bool,
    /// Whether to look for a newer Turbo Walnut once a day.
    updates: bool,
    /// Commands whose output is on the panel.
    #[serde(rename = "widget")]
    widgets: Vec<widget::Widget>,
    /// Why the file could not be used. It is left alone then, for whoever wrote it.
    #[serde(skip)]
    mistake: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            skin: skin::DEFAULT.into(),
            hotkey: "ctrl+alt+space".into(),
            place: Place::Corner,
            scale: 1.0,
            panel: true,
            autohide: None,
            windows_key: true,
            updates: true,
            widgets: vec![],
            mistake: None,
        }
    }
}

impl Config {
    fn load() -> Self {
        let text = std::fs::read_to_string(home().join("config.toml")).unwrap_or_default();
        let read = Self::read(&text);
        Self { scale: if read.scale.is_finite() { read.scale.clamp(0.5, 4.0) } else { 1.0 }, ..read }
    }

    fn read(text: &str) -> Self {
        // Notepad may put a mark there.
        toml::from_str(text.trim_start_matches('\u{feff}'))
            .unwrap_or_else(|e| Self { mistake: Some(e.to_string()), ..Self::default() })
    }

    fn save(&self) -> std::io::Result<()> {
        if self.mistake.is_some() {
            return Ok(());
        }
        let path = home().join("config.toml");
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        // Someone is writing in it right now.
        if Self::read(&old).mistake.is_some() {
            return Ok(());
        }
        let new = self.written_into(&old).map_err(std::io::Error::other)?;
        if new == old { Ok(()) } else { std::fs::write(path, new) }
    }

    /// Only lines of what is another one now are changed, so that comments stay. Widgets are never
    /// changed here.
    fn written_into(&self, old: &str) -> Result<String, toml::ser::Error> {
        // Notepad may put a mark there.
        let old = old.trim_start_matches('\u{feff}');
        let table = |c: &Self| toml::Table::try_from(Self { widgets: vec![], ..c.clone() });
        let (now, before) = (table(self)?, table(&Self::read(old))?);
        let there: toml::Table = toml::from_str(old).unwrap_or_default();
        let mut lines: Vec<String> = old.lines().map(str::to_string).collect();
        // Behind that, keys are of something else.
        let mut end = lines.iter().position(|l| l.trim_start().starts_with('[')).unwrap_or(lines.len());
        let key_of = |l: &str| Some(l.split_once('=')?.0.trim().trim_matches(['"', '\'']).to_string());
        for key in before.keys().filter(|k| !now.contains_key(*k)) {
            if let Some(at) = lines[..end].iter().position(|l| key_of(l).as_ref() == Some(key)) {
                lines.remove(at);
                end -= 1;
            }
        }
        for (key, value) in now.iter().filter(|(k, _)| *k != "widget") {
            if there.contains_key(key) && before.get(key) == Some(value) {
                continue;
            }
            let line = format!("{key} = {value}");
            if let Some(at) = lines[..end].iter().position(|l| key_of(l).as_ref() == Some(key)) {
                lines[at] = line;
                continue;
            }
            // Behind the last key: a comment below that may be about the first table.
            let is_key = |l: &String| !l.trim_start().starts_with('#') && l.contains('=');
            let at = lines[..end].iter().rposition(is_key).map_or(0, |i| i + 1);
            lines.insert(at, line);
            end += 1;
        }
        let new = lines.join("\n") + "\n";
        // Written by hand in a way that is not understood here, such as over several lines.
        let read = Self::read(&new);
        let same = read.mistake.is_none() && read.widgets == self.widgets && table(&read)? == now;
        if same { Ok(new) } else { toml::to_string(self) }
    }
}

/// There is no console to complain to. Only where it was: the message could have a file name in it.
fn write_down_crashes() {
    std::panic::set_hook(Box::new(|what| {
        let trace = std::backtrace::Backtrace::force_capture();
        let _ = std::fs::write(home().join("crash.txt"), format!("{:?}\n\n{trace}", what.location()));
    }));
}

fn main() {
    write_down_crashes();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] if setup::is_setup() => setup::install_and_ask(),
        [] => window::run(false),
        ["--install"] => setup::install(false),
        ["--install", "--start-with-windows"] => setup::install(true),
        ["--uninstall"] => setup::uninstall(false),
        ["--uninstall", "--quiet"] => setup::uninstall(true),
        ["--update"] => update::check().and_then(|r| r.map(|r| update::download(&r)).transpose()).map_err(Into::into).and_then(
            |i| i.map_or(Ok(()), |i| i.run().map_err(Into::into)),
        ),
        ["--guard", process] => takeover::guard(process),
        ["--show"] => window::run(true),
        // For other programs. A path, or shell:AppsFolder\\ID.
        ["--pin", what] => window::pin_from_outside(what, true),
        ["--unpin", what] => window::pin_from_outside(what, false),
        [skin] if skin.to_lowercase().ends_with(".walnut") => window::add_skin(skin.as_ref()),
        // turbo-walnut --shot SKIN TEXT FILE.png draws the menu into a file, to look at a skin.
        ["--shot", skin, text, file] => window::shot(skin, text, file.as_ref()),
        ["--shot-panel", skin, file] => window::shot_panel(skin, file.as_ref()),
        ["--shot-popups", skin, file] => window::shot_popups(skin, file.as_ref()),
        _ => Err(
            "usage: turbo-walnut [SKIN.walnut | --show | --install | --uninstall | --update | --pin PATH | --unpin PATH | --shot SKIN TEXT FILE.png | --shot-panel SKIN FILE.png | --shot-popups SKIN FILE.png]"
                .into(),
        ),
    };
    if let Err(e) = result {
        // Those who draw a skin look at the command line.
        if args.first().is_some_and(|a| a.starts_with("--shot")) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        window::complain(&e.to_string());
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_keep_what_was_written_by_hand() {
        let old =
            "# mine\nskin = \"cde\" # the best\nscale = 1.5\n\n# Weather\n[[widget]]\nrun = 'echo \"a\"'\nskin = 1\n";
        // Something Turbo Walnut does not know is not its business.
        let mut c = Config::read(old);
        assert_eq!((c.mistake.is_none(), c.widgets.len(), c.scale), (true, 1, 1.5));
        let same = c.written_into(old).unwrap();
        assert!(same.starts_with("# mine\nskin = \"cde\" # the best\nscale = 1.5\n"), "{same}");
        assert!(same.ends_with("\n\n# Weather\n[[widget]]\nrun = 'echo \"a\"'\nskin = 1\n"), "{same}");
        assert_eq!(c.written_into(&same).unwrap(), same);
        (c.skin, c.panel, c.autohide) = ("hi\"fi".into(), false, Some(true));
        let new = c.written_into(&same).unwrap();
        let again = Config::read(&new);
        assert_eq!((&*again.skin, again.panel, again.autohide, again.scale), ("hi\"fi", false, Some(true), 1.5));
        assert!(again.widgets == c.widgets && new.starts_with("# mine\n") && new.contains("# Weather"));
        c.autohide = None;
        assert_eq!(Config::read(&c.written_into(&new).unwrap()).autohide, None);
        assert_eq!(Config::read(&c.written_into(&format!("\u{feff}{new}")).unwrap()).skin, "hi\"fi");
        // Over several lines.
        c.skin = "cde".into();
        let odd = c.written_into("skin = \"\"\"\nhi\"\"\"\n").unwrap();
        assert_eq!(Config::read(&odd).skin, "cde");
        // From nothing, and with a mistake.
        let new = Config::default().written_into("").unwrap();
        assert!(Config::read(&new).mistake.is_none() && new.contains("hotkey"));
        assert!(Config::read("skin = cde").mistake.unwrap().contains("line 1"));
    }
}
