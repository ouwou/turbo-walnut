//! What opens over the volume and network icons: rows with a slider, or to pick from.

use crate::apps::App;
use crate::bluetooth::Bluetooth;
use crate::calendar::{self, Month};
use crate::light::Light;
use crate::media::{Button, Media};
use crate::network::{Network, Wireless};
use crate::skin::{Align, Element, Fill, Kind};
use crate::sound::{Program, Sound};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum About {
    Sound,
    Network,
    Update,
    Calendar,
}

/// What a row does. Levels and silence are of a program, or of everything.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Level(Option<String>, f32),
    Mute(Option<String>, bool),
    Device(String),
    Join(Wireless),
    /// Of a screen.
    Light(isize, f32),
    /// Turns it on.
    Bluetooth,
    /// A button of what an app plays.
    Press(String, Button),
    Open(&'static str),
    Update,
    Later,
    /// So many months on, or back.
    Month(i32),
    ThisMonth,
    /// The one of Windows, which knows about appointments.
    Calendar,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    symbol: &'static str,
    text: String,
    about: String,
    level: Option<f32>,
    on: bool,
    /// Of a click on the row, or on the symbol of one with a slider.
    act: Option<Act>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Flyout {
    pub about: About,
    pub rows: Vec<Row>,
    /// Above the rows.
    month: Option<Month>,
}

const WIDE: f32 = 300.0;
const EDGE: f32 = 8.0;
const LOW: f32 = 27.0;
const HIGH: f32 = 44.0;
const SYMBOL: f32 = 30.0;
/// More networks than this are left to the settings.
const NETWORKS: usize = 8;

fn speaker(level: f32, muted: bool) -> &'static str {
    match level {
        _ if muted => "\u{E74F}",
        l if l < 0.01 => "\u{E992}",
        l if l < 0.34 => "\u{E993}",
        l if l < 0.67 => "\u{E994}",
        _ => "\u{E995}",
    }
}

/// Without any look of its own.
fn plain(style: &Element) -> Element {
    Element {
        fill: None,
        hover: None,
        bevel: None,
        inner_bevel: None,
        stroke: None,
        radius: 0.0,
        text: String::new(),
        action: String::new(),
        ..style.clone()
    }
}

/// The line of a slider, how far it is, and what to take it by.
fn slider(style: &Element, track: [f32; 4], level: f32) -> [Element; 3] {
    let color = style.color.clone().unwrap_or("#ffffff".into());
    let bar = |rect, opacity| Element {
        kind: Kind::Shape,
        rect,
        opacity,
        fill: Some(Fill::One(color.clone())),
        radius: if style.radius > 0.0 { 3.0 } else { 0.0 },
        ..plain(style)
    };
    let far = track[2] * level.clamp(0.0, 1.0);
    [
        bar(track, 0.28),
        bar([track[0], track[1], far, track[3]], 1.0),
        bar([track[0] + far - 3.0, track[1] - 4.0, 6.0, track[3] + 8.0], 1.0),
    ]
}

fn level_at([left, _, wide, _]: [f32; 4], x: f32) -> f32 {
    ((x - left) / wide.max(1.0)).clamp(0.0, 1.0)
}

/// Below the previews of an app: the buttons of what it plays, and how loud it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Strip {
    pub media: Option<Media>,
    pub sound: Option<Program>,
}

impl Strip {
    const HIGH: f32 = 28.0;
    const BUTTON: f32 = 28.0;
    const PERCENT: f32 = 38.0;

    pub fn high(&self) -> f32 {
        if self.media.is_some() || self.sound.is_some() { Self::HIGH } else { 0.0 }
    }

    /// The places of the buttons and what they are, and then of the speaker and the slider.
    #[allow(clippy::type_complexity)]
    fn places(&self, [x, y, w, h]: [f32; 4]) -> (Vec<([f32; 4], Button)>, Option<([f32; 4], [f32; 4])>) {
        let at = |n: usize| [x + n as f32 * Self::BUTTON, y, Self::BUTTON, h];
        let all = [Button::Previous, Button::Toggle, Button::Next];
        let buttons: Vec<_> =
            all.into_iter().enumerate().filter(|_| self.media.is_some()).map(|(n, b)| (at(n), b)).collect();
        let speaker = at(buttons.len());
        let left = speaker[0] + Self::BUTTON + 4.0;
        let track = [left, y + h / 2.0 - 3.0, (x + w - left - Self::PERCENT - 8.0).max(8.0), 6.0];
        (buttons, self.sound.as_ref().map(|_| (speaker, track)))
    }

