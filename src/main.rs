//! A start menu that looks however you want.

#![windows_subsystem = "windows"]

mod apps;
mod audio;
mod backup;
mod bluetooth;
mod calendar;
mod desktops;
mod drop;
mod flyout;
mod folder;
mod form;
mod glass;
mod issai;
mod jumplist;
mod jumps;
mod light;
mod line;
mod math;
mod media;
mod meter;
mod network;
mod pages;
mod paint;
mod panel;
mod pins;
mod preview;
mod rank;
mod results;
mod running;
mod settings;
mod setup;
mod shape;
mod share;
mod side;
mod skin;
mod sound;
mod store;
mod takeover;
mod tray;
mod tweak;
mod update;
mod widget;
mod window;
mod winkey;

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::side::Edge;

/// Where the settings, own skins and what was learned are.
fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Turbo Walnut")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Place {
    /// In the corner, over the start button.
    #[default]
    Corner,
    Center,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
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
    autohide: Option<panel::Hides>,
    /// Whether the wheel turns the volume wherever it is on the taskbar, not only over its icon.
    wheel_volume: bool,
    /// Whether the middle button closes a window, instead of opening another one of its app.
    middle_click_closes: bool,
    /// The edge of the screen it is at.
    edge: Edge,
    /// Whether it stays there when somebody drags it.
    locked: bool,
    /// Of the size of the taskbar, besides that.
    taskbar_scale: f32,
    /// Parts of the taskbar that are left out, as in ["meter", "desktops"].
    hide: Vec<String>,
    /// Of the size of its icons, and of how wide the button of a window gets.
    icons: f32,
    buttons: f32,
    /// Whether those buttons say what is on them.
    titles: Option<bool>,
    /// Whether a pinned app and its windows share a button.
    joined: Option<bool>,
    /// Whether clocks begin again after noon, if not as the skin has it, and whether they show seconds.
    twelve_hours: Option<bool>,
    seconds: bool,
    /// What the search finds besides apps: files, with issai, and pages of the Windows Settings.
    files: bool,
    pages: bool,
    /// Whether what is opened often comes first.
    learn: bool,
    /// Whether the Windows key opens the menu.
    windows_key: bool,
    /// Whether to look for a newer Turbo Walnut once a day.
    updates: bool,
    /// The bar at the top of the screen, by its folder in `bars`, or that of a skin with a taskbar. None if it is empty.
    top_bar: String,
    top_bar_scale: f32,
    /// How far maximized windows stay away from the edges of the screen, in pixels at 100 %.
    window_gap: f32,
    /// Commands whose output is on the panel.
    #[serde(rename = "widget")]
    widgets: Vec<widget::Widget>,
    /// Why the file could not be used. It is left alone then, for whoever wrote it.
    #[serde(skip)]
    mistake: Option<String>,
    /// As it was read or saved last.
    #[serde(skip)]
    saved: toml::Table,
    #[serde(skip)]
    saved_widgets: Vec<widget::Widget>,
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
            wheel_volume: true,
            middle_click_closes: false,
            edge: Edge::Bottom,
            locked: false,
            taskbar_scale: 1.0,
            hide: vec![],
            icons: 1.0,
            buttons: 1.0,
            titles: None,
            joined: None,
            twelve_hours: None,
            seconds: false,
            files: true,
            pages: true,
            learn: true,
            windows_key: true,
            updates: true,
            top_bar: String::new(),
            top_bar_scale: 1.0,
            window_gap: 0.0,
            widgets: vec![],
            mistake: None,
            saved: toml::Table::new(),
            saved_widgets: vec![],
        }
    }
}

impl Config {
    fn load() -> Self {
        let mut read = match store::read(&Self::path()) {
            Ok(text) => Self::read(&text),
            Err(e) => Self { mistake: Some(e.to_string()), ..Self::default() },
        };
        read.keep_in_bounds();
        read.saved = read.table().unwrap_or_default();
        read.saved_widgets = read.widgets.clone();
        read
    }

