//! What plays, in whichever program, and its buttons. Windows says when something changes, so
//! nothing is done in between.

use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Duration;

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::Result;

use crate::apps;

/// A new song changes several things one after the other.
const TOGETHER: Duration = Duration::from_millis(60);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Media {
    /// The id of the app, as it gave it.
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Whether there is something before and after this.
    pub before: bool,
    pub after: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Toggle,
    Next,
    Previous,
}

enum Order {
    Look,
    Press(String, Button),
    End,
}

/// Listens until it is dropped.
pub struct Player(Sender<Order>);

impl Player {
    /// `tell` gets all that plays or is paused, what is likely meant first.
    pub fn start(tell: impl Fn(Vec<Media>) + Send + 'static) -> Self {
        let (sender, orders) = channel();
        let own = sender.clone();
        thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            // Some editions of Windows come without it.
            let Ok(manager) = Manager::RequestAsync().and_then(|m| m.join()) else { return };
            let look = || {
                let own = own.clone();
                move || {
                    let _ = own.send(Order::Look);
                    Ok(())
                }
            };
            let (f, g) = (look(), look());
            let of_all = [
                manager.SessionsChanged(&TypedEventHandler::new(move |_, _| f())),
                manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| g())),
            ];
            let mut watched: Vec<(Session, [Result<i64>; 2])> = Vec::new();
            let mut told = Vec::new();
            let forget = |watched: &mut Vec<(Session, [Result<i64>; 2])>| {
                for (s, [a, b]) in watched.drain(..) {
                    let _ = a.and_then(|t| s.RemovePlaybackInfoChanged(t));
                    let _ = b.and_then(|t| s.RemoveMediaPropertiesChanged(t));
                }
            };
            let _ = own.send(Order::Look);
            'all: while let Ok(first) = orders.recv() {
                let mut next = Some(first);
                while let Some(order) = next {
                    match order {
                        Order::Look => {}
                        Order::Press(app, button) => press(&manager, &app, button),
                        Order::End => break 'all,
                    }
                    next = orders.recv_timeout(TOGETHER).ok();
                }
                // Those that are new are listened to before they are read, so that nothing is missed.
                let sessions: Vec<Session> = manager.GetSessions().map(|s| s.into_iter().collect()).unwrap_or_default();
                let old = std::mem::take(&mut watched);
                for s in &sessions {
                    let (f, g) = (look(), look());
                    let tokens = [
                        s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| f())),
                        s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| g())),
                    ];
                    watched.push((s.clone(), tokens));
                }
                forget(&mut { old });
                let current = manager.GetCurrentSession().and_then(|s| s.SourceAppUserModelId()).unwrap_or_default();
                let mut all: Vec<Media> = sessions.iter().filter_map(|s| read(s).ok().flatten()).collect();
                all.sort_by_key(|m| (!m.playing, m.app != current.to_string_lossy()));
                if all != told {
                    told = all.clone();
                    tell(all);
                }
            }
            forget(&mut watched);
            let [a, b] = of_all;
            let _ = a.and_then(|t| manager.RemoveSessionsChanged(t));
            let _ = b.and_then(|t| manager.RemoveCurrentSessionChanged(t));
        });
        Self(sender)
    }

    pub fn press(&self, app: &str, button: Button) {
        let _ = self.0.send(Order::Press(app.into(), button));
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.send(Order::End);
    }
}

fn read(s: &Session) -> Result<Option<Media>> {
    let info = s.GetPlaybackInfo()?;
    let status = info.PlaybackStatus()?;
    if !matches!(status, Status::Playing | Status::Paused | Status::Changing) {
        return Ok(None);
    }
    let can = info.Controls()?;
    let about = s.TryGetMediaPropertiesAsync().and_then(|p| p.join());
    let text = |t: Result<windows::core::HSTRING>| t.map(|t| t.to_string_lossy()).unwrap_or_default();
    let (title, artist) = about.map(|p| (text(p.Title()), text(p.Artist()))).unwrap_or_default();
    Ok(Some(Media {
        app: s.SourceAppUserModelId()?.to_string_lossy(),
        title,
        artist,
        playing: status != Status::Paused,
        before: can.IsPreviousEnabled()?,
        after: can.IsNextEnabled()?,
    }))
}

fn press(manager: &Manager, app: &str, button: Button) {
    let sessions = manager.GetSessions().map(|s| s.into_iter().collect::<Vec<_>>()).unwrap_or_default();
    let Some(s) = sessions.iter().find(|s| s.SourceAppUserModelId().is_ok_and(|id| id == app)) else { return };
    let _ = match button {
        Button::Toggle => s.TryTogglePlayPauseAsync(),
        Button::Next => s.TrySkipNextAsync(),
        Button::Previous => s.TrySkipPreviousAsync(),
    };
}

impl Media {
    /// Whether it is of a program, as `apps::app_of_window` tells them apart. Programs without an
    /// id of their own go by the name of their file.
    pub fn is_of(&self, program: &str) -> bool {
        let id = self.app.to_lowercase();
        if id.contains('!') {
            return apps::package_of_id(&id) == program;
        }
        let file = program.rsplit('\\').next().unwrap_or_default();
        !file.is_empty() && (file == id || file.strip_suffix(".exe") == Some(&id))
    }

    pub fn about(&self) -> String {
        [&self.title, &self.artist].into_iter().filter(|t| !t.is_empty()).cloned().collect::<Vec<_>>().join("\n")
    }

    /// The symbol of the button in the middle.
    pub fn symbol(&self) -> &'static str {
        if self.playing { "\u{E769}" } else { "\u{E768}" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_found_by_the_id_they_play_with() {
        let of = |app: &str, program: &str| Media { app: app.into(), ..Media::default() }.is_of(program);
        assert!(of("Chrome", r"c:\a\chrome.exe") && of("Spotify.exe", r"c:\b\spotify.exe"));
        assert!(of("Spotify_zpd!Spotify", "package:spotify_zpd"));
        assert!(!of("Chrome", r"c:\a\chromium.exe") && !of("", "") && !of("Chrome", "package:chrome"));
    }

    #[test]
    #[ignore = "reads what plays on this computer"]
    fn reads_what_plays() {
        let (sender, all) = channel();
        let _player = Player::start(move |m| sender.send(m.len()).unwrap_or_default());
        println!("{:?} play or are paused", all.recv_timeout(Duration::from_secs(3)));
    }
}