    /// In the look of a skin's pop-ups.
    pub fn elements(&self, style: &Element, rect: [f32; 4]) -> Vec<Element> {
        let symbol = |rect, text: &str, opacity| Element {
            kind: Kind::Button,
            rect,
            text: text.into(),
            opacity,
            font: Some("Segoe MDL2 Assets".into()),
            size: style.size * 1.1,
            weight: 400,
            align: Align::Center,
            hover: style.hover.clone().filter(|_| opacity == 1.0),
            radius: style.radius.min(6.0),
            ..plain(style)
        };
        let (buttons, sound) = self.places(rect);
        let mut out = Vec::new();
        for (rect, button) in buttons {
            let Some(m) = &self.media else { break };
            let (text, can) = match button {
                Button::Previous => ("\u{E892}", m.before),
                Button::Toggle => (m.symbol(), true),
                Button::Next => ("\u{E893}", m.after),
            };
            out.push(symbol(rect, text, if can { 1.0 } else { 0.35 }));
        }
        if let (Some((at, track)), Some(p)) = (sound, &self.sound) {
            out.push(symbol(at, speaker(p.level, p.muted), 1.0));
            out.extend(slider(style, track, p.level));
            let text = if p.muted { "off".into() } else { format!("{:.0} %", p.level * 100.0) };
            let [x, y, w, h] = rect;
            let rect = [x + w - Self::PERCENT - 4.0, y, Self::PERCENT, h];
            out.push(Element { kind: Kind::Text, rect, text, align: Align::Right, ..plain(style) });
        }
        out
    }

    pub fn act_at(&self, rect: [f32; 4], x: f32, y: f32) -> Option<Act> {
        let on = |[l, t, w, h]: [f32; 4]| x >= l && x < l + w && y >= t && y < t + h;
        let (buttons, sound) = self.places(rect);
        if let (Some((speaker, _)), Some(p)) = (sound, &self.sound)
            && on(speaker)
        {
            return Some(Act::Mute(Some(p.file.clone()), !p.muted));
        }
        let button = buttons.into_iter().find(|b| on(b.0))?.1;
        self.media.as_ref().map(|m| Act::Press(m.app.clone(), button))
    }

    pub fn has_slider_at(&self, rect: [f32; 4], x: f32, y: f32) -> bool {
        let Some((_, [l, _, w, _])) = self.places(rect).1 else { return false };
        x >= l - 6.0 && x < l + w + 6.0 && y >= rect[1] && y < rect[1] + rect[3]
    }

    /// Moves the slider to where the mouse is.
    pub fn slide(&mut self, rect: [f32; 4], x: f32) -> Option<Act> {
        let level = level_at(self.places(rect).1?.1, x);
        self.set(level)
    }

    pub fn change(&mut self, by: f32) -> Option<Act> {
        let level = (self.sound.as_ref()?.level + by).clamp(0.0, 1.0);
        self.set(level)
    }

    fn set(&mut self, level: f32) -> Option<Act> {
        let p = self.sound.as_mut()?;
        p.level = level;
        Some(Act::Level(Some(p.file.clone()), level))
    }
}

impl Row {
    fn new(symbol: &'static str, text: &str, act: Option<Act>) -> Self {
        Self { symbol, text: text.into(), about: String::new(), level: None, on: false, act }
    }

    fn slider(text: &str, of: Option<String>, level: f32, muted: bool) -> Self {
        let symbol = speaker(level, muted);
        let about = if muted { "off".into() } else { format!("{:.0} %", level * 100.0) };
        Self { about, level: Some(level), ..Self::new(symbol, text, Some(Act::Mute(of, !muted))) }
    }

    fn light(of: &Light) -> Self {
        let about = format!("{:.0} %", of.level * 100.0);
        Self { about, level: Some(of.level), ..Self::new("\u{E706}", &of.name, Some(Act::Light(of.id, of.level))) }
    }

    fn high(&self) -> f32 {
        if self.level.is_some() { HIGH } else { LOW }
    }
}

