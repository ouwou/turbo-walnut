//! What comes up for what is typed. The order only depends on the text: what arrives later is
//! added at the end, and never moves or removes what is there already.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::apps::App;
use crate::issai::{Found, Issai};
use crate::math;
use crate::pages::PAGES;
use crate::rank::{Name, Typed, fit};
use crate::running;
use crate::skin;
use crate::store;

const MOST_APPS: usize = 40;
const MOST_FILES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Lock,
    Sleep,
    Restart,
    ShutDown,
    Quit,
    OpenSkins,
    Share,
    Panel,
    Autohide,
    WindowsKey,
    Autostart,
    Update,
    Updates,
    Settings,
}

const LEAVE: [Command; 4] = [Command::Lock, Command::Sleep, Command::Restart, Command::ShutDown];
const COMMANDS: [(&str, &str, Command); 14] = [
    ("Turbo Walnut settings", "Skins, taskbar, Start menu and widgets", Command::Settings),
    ("Lock", "Lock this computer", Command::Lock),
    ("Sleep", "Put this computer to sleep", Command::Sleep),
    ("Restart", "Restart this computer", Command::Restart),
    ("Shut down", "Shut down this computer", Command::ShutDown),
    ("Quit Turbo Walnut", "Return to the Windows taskbar and Start menu", Command::Quit),
    ("Open skins folder", "View and edit skin files", Command::OpenSkins),
    ("Export skin", "Save the current skin as a file to share", Command::Share),
    ("Switch taskbar", "Turbo Walnut or Windows taskbar", Command::Panel),
    ("Auto-hide taskbar", "Turn on or off", Command::Autohide),
    ("Windows key", "Turn on or off for Turbo Walnut", Command::WindowsKey),
    ("Start with Windows", "Turn on or off", Command::Autostart),
    ("Check for updates", "Install the latest version of Turbo Walnut", Command::Update),
    ("Automatic updates", "Turn on or off", Command::Updates),
];

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// What Windows starts it by, and its program.
    App(String, String),
    File(String),
    Command(Command),
    Skin(String),
    Copy(String),
    /// A page of the Settings app.
    Page(&'static str),
    /// Ends all processes of a program.
    End(String),
    /// Opens or closes a folder of apps, by its place among them.
    Group(String),
    /// More files for a text, in issai.
    More(String),
}

impl Action {
    /// Too much would be lost if it was picked by mistake.
    pub fn asks_first(&self) -> bool {
        matches!(self, Self::End(_) | Self::Command(Command::Restart | Command::ShutDown | Command::Sleep))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub title: String,
    pub marks: Vec<Range<usize>>,
    pub about: String,
    pub action: Action,
    /// A file of which nothing may be written down, as its drive is encrypted or nobody knows.
    pub private: bool,
    /// In how many folders it is, where those are shown.
    pub depth: usize,
}

impl Item {
    /// What Windows knows its icon by.
    pub fn icon(&self) -> Option<String> {
        match &self.action {
            Action::App(id, _) => Some(format!(r"shell:AppsFolder\{id}")),
            Action::File(path) => Some(path.clone()),
            Action::Group(_) => Some("in:imageres.dll,-3".into()),
            _ => None,
        }
    }

    /// Shown where there is no icon.
    pub fn symbol(&self) -> &'static str {
        match &self.action {
            Action::Command(Command::Settings) => "\u{E713}",
            Action::Command(_) => "\u{E7E8}",
            Action::Skin(_) => "\u{E790}",
            Action::Copy(_) => "\u{E8EF}",
            Action::Page(_) => "\u{E713}",
            Action::End(_) => "\u{E711}",
            Action::More(_) => "\u{E721}",
            Action::Group(_) => "\u{E8B7}",
            _ => "\u{E8A5}",
        }
    }