    /// Whatever is written there, everything can still be used.
    fn keep_in_bounds(&mut self) {
        let all =
            [&mut self.scale, &mut self.taskbar_scale, &mut self.icons, &mut self.buttons, &mut self.top_bar_scale];
        for (v, most) in all.into_iter().zip([4.0, 3.0, 2.0, 3.0, 3.0]) {
            *v = if v.is_finite() { v.clamp(0.5, most) } else { 1.0 };
        }
        self.window_gap = if self.window_gap.is_finite() { self.window_gap.clamp(0.0, 64.0).round() } else { 0.0 };
    }

    fn shape(&self) -> shape::Shape {
        shape::Shape {
            hide: self.hide.clone(),
            icons: self.icons,
            buttons: self.buttons,
            titles: self.titles,
            joined: self.joined,
        }
    }

    fn path() -> PathBuf {
        home().join("config.toml")
    }

    fn read(text: &str) -> Self {
        toml::from_str(text).unwrap_or_else(|e| Self { mistake: Some(e.to_string()), ..Self::default() })
    }

    /// Without the widgets, which are tables of their own.
    fn table(&self) -> Result<toml::Table, String> {
        let mut table = toml::Table::try_from(self).map_err(|e| e.to_string())?;
        table.remove("widget");
        store::round(&mut table);
        Ok(table)
    }

    fn save(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if self.mistake.is_some() {
            return Ok(());
        }
        let old = store::read(&Self::path())?;
        let new = self.written_into(&old)?;
        if new != old {
            store::write(&Self::path(), &new)?;
        }
        self.saved = self.table()?;
        self.saved_widgets = self.widgets.clone();
        Ok(())
    }

    /// Only lines of what was changed in here are written. Comments stay, and so does what someone
    /// has written there since it was read.
    fn written_into(&self, old: &str) -> Result<String, String> {
        let there: toml::Table = toml::from_str(old).map_err(|e| e.to_string())?;
        let now = self.table()?;
        let mut lines: Vec<String> = old.lines().map(str::to_string).collect();
        let mut wanted = there.clone();
        // Behind that, keys are of something else.
        let mut end = lines.iter().position(|l| l.trim_start().starts_with('[')).unwrap_or(lines.len());
        let at = |lines: &[String], key: &str| {
            let of = |l: &String| l.split_once('=').is_some_and(|(k, _)| k.trim().trim_matches(['"', '\'']) == key);
            lines.iter().position(of)
        };
        for key in self.saved.keys().filter(|k| !now.contains_key(*k)) {
            wanted.remove(key);
            if let Some(at) = at(&lines[..end], key) {
                lines.remove(at);
                end -= 1;
            }
        }
        for (key, value) in &now {
            if there.contains_key(key) && self.saved.get(key) == Some(value) {
                continue;
            }
            wanted.insert(key.clone(), value.clone());
            let line = format!("{key} = {value}");
            if let Some(at) = at(&lines[..end], key) {
                lines[at] = line;
                continue;
            }
            // Behind the last key: a comment below that may be about the first table.
            let is_key = |l: &String| !l.trim_start().starts_with('#') && l.contains('=');
            let at = lines[..end].iter().rposition(is_key).map_or(0, |i| i + 1);
            lines.insert(at, line);
            end += 1;
        }
        if self.widgets != self.saved_widgets {
            self.write_widgets(&mut lines);
            wanted.remove("widget");
            if !self.widgets.is_empty() {
                let all = self.widgets.iter().map(toml::Value::try_from).collect::<Result<Vec<_>, _>>();
                wanted.insert("widget".into(), toml::Value::Array(all.map_err(|e| e.to_string())?));
            }
        }
        let new = lines.join("\n") + "\n";
        // Something over several lines is not understood here. Then it is rather not saved.
        match toml::from_str::<toml::Table>(&new) {
            Ok(t) if t == wanted => Ok(new),
            Ok(_) if self.widgets != self.saved_widgets && Self::read(&new).widgets == self.widgets => Ok(new),
            _ => Err("config.toml could not be changed".into()),
        }
    }