impl Flyout {
    /// `apps` tells the names of programs.
    pub fn of_sound(sound: &Sound, apps: &[App], lights: &[Light]) -> Self {
        // The screens answer late. As pop-ups grow to the top, nothing else moves if those are first.
        let mut rows: Vec<Row> = lights.iter().map(Row::light).collect();
        rows.push(Row::slider("Volume", None, sound.level, sound.muted));
        for p in &sound.programs {
            let app = apps.iter().filter(|a| !p.file.is_empty() && a.target.eq_ignore_ascii_case(&p.file));
            let name = match app.min_by_key(|a| a.title.len()) {
                _ if p.file.is_empty() => "Sounds of Windows".to_string(),
                Some(app) => app.title.clone(),
                None => std::path::Path::new(&p.file).file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            };
            rows.push(Row::slider(&name, Some(p.file.clone()), p.level, p.muted));
        }
        if sound.devices.len() > 1 {
            rows.extend(sound.devices.iter().map(|d| Row {
                on: d.used,
                ..Row::new(if d.used { "\u{E73E}" } else { "" }, &d.name, Some(Act::Device(d.id.clone())))
            }));
        }
        rows.push(Row::new("\u{E713}", "Sound settings", Some(Act::Open("ms-settings:sound"))));
        Self { about: About::Sound, rows, month: None }
    }

    pub fn of_network(network: &Network) -> Self {
        let mut rows = Vec::new();
        for (name, internet) in &network.connected {
            let about = if *internet { "connected" } else { "no internet" };
            rows.push(Row { about: about.into(), on: true, ..Row::new("\u{E774}", name, None) });
        }
        if rows.is_empty() {
            rows.push(Row::new("\u{E774}", "Not connected", None));
        }
        for w in network.around.iter().take(NETWORKS) {
            let symbol = match w.signal {
                0..25 => "\u{E872}",
                25..50 => "\u{E873}",
                50..75 => "\u{E874}",
                _ => "\u{E701}",
            };
            let about = match w {
                w if w.connected => "connected",
                w if !w.profile.is_empty() => "known",
                w if !w.locked => "open",
                _ => "",
            };
            let act = match w {
                w if w.connected => None,
                w if w.profile.is_empty() => Some(Act::Open("ms-availablenetworks:")),
                _ => Some(Act::Join(w.clone())),
            };
            rows.push(Row { about: about.into(), on: w.connected, ..Row::new(symbol, &w.name, act) });
        }
        if let Some(Bluetooth { on, connected }) = &network.bluetooth {
            let settings = Some(Act::Open("ms-settings:bluetooth"));
            let row = |name: &str, about: &str, act| Row { about: about.into(), ..Row::new("\u{E702}", name, act) };
            match on {
                false => rows.push(row("Turn on Bluetooth", "off", Some(Act::Bluetooth))),
                true if connected.is_empty() => rows.push(row("Bluetooth", "on", settings)),
                true => rows.extend(connected.iter().map(|c| row(c, "connected", settings.clone()))),
            }
        }
        rows.push(Row::new("\u{E713}", "Network settings", Some(Act::Open("ms-settings:network"))));
        Self { about: About::Network, rows, month: None }
    }

    /// A newer Turbo Walnut, and what is new in it.
    pub fn of_update(version: &str, news: &[String]) -> Self {
        let mut rows = vec![Row::new("\u{E896}", &format!("Turbo Walnut {version} is ready"), None)];
        rows.extend(news.iter().map(|n| Row::new("", n, None)));
        rows.push(Row { on: true, ..Row::new("\u{E72C}", "Update now", Some(Act::Update)) });
        rows.push(Row::new("", "Later", Some(Act::Later)));
        Self { about: About::Update, rows, month: None }
    }

    pub fn of_month(month: Month) -> Self {
        let rows = vec![Row::new("\u{E787}", "Appointments", Some(Act::Calendar))];
        Self { about: About::Calendar, rows, month: Some(month) }
    }

    fn above(&self) -> [f32; 4] {
        [EDGE, EDGE, WIDE - EDGE * 2.0, if self.month.is_some() { calendar::HIGH } else { 0.0 }]
    }

    fn places(&self) -> impl Iterator<Item = (&Row, [f32; 4])> {
        let mut top = EDGE + self.above()[3];
        self.rows.iter().map(move |r| {
            let rect = [EDGE, top, WIDE - EDGE * 2.0, r.high()];
            top += r.high();
            (r, rect)
        })
    }

    pub fn size(&self) -> [f32; 2] {
        [WIDE, self.rows.iter().map(Row::high).sum::<f32>() + self.above()[3] + EDGE * 2.0]
    }

    fn track([x, y, w, _]: [f32; 4]) -> [f32; 4] {
        [x + SYMBOL, y + 28.0, w - SYMBOL - 8.0, 6.0]
    }

