//! A start menu that looks however you want.

#![windows_subsystem = "windows"]

mod apps;
mod audio;
mod calendar;
mod desktops;
mod drop;
mod flyout;
mod folder;
mod issai;
mod jumps;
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
mod skin;
mod sound;
mod takeover;
mod tray;
mod update;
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
        }
    }
}

impl Config {
    fn load() -> Self {
        let text = std::fs::read_to_string(home().join("config.toml")).unwrap_or_default();
        let read: Self = toml::from_str(&text).unwrap_or_default();
        Self { scale: if read.scale.is_finite() { read.scale.clamp(0.5, 4.0) } else { 1.0 }, ..read }
    }

    fn save(&self) -> std::io::Result<()> {
        std::fs::write(home().join("config.toml"), toml::to_string(self).map_err(std::io::Error::other)?)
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
        // turbo-walnut --shot SKIN TEXT FILE.png draws the menu into a file, to look at a skin.
        ["--shot", skin, text, file] => window::shot(skin, text, file.as_ref()),
        ["--shot-panel", skin, file] => window::shot_panel(skin, file.as_ref()),
        ["--shot-popups", skin, file] => window::shot_popups(skin, file.as_ref()),
        _ => Err(
            "usage: turbo-walnut [--show | --install | --uninstall | --update | --pin PATH | --unpin PATH | --shot SKIN TEXT FILE.png | --shot-panel SKIN FILE.png | --shot-popups SKIN FILE.png]"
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