    /// Those that stayed the same keep their lines, with the comments in and above them.
    fn write_widgets(&self, lines: &mut Vec<String>) {
        const HEAD: &str = "[[widget]]";
        let mut old: Vec<(widget::Widget, Vec<String>)> = Vec::new();
        let mut first = None;
        while let Some(at) = lines.iter().position(|l| l.trim() == HEAD) {
            let above = |l: &&String| l.trim_start().starts_with('#');
            let from = at - lines[..at].iter().rev().take_while(above).count();
            let next = lines[at + 1..].iter().position(|l| l.trim_start().starts_with('['));
            let next = next.map_or(lines.len(), |n| at + 1 + n);
            // What is right above the next one is about that.
            let own = |l: &&String| l.trim().is_empty() || l.trim_start().starts_with('#');
            let to = if next == lines.len() {
                next
            } else {
                next - lines[at + 1..next].iter().rev().take_while(own).count()
            };
            let block: Vec<String> = lines.drain(from..to).collect();
            let read = toml::from_str(&block[at - from + 1..].join("\n")).unwrap_or_default();
            first.get_or_insert(from);
            old.push((read, block));
        }
        while lines.last().is_some_and(|l| l.trim().is_empty()) {
            lines.pop();
        }
        let mut new = Vec::new();
        for w in &self.widgets {
            new.push(String::new());
            match old.iter().position(|o| o.0 == *w) {
                Some(same) => new.extend(old.remove(same).1),
                None => {
                    new.push(HEAD.into());
                    new.extend(toml::to_string(w).unwrap_or_default().lines().map(str::to_string));
                }
            }
            while new.last().is_some_and(|l| l.trim().is_empty()) {
                new.pop();
            }
        }
        let at = first.unwrap_or(lines.len()).min(lines.len());
        lines.splice(at..at, new);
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
        ["--settings"] => window::open_settings(),
        // For other programs. A path, or shell:AppsFolder\\ID.
        ["--pin", what] => window::pin_from_outside(what, true),
        ["--unpin", what] => window::pin_from_outside(what, false),
        [skin] if skin.to_lowercase().ends_with(".walnut") => window::add_skin(skin.as_ref()),
        // turbo-walnut --shot SKIN TEXT FILE.png draws the menu into a file, to look at a skin.
        ["--shot", skin, text, file] => window::shot(skin, text, file.as_ref()),
        ["--shot-panel", skin, file] => window::shot_panel(skin, file.as_ref(), Edge::Bottom),
        ["--shot-panel", skin, file, edge] => {
            let edge = Edge::ALL.into_iter().find(|e| format!("{e:?}").eq_ignore_ascii_case(edge));
            let edge = edge.ok_or("the edge is bottom, top, left or right".into());
            edge.and_then(|e| window::shot_panel(skin, file.as_ref(), e))
        }
        ["--shot-settings", skin, page, file, wide] => {
            let wide = wide.parse().map_err(|_| "how wide is a number".into());
            wide.and_then(|w| settings::shot(skin, page, file.as_ref(), w))
        }
        ["--shot-popups", skin, file] => window::shot_popups(skin, file.as_ref()),
        _ => Err(
            "usage: turbo-walnut [SKIN.walnut | --show | --settings | --install | --uninstall | --update | --pin PATH | --unpin PATH | --shot SKIN TEXT FILE.png | --shot-panel SKIN FILE.png [EDGE] | --shot-popups SKIN FILE.png | --shot-settings SKIN PAGE FILE.png WIDTH]"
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

    fn loaded(text: &str) -> Config {
        let c = Config::read(text);
        Config { saved: c.table().unwrap(), ..c }
    }

    #[test]
    fn settings_keep_what_was_written_by_hand() {
        let old =
            "# mine\nskin = \"cde\" # the best\nscale = 1.5\n\n# Weather\n[[widget]]\nrun = 'echo \"a\"'\nskin = 1\n";
        // Something Turbo Walnut does not know is not its business.
        let mut c = loaded(old);
        assert_eq!((c.mistake.is_none(), c.widgets.len(), c.scale), (true, 1, 1.5));
        let same = c.written_into(old).unwrap();
        assert!(same.starts_with("# mine\nskin = \"cde\" # the best\nscale = 1.5\n"), "{same}");
        assert!(same.ends_with("\n\n# Weather\n[[widget]]\nrun = 'echo \"a\"'\nskin = 1\n"), "{same}");
        assert_eq!(c.written_into(&same).unwrap(), same);
        (c.skin, c.panel, c.autohide) = ("hi\"fi".into(), false, Some(panel::Hides::Overlapped));
        let new = c.written_into(&same).unwrap();
        let mut again = loaded(&new);
        assert_eq!(
            (&*again.skin, again.panel, again.autohide, again.scale),
            ("hi\"fi", false, Some(panel::Hides::Overlapped), 1.5)
        );
        assert!(again.widgets == c.widgets && new.starts_with("# mine\n") && new.contains("# Weather"));
        again.autohide = None;
        assert_eq!(Config::read(&again.written_into(&new).unwrap()).autohide, None);
        // From nothing, and with a mistake.
        let new = Config::default().written_into("").unwrap();
        assert!(Config::read(&new).mistake.is_none() && new.contains("hotkey"));
        assert!(Config::read("skin = cde").mistake.unwrap().contains("line 1"));
        assert!(c.written_into("skin = cde").is_err());
    }

    #[test]
    fn widgets_are_written_too() {
        let old = "skin = \"cde\"\n\n# Weather\n[[widget]]\nrun = 'a' # one\n\n# Disk\n[[widget]]\nshow = 'disk'\n\n[other]\nx = 1\n";
        let mut c = loaded(old);
        c.saved_widgets = c.widgets.clone();
        c.widgets.push(widget::Widget { show: "week".into(), ..Default::default() });
        let new = c.written_into(old).unwrap();
        assert!(new.contains("# Weather\n[[widget]]\nrun = 'a' # one\n\n# Disk\n[[widget]]\nshow = 'disk'\n"), "{new}");
        assert_eq!((Config::read(&new).widgets, new.contains("[other]\nx = 1")), (c.widgets.clone(), true));
        c.widgets.remove(0);
        c.widgets[0].wide = 200.0;
        let new = c.written_into(old).unwrap();
        assert!(
            Config::read(&new).widgets == c.widgets && !new.contains("Weather") && new.contains("[other]"),
            "{new}"
        );
        c.widgets.clear();
        let none = c.written_into(&new).unwrap();
        assert!(Config::read(&none).widgets.is_empty() && none.contains("[other]"));
        c.widgets.push(widget::Widget::default());
        assert_eq!(Config::read(&c.written_into("").unwrap()).widgets.len(), 1);
    }

    #[test]
    fn what_was_written_since_stays() {
        let old = Config::default().written_into("").unwrap();
        let mut c = loaded(&old);
        // While Turbo Walnut runs.
        let new = old.replace("scale = 1.0", "scale = 2.0") + "other = 1\n\n# New\n[[widget]]\nrun = 'x'\n";
        c.skin = "amp".into();
        let saved = c.written_into(&new).unwrap();
        let read = Config::read(&saved);
        assert_eq!((&*read.skin, read.scale, read.widgets.len()), ("amp", 2.0, 1));
        assert!(saved.contains("other = 1") && saved.contains("# New"));
        // Over several lines, it is left alone rather than lost.
        assert!(c.written_into("skin = \"\"\"\nhi\"\"\"\n[[widget]]\nrun = 'x'\n").is_err());
    }
}