    /// In the look of a skin's pop-ups.
    pub fn elements(&self, style: &Element) -> Vec<Element> {
        let plain = plain(style);
        let mut out = self.month.map(|m| m.elements(style, &plain, self.above())).unwrap_or_default();
        for (row, rect) in self.places() {
            let [x, y, w, h] = rect;
            if row.act.is_some() && row.level.is_none() || row.on {
                let hover = style.hover.clone();
                let fill = hover.clone().filter(|_| row.on);
                out.push(Element {
                    kind: Kind::Shape,
                    rect,
                    fill,
                    hover,
                    radius: style.radius.min(6.0),
                    ..plain.clone()
                });
            }
            let line = if row.level.is_some() { 26.0 } else { h };
            let text =
                |rect, text: &str, align| Element { kind: Kind::Text, rect, text: text.into(), align, ..plain.clone() };
            let symbol = text([x, y, SYMBOL, h], row.symbol, Align::Center);
            out.push(Element {
                font: Some("Segoe MDL2 Assets".into()),
                size: style.size * 1.15,
                weight: 400,
                ..symbol
            });
            let right = if row.about.is_empty() { 0.0 } else { 76.0 };
            out.push(text([x + SYMBOL, y, w - SYMBOL - right - 8.0, line], &row.text, Align::Left));
            if right > 0.0 {
                out.push(text([x + w - right - 8.0, y, right, line], &row.about, Align::Right));
            }
            if let Some(level) = row.level {
                out.extend(slider(style, Self::track(rect), level));
            }
        }
        out
    }

    /// The slider at a place, if it can be taken there.
    pub fn slider_at(&self, x: f32, y: f32) -> Option<usize> {
        self.places().position(|(r, [l, t, w, h])| {
            r.level.is_some() && x >= l + SYMBOL - 6.0 && x < l + w && y >= t + 18.0 && y < t + h
        })
    }

    /// Moves a slider to where the mouse is.
    pub fn slide(&mut self, row: usize, x: f32) -> Option<Act> {
        let level = level_at(Self::track(self.places().nth(row)?.1), x);
        self.set(row, level)
    }

    /// The wheel over a slider.
    pub fn turn(&mut self, x: f32, y: f32, by: f32) -> Option<Act> {
        let on = |[l, t, w, h]: [f32; 4]| x >= l && x < l + w && y >= t && y < t + h;
        let row = self.places().position(|(r, rect)| r.level.is_some() && on(rect))?;
        let level = (self.rows[row].level? + by).clamp(0.0, 1.0);
        self.set(row, level)
    }

    fn set(&mut self, row: usize, level: f32) -> Option<Act> {
        let row = self.rows.get_mut(row)?;
        match row.act.clone()? {
            Act::Mute(of, _) => {
                *row = Row::slider(&row.text, of.clone(), level, false);
                Some(Act::Level(of, level))
            }
            Act::Light(id, _) => {
                *row = Row::light(&Light { id, name: row.text.clone(), level });
                Some(Act::Light(id, level))
            }
            _ => None,
        }
    }