    fn key(&self) -> Option<String> {
        match &self.action {
            Action::App(id, _) => Some(id.to_lowercase()),
            Action::Command(c) => Some(format!("command:{c:?}")),
            Action::Page(id) => Some(format!("page:{id}")),
            // Not the path, as nobody else has to know which files are opened.
            Action::File(path) if !self.private => Some(format!("file:{:016x}", hash(&path.to_lowercase()))),
            _ => None,
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
struct Pick {
    typed: String,
    item: String,
    times: f32,
    last: u64,
}

/// How often an app was opened, in whatever way.
#[derive(Deserialize, Serialize)]
struct Open {
    app: String,
    times: f32,
    last: u64,
}

/// What was picked after typing what, and what is opened a lot. Kept in a file on this computer only.
#[derive(Default, Deserialize, Serialize)]
pub struct Memory {
    /// What Open-Shell had counted was taken over.
    #[serde(default)]
    pub imported: bool,
    /// All files in here are of drives whose names may be written down.
    #[serde(default)]
    files_are_public: bool,
    #[serde(default)]
    pick: Vec<Pick>,
    #[serde(default)]
    open: Vec<Open>,
}

/// In days, after which something counts half.
const PICKS_FADE: f32 = 30.0;
const OPENS_FADE: f32 = 45.0;
/// What was opened within so many seconds was opened once.
const ONCE: u64 = 60;

impl Memory {
    pub fn load() -> Self {
        let mut memory: Self = store::load(&crate::home().join("learned.toml"));
        // Written before it was known which files are private.
        if !memory.files_are_public {
            memory.files_are_public = true;
            let before = memory.pick.len();
            memory.pick.retain(|p| !p.item.starts_with("file:"));
            if memory.pick.len() != before {
                let _ = memory.save();
            }
        }
        memory
    }

    pub fn save(&self) -> std::io::Result<()> {
        store::save(&crate::home().join("learned.toml"), self)
    }

    pub fn picked(&mut self, typed: &str, item: &Item, now: u64) {
        let Some(key) = item.key() else { return };
        if matches!(item.action, Action::App(..)) {
            self.opened(&key, now);
        }
        let typed = typed.trim().to_lowercase();
        if !typed.is_empty() {
            match self.pick.iter_mut().find(|p| p.typed == typed && p.item == key) {
                Some(p) => (p.times, p.last) = (faded(p.times, p.last, now, PICKS_FADE) + 1.0, now),
                None => self.pick.push(Pick { typed, item: key, times: 1.0, last: now }),
            }
        }
        self.pick.retain(|p| faded(p.times, p.last, now, PICKS_FADE) > 0.05);
    }

    /// True if that is news.
    pub fn opened(&mut self, app: &str, now: u64) -> bool {
        let app = app.to_lowercase();
        match self.open.iter_mut().find(|o| o.app == app) {
            Some(o) if now.saturating_sub(o.last) < ONCE => return false,
            Some(o) => (o.times, o.last) = (faded(o.times, o.last, now, OPENS_FADE) + 1.0, now),
            None => self.open.push(Open { app, times: 1.0, last: now }),
        }
        self.open.retain(|o| faded(o.times, o.last, now, OPENS_FADE) > 0.02);
        true
    }

    /// Takes over what another start menu counted: how often, and when last.
    pub fn import(&mut self, app: &str, times: f32, last: u64) {
        let app = app.to_lowercase();
        // Of years, which should not weigh much more than what is done now. The order stays.
        let times = 60.0 * (1.0 - (-times / 60.0).exp());
        match self.open.iter_mut().find(|o| o.app == app) {
            Some(o) => (o.times, o.last) = (o.times + times, o.last.max(last)),
            None => self.open.push(Open { app, times, last }),
        }
    }

    /// Also what Windows had counted, which is not read again.
    pub fn forget_all(&mut self) {
        (self.pick, self.open) = Default::default();
        self.imported = true;
    }

    pub fn forget(&mut self, item: &Item) {
        if let Some(key) = item.key() {
            self.pick.retain(|p| p.item != key);
            self.open.retain(|o| o.app != key);
        }
    }

    fn times_opened(&self, now: u64) -> HashMap<&str, f32> {
        self.open.iter().map(|o| (&*o.app, faded(o.times, o.last, now, OPENS_FADE))).collect()
    }

    /// How much more each item is wanted for a text. Once is enough to come before what fits as well.
    fn wanted(&self, typed: &str, now: u64) -> HashMap<&str, f32> {
        let typed = typed.trim().to_lowercase();
        let mut out: HashMap<&str, f32> = HashMap::new();
        if typed.is_empty() {
            return out;
        }
        for p in &self.pick {
            // Picked after "tele", it is also what "te" is likely to become, and "teleg" too.
            let near = match () {
                _ if p.typed == typed => 1.0,
                _ if !p.typed.is_empty() && (p.typed.starts_with(&typed) || typed.starts_with(&p.typed)) => 0.5,
                _ => continue,
            };
            let times = faded(p.times, p.last, now, PICKS_FADE);
            *out.entry(&p.item).or_default() += near * (34.0 * times.min(1.0) + 6.0 * (times - 1.0).clamp(0.0, 4.0));
        }
        out.values_mut().for_each(|v| *v = v.min(58.0));
        out
    }

    /// Those that were opened after such a text first. The others keep their order.
    pub fn sort(&self, typed: &str, items: &mut [Item], now: u64) {
        let wanted = self.wanted(typed, now);
        let of = |i: &Item| i.key().and_then(|k| wanted.get(&*k).copied()).unwrap_or(0.0);
        items.sort_by(|a, b| of(b).total_cmp(&of(a)));
    }
}

fn faded(times: f32, last: u64, now: u64, days: f32) -> f32 {
    times * 0.5f32.powf(now.saturating_sub(last) as f32 / 86_400.0 / days)
}

/// How much what is used a lot moves up: past what only fits a little better, but not past
/// everything. Twice as often always counts the same.
fn habit(times: f32) -> f32 {
    (4.5 * (1.0 + times).log2()).min(27.0)
}

fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// All apps, in the folders of the start menu. `open` has those whose content is seen.
pub fn programs(apps: &[App], open: &HashSet<String>) -> Vec<Item> {
    let mut out = vec![];
    add_programs(apps, open, "", 0, &mut out);
    out
}

fn add_programs(apps: &[App], open: &HashSet<String>, folder: &str, depth: usize, out: &mut Vec<Item>) {
    let by_name = |a: &str, b: &str| a.to_lowercase().cmp(&b.to_lowercase());
    let mut here: Vec<&App> = apps.iter().filter(|a| a.folder == folder).collect();
    here.sort_by(|a, b| by_name(&a.title, &b.title).then_with(|| a.id.cmp(&b.id)));
    out.extend(here.into_iter().map(|a| Item {
        title: a.title.clone(),
        marks: vec![],
        about: a.about.clone(),
        action: Action::App(a.id.clone(), a.target.clone()),
        private: false,
        depth,
    }));
    // The folders in this one come after its apps, as in Windows 7.
    let start = if folder.is_empty() { String::new() } else { format!(r"{folder}\") };
    let inner = apps.iter().filter_map(|a| a.folder.strip_prefix(&*start)?.split('\\').next());
    let mut folders: Vec<&str> = inner.filter(|f| !f.is_empty()).collect();
    folders.sort_by(|a, b| by_name(a, b));
    folders.dedup();
    for name in folders {
        let path = format!("{start}{name}");
        let shown = open.contains(&path);
        let (title, action) = (name.to_string(), Action::Group(path.clone()));
        out.push(Item { title, marks: vec![], about: String::new(), action, private: false, depth });
        if shown {
            add_programs(apps, open, &path, depth + 1, out);
        }
    }
}

/// Everything but files.
pub fn find(text: &str, apps: &[App], memory: &Memory, now: u64) -> Vec<Item> {
    let typed = Typed::new(text);
    let wanted = memory.wanted(text, now);
    let opened = memory.times_opened(now);
    let more = |key: &str| wanted.get(key).copied().unwrap_or(0.0);
    let mut out: Vec<(f32, Item)> = Vec::new();
    for a in apps {
        let mut item = Item {
            title: a.title.clone(),
            marks: vec![],
            about: a.about.clone(),
            action: Action::App(a.id.clone(), a.target.clone()),
            private: false,
            depth: 0,
        };
        let key = a.id.to_lowercase();
        // Windows counts too, where it is allowed to.
        let times = opened.get(&*key).copied().unwrap_or(0.0).max(a.used);
        if typed.len() == 0 {
            // Without a text, what is used most.
            if !a.minor && times > 0.0 {
                out.push((times, item));
            }
        } else if let Some(f) = fit(&typed, &a.name, &a.others) {
            item.marks = f.marks;
            out.push((f.score + more(&key) + habit(times) - if a.minor { 30.0 } else { 0.0 }, item));
        }
    }
    if typed.len() == 0 && out.is_empty() {
        let all = apps.iter().filter(|a| !a.minor);
        out.extend(all.map(|a| {
            let action = Action::App(a.id.clone(), a.target.clone());
            (
                0.0,
                Item {
                    title: a.title.clone(),
                    marks: vec![],
                    about: a.about.clone(),
                    action,
                    private: false,
                    depth: 0,
                },
            )
        }));
    }
    // And what one for all ways to leave types.
    if text.trim().eq_ignore_ascii_case("power menu") {
        out = (0u8..)
            .zip(COMMANDS.iter().filter(|c| LEAVE.contains(&c.2)))
            .map(|(n, &(title, about, command))| {
                let action = Action::Command(command);
                (
                    -(n as f32),
                    Item { title: title.into(), marks: vec![], about: about.into(), action, private: false, depth: 0 },
                )
            })
            .collect();
    } else if typed.len() >= 2 {
        for (title, about, command) in COMMANDS {
            if let Some(f) = fit(&typed, &Name::new(title), &[]) {
                let action = Action::Command(command);
                let item =
                    Item { title: title.into(), marks: f.marks, about: about.into(), action, private: false, depth: 0 };
                out.push((f.score - 8.0 + more(&item.key().unwrap_or_default()), item));
            }
        }
        for p in PAGES.iter() {
            // Not what only has the letters somewhere in it, as there are many.
            if let Some(f) = fit(&typed, &p.name, &p.others).filter(|f| f.score > 55.0) {
                let action = Action::Page(p.id);
                let item = Item {
                    title: p.title.into(),
                    marks: f.marks,
                    about: "Settings".into(),
                    action,
                    private: false,
                    depth: 0,
                };
                out.push((f.score - 10.0 + more(&item.key().unwrap_or_default()), item));
            }
        }
        out.extend(to_end(text).into_iter().map(|i| (99.0, i)));
        let skins = text.trim().to_lowercase();
        if let Some(rest) = skins.strip_prefix("skin") {
            let wanted = rest.trim_start_matches('s').trim();
            for (id, name) in skin::named() {
                if !id.to_lowercase().contains(wanted) && !name.to_lowercase().contains(wanted) {
                    continue;
                }
                let action = Action::Skin(id);
                let item = Item { title: name, marks: vec![], about: "Skin".into(), action, private: false, depth: 0 };
                out.push((99.0, item));
            }
        }
    }
    // Equal ones by name and then by id, so that they are always in the same order.
    let id = |i: &Item| i.key().unwrap_or_default();
    out.sort_by(|(a, x), (b, y)| b.total_cmp(a).then_with(|| x.title.cmp(&y.title)).then_with(|| id(x).cmp(&id(y))));
    out.truncate(MOST_APPS);
    let mut out: Vec<Item> = out.into_iter().map(|o| o.1).collect();
    if let Some(a) = math::answer(text) {
        out.insert(
            0,
            Item {
                title: a.shown,
                marks: vec![],
                about: "Press Enter to copy".into(),
                action: Action::Copy(a.plain),
                private: false,
                depth: 0,
            },
        );
    }
    out
}

/// What runs, for "kill" and a part of its name.
fn to_end(text: &str) -> Vec<Item> {
    let text = text.trim_start().to_lowercase();
    let Some(name) = text.strip_prefix("kill ").map(str::trim) else { return vec![] };
    let fits = running::programs().into_iter().filter(|(program, _)| program.to_lowercase().contains(name));
    let item = |(program, count): (String, usize)| Item {
        title: format!("Kill {program}"),
        marks: vec![],
        about: if count == 1 { "1 process".into() } else { format!("{count} processes") },
        action: Action::End(program),
        private: true,
        depth: 0,
    };
    fits.map(item).collect()
}

/// Asks issai, which has an index of every file name. Without issai there are no files.
pub fn files(text: &str, issai: &mut Issai) -> Vec<Item> {
    let mut out = best_files(text, issai.find(text));
    if crate::issai::takes_text() {
        let text = text.trim().to_string();
        let title = format!("Search for \u{201c}{text}\u{201d} in issai");
        out.push(Item {
            title,
            marks: vec![],
            about: "All files".into(),
            action: Action::More(text),
            private: false,
            depth: 0,
        });
    }
    out
}

fn best_files(text: &str, files: Vec<Found>) -> Vec<Item> {
    let typed = Typed::new(text);
    let mut out: Vec<(f32, Item)> = files
        .into_iter()
        .filter_map(|Found { path, private }| {
            let p = Path::new(&path);
            let title = p.file_name()?.to_string_lossy().into_owned();
            let f = fit(&typed, &Name::new(&title), &[])?;
            let about = p.parent()?.to_string_lossy().into_owned();
            let score = f.score - noise(&path);
            Some((score, Item { title, marks: f.marks, about, action: Action::File(path), private, depth: 0 }))
        })
        .filter(|f| f.0 > 20.0)
        .collect();
    // Stable, so newer files stay first among equals.
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.truncate(MOST_FILES);
    out.into_iter().map(|o| o.1).collect()
}

/// Files that programs keep for themselves.
fn noise(path: &str) -> f32 {
    let path = path.to_lowercase();
    let folders = [
        r"\appdata\",
        r"\windows\",
        r"\programdata\",
        r"\program files",
        r"\$recycle.bin\",
        r"\node_modules\",
        r"\.git\",
        r"\target\",
        r"\temp\",
        r"\cache",
        r"\recent\",
        r"\.",
    ];
    folders.iter().filter(|f| path.contains(*f)).count() as f32 * 25.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(title: &str, id: &str) -> App {
        App {
            title: title.into(),
            id: id.into(),
            target: String::new(),
            about: String::new(),
            name: Name::new(title),
            others: vec![],
            folder: String::new(),
            minor: false,
            used: 0.0,
        }
    }

    fn first(text: &str, apps: &[App], memory: &Memory) -> String {
        find(text, apps, memory, 1000)[0].icon().unwrap()
    }

    #[test]
    fn the_same_text_gives_the_same_order() {
        let mut apps = vec![app("Telegram", "b"), app("Telegram", "a"), app("Telegram", "c")];
        let order =
            |apps: &[App]| find("tele", apps, &Memory::default(), 0).iter().map(|i| i.icon()).collect::<Vec<_>>();
        let before = order(&apps);
        apps.reverse();
        assert_eq!(before, order(&apps));
    }

    #[test]
    fn the_power_menu_only_has_ways_to_leave() {
        let all = find("power menu", &[app("PowerShell", "a")], &Memory::default(), 0);
        let titles: Vec<&str> = all.iter().map(|i| &*i.title).collect();
        assert_eq!(titles[..4], ["Lock", "Sleep", "Restart", "Shut down"]);
        assert!(!titles.contains(&"PowerShell"));
    }

    #[test]
    fn learns_which_of_two_is_meant() {
        let apps = [app("Telegram", "a"), app("Telegram", "b")];
        let mut memory = Memory::default();
        assert!(first("tele", &apps, &memory).ends_with(r"\a"));
        let second = find("tele", &apps, &memory, 1000)[1].clone();
        memory.picked("tele", &second, 1000);
        assert!(first("tele", &apps, &memory).ends_with(r"\b"));
        assert!(first("te", &apps, &memory).ends_with(r"\b"));
        let text = toml::to_string(&memory).unwrap();
        assert!(first("tele", &apps, &toml::from_str(&text).unwrap()).ends_with(r"\b"));
    }

    #[test]
    fn what_is_used_a_lot_comes_first() {
        let apps = [app("Object Browser", "a"), app("OBS Studio", "b"), app("Roblox Studio", "c")];
        let mut memory = Memory::default();
        assert!(first("ob", &apps, &memory).ends_with(r"\b"));
        memory.import("a", 20.0, 1000);
        assert!(first("ob", &apps, &memory).ends_with(r"\a"));
        memory.import("b", 116.0, 1000);
        assert!(first("ob", &apps, &memory).ends_with(r"\b"));
        // Used even more, but the letters are only somewhere in it.
        memory.import("c", 5000.0, 1000);
        assert!(first("ob", &apps, &memory).ends_with(r"\b"));
    }

    #[test]
    fn habits_change() {
        let apps = [app("Firefox", "old"), app("Fiddler", "new")];
        let mut memory = Memory::default();
        memory.import("old", 60.0, 0);
        let day = |d: u64| d * 86_400;
        assert!(find("fi", &apps, &memory, day(1))[0].icon().unwrap().ends_with("old"));
        for d in 200..220 {
            assert!(memory.opened("new", day(d)));
            assert!(!memory.opened("new", day(d) + 5), "the window of what was picked");
        }
        assert!(find("fi", &apps, &memory, day(220))[0].icon().unwrap().ends_with("new"));
    }

    #[test]
    fn learns_from_one_pick_and_forgets() {
        let apps = [app("Telegram", "a"), app("Terminal", "b")];
        let mut memory = Memory::default();
        memory.import("a", 60.0, 1000);
        let terminal = find("te", &apps, &memory, 1000)[1].clone();
        memory.picked("te", &terminal, 1000);
        assert!(["te", "t", "ter"].iter().all(|t| first(t, &apps, &memory).ends_with(r"\b") || *t == "t"));
        memory.forget(&terminal);
        assert!(first("te", &apps, &memory).ends_with(r"\a"));
    }

    #[test]
    fn files_that_were_opened_come_first() {
        let file = |p: &str| Item {
            title: p.into(),
            marks: vec![],
            about: String::new(),
            action: Action::File(p.into()),
            private: false,
            depth: 0,
        };
        let mut files = vec![file("a"), file("b"), file("c")];
        let mut memory = Memory::default();
        memory.picked("rep", &files[2].clone(), 1000);
        memory.sort("repo", &mut files, 1000);
        assert_eq!(files.iter().map(|f| &*f.title).collect::<Vec<_>>(), ["c", "a", "b"]);
        // Neither the file nor the text.
        files[1].private = true;
        memory.picked("secret", &files[1].clone(), 1000);
        assert!(!toml::to_string(&memory).unwrap().contains("secret"));
    }

    #[test]
    #[ignore = "prints what is found here"]
    fn prints_what_comes_first() {
        use windows::Win32::System::Com::*;
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
        let apps = crate::apps::list();
        let mut memory = Memory::default();
        crate::apps::import_counts(&apps, &mut memory);
        println!("{} apps, {} counted", apps.len(), memory.open.len());
        for text in ["", "ob", "te", "di", "v", "f", "s", "code", "fire", "st", "da", "an", "p", "w"] {
            let found = find(text, &apps, &memory, crate::now());
            let names: Vec<_> = found.iter().take(5).map(|i| &*i.title).collect();
            println!("{text:>5}: {}", names.join(" | "));
        }
    }

    #[test]
    fn finds_pages_of_the_settings_after_apps() {
        let apps = [app("Sound Recorder", "a")];
        let memory = Memory::default();
        let found = find("sound", &apps, &memory, 0);
        assert!(found[0].icon().is_some() && found.iter().any(|i| i.action == Action::Page("sound")));
        for (text, page) in [
            ("bluetooth", "bluetooth"),
            ("wifi", "network-wifi"),
            ("wallpaper", "personalization-background"),
            ("dark mode", "personalization-colors"),
            ("uninstall", "appsfeatures"),
            ("resolution", "display"),
        ] {
            assert_eq!(find(text, &[], &memory, 0)[0].action, Action::Page(page), "{text}");
        }
    }

    #[test]
    fn kills_only_when_asked() {
        // This test itself, by its name.
        let own = std::env::current_exe().unwrap().file_stem().unwrap().to_string_lossy().into_owned();
        let of = |text: String| find(&text, &[], &Memory::default(), 0);
        let ends = |i: &Item| matches!(i.action, Action::End(_));
        let found = of(format!("kill {}", own.to_uppercase()));
        assert!(found[0].action == Action::End(own.clone()) && found[0].action.asks_first());
        assert!(!of(own).iter().any(ends) && !of("kill".into()).iter().any(ends));
        assert!(!of("kill explorer".into()).iter().any(ends));
    }

    #[test]
    fn calculates_and_lists_skins() {
        assert_eq!(find("2+2", &[], &Memory::default(), 0)[0].action, Action::Copy("4".into()));
        let skins = find("skins", &[], &Memory::default(), 0);
        assert!(skins.iter().filter(|i| matches!(i.action, Action::Skin(_))).count() >= 3);
    }

    #[test]
    fn files_of_programs_come_last() {
        let paths = [r"C:\Users\a\AppData\Local\x\report.txt", r"D:\work\report.docx"];
        let found = best_files("report", paths.map(|p| Found { path: p.into(), private: true }).into());
        assert_eq!(found[0].about, r"D:\work");
    }

    #[test]
    fn lists_programs_in_folders() {
        let of = |title: &str, folder: &str| App { folder: folder.into(), ..app(title, title) };
        let apps = [of("b", ""), of("A", ""), of("Cell", r"Tools\Inner"), of("Pen", "Tools"), of("Go", "Games")];
        let seen = |open: &[&str]| -> Vec<String> {
            let open = open.iter().map(|o| o.to_string()).collect();
            programs(&apps, &open).iter().map(|i| format!("{}{}", "-".repeat(i.depth), i.title)).collect()
        };
        assert_eq!(seen(&[]), ["A", "b", "Games", "Tools"]);
        assert_eq!(seen(&["Tools"]), ["A", "b", "Games", "Tools", "-Pen", "-Inner"]);
        // Nothing of what is in a closed one, even if that is open itself.
        assert_eq!(seen(&[r"Tools\Inner"]), seen(&[]));
        assert_eq!(seen(&["Tools", r"Tools\Inner"]).last().unwrap(), "--Cell");
    }
}