    pub fn act_at(&self, x: f32, y: f32) -> Option<Act> {
        if let Some(act) = self.month.and_then(|_| Month::act_at(self.above(), x, y)) {
            return Some(act);
        }
        let (row, [l, ..]) = self.places().find(|(_, [l, t, w, h])| x >= *l && x < l + w && y >= *t && y < t + h)?;
        row.act.clone().filter(|_| row.level.is_none() || x < l + SYMBOL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::Device;

    fn sound() -> Flyout {
        let device = |id: &str, used| Device { id: id.into(), name: id.into(), used };
        let program = Program { file: r"C:\a\Game.exe".into(), level: 0.5, muted: true };
        let devices = vec![device("speakers", true), device("phones", false)];
        Flyout::of_sound(&Sound { level: 0.3, muted: false, devices, programs: vec![program] }, &[], &[])
    }

    #[test]
    fn sliders_follow_the_mouse() {
        let mut f = sound();
        assert_eq!(
            f.rows.iter().map(|r| &*r.text).collect::<Vec<_>>(),
            ["Volume", "Game", "speakers", "phones", "Sound settings"]
        );
        let y = EDGE + 30.0;
        assert_eq!(
            (f.slider_at(150.0, y), f.slider_at(150.0, y + HIGH), f.slider_at(12.0, y)),
            (Some(0), Some(1), None)
        );
        assert_eq!(f.slide(0, -50.0), Some(Act::Level(None, 0.0)));
        assert_eq!(f.slide(0, 5000.0), Some(Act::Level(None, 1.0)));
        // One that was off is heard again.
        assert!(matches!(f.slide(1, 150.0), Some(Act::Level(Some(_), l)) if l > 0.3 && l < 0.7));
        assert_eq!(f.rows[1].act, Some(Act::Mute(Some(r"C:\a\Game.exe".into()), true)));
    }

    #[test]
    fn screens_have_sliders_too() {
        let quiet = Sound { level: 0.5, muted: false, devices: vec![], programs: vec![] };
        let light = Light { id: 7, name: "Brightness".into(), level: 0.5 };
        let mut f = Flyout::of_sound(&quiet, &[], &[light]);
        assert_eq!((&*f.rows[0].text, &*f.rows[1].text), ("Brightness", "Volume"));
        assert_eq!(f.slide(0, 5000.0), Some(Act::Light(7, 1.0)));
        assert_eq!(f.turn(100.0, EDGE + 5.0, -0.25), Some(Act::Light(7, 0.75)));
        assert_eq!(f.turn(100.0, EDGE + HIGH + 5.0, -0.25), Some(Act::Level(None, 0.25)));
        assert_eq!(f.turn(100.0, EDGE + HIGH * 2.0 + 5.0, -0.25), None);
    }

    #[test]
    fn bluetooth_is_only_turned_on() {
        let of = |on, connected: &[&str]| {
            let connected = connected.iter().map(|c| c.to_string()).collect();
            Flyout::of_network(&Network { bluetooth: Some(Bluetooth { on, connected }), ..Network::default() }).rows
        };
        assert_eq!(of(false, &[])[1].act, Some(Act::Bluetooth));
        assert!(of(true, &[]).iter().chain(&of(true, &["Mouse", "Phones"])).all(|r| r.act != Some(Act::Bluetooth)));
        assert_eq!((of(true, &["Mouse", "Phones"]).len(), Flyout::of_network(&Network::default()).rows.len()), (4, 2));
    }

    #[test]
    fn what_an_app_plays_is_below_its_previews() {
        let sound = Program { file: "a".into(), level: 0.5, muted: false };
        let media = Media { app: "A".into(), after: true, ..Media::default() };
        let mut both = Strip { media: Some(media), sound: Some(sound) };
        let rect = [4.0, 100.0, 230.0, both.high()];
        let press = |b| Some(Act::Press("A".into(), b));
        assert_eq!(both.act_at(rect, 10.0, 110.0), press(Button::Previous));
        assert_eq!(both.act_at(rect, 40.0, 110.0), press(Button::Toggle));
        assert_eq!(both.act_at(rect, 70.0, 110.0), press(Button::Next));
        assert_eq!(both.act_at(rect, 100.0, 110.0), Some(Act::Mute(Some("a".into()), true)));
        assert_eq!((both.act_at(rect, 10.0, 90.0), both.has_slider_at(rect, 10.0, 110.0)), (None, false));
        assert!(both.has_slider_at(rect, 150.0, 110.0));
        assert_eq!(both.slide(rect, 900.0), Some(Act::Level(Some("a".into()), 1.0)));
        assert_eq!(both.change(-0.25), Some(Act::Level(Some("a".into()), 0.75)));
        let style = crate::skin::load(crate::skin::DEFAULT).unwrap().panel.unwrap().popup;
        let inside = |e: &Element| e.rect[0] >= 4.0 && e.rect[0] + e.rect[2] <= 234.0;
        assert!(both.elements(&style, rect).iter().all(inside));
        // Only the volume moves to the left, and nothing takes no room.
        both.media = None;
        assert_eq!(both.act_at(rect, 10.0, 110.0), Some(Act::Mute(Some("a".into()), true)));
        assert_eq!(Strip::default().high(), 0.0);
        assert!(Strip::default().elements(&style, rect).is_empty());
    }

    #[test]
    fn a_click_does_what_the_row_says() {
        let f = sound();
        assert_eq!(f.act_at(12.0, EDGE + 5.0), Some(Act::Mute(None, true)));
        assert_eq!(f.act_at(150.0, EDGE + 5.0), None);
        assert_eq!(f.act_at(150.0, EDGE + HIGH * 2.0 + LOW + 5.0), Some(Act::Device("phones".into())));
        assert_eq!((f.act_at(150.0, 2.0), f.act_at(150.0, 5000.0)), (None, None));
        let [w, h] = f.size();
        let style = crate::skin::load(crate::skin::DEFAULT).unwrap().panel.unwrap().popup;
        let inside = |e: &Element| e.rect[0] >= 0.0 && e.rect[0] + e.rect[2] <= w && e.rect[1] + e.rect[3] <= h;
        assert!(f.elements(&style).iter().all(inside));
    }
}
