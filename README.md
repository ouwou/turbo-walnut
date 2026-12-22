<img src="docs/icon.png" width="96" align="right" alt="">

# Turbo Walnut

A start menu and taskbar for Windows that look however you want.

![The taskbar in 17 skins](docs/panels.png)

![The start menu in 17 skins](docs/menus.png)

- **Skins** of any shape: a text file and some pictures. 17 come with it, and
  [SKINS.md](SKINS.md) says how to make one. "Share this skin" packs one into a file, and opening such
  a `.walnut` file adds it. There is nothing in a skin that could run.
- **Stays put.** Results that come in late go below what is there. They never move or replace
  what you selected, and the same text always gives the same order.
- **Learns** what you pick after typing something, on this computer only.
- **Files** come from [issai](https://github.com/ouwou/issai), if it is installed.
- **Taskbar.** A skin can have a panel that takes its place on every screen: windows with previews,
  what is pinned, virtual desktops to drop windows on, and the icons of running programs. The one of
  Windows is hidden meanwhile, and a second process brings it back should Turbo Walnut crash.
- **What plays** has its buttons on the panel, and below the previews of its app, with the volume of
  that app alone.
- **Folders** that are pinned open as a menu, and icons beside the clock are dragged to where you
  want them. When the panel is full, the windows of an app share a button.
- **Your own commands** can have their output on the panel. See below.
- **Volume, brightness, network, Bluetooth and a calendar** open in the look of the skin, a right click on an app offers its recent
  files and tasks, and a small meter shows how busy the computer is.
- **Updates itself.** See below.
- **Visualizer** for skins that want one. It only listens while the menu is open, and nothing is
  recorded.

## Installing

Run `turbo-walnut-setup.exe` from the
[latest release](https://github.com/ouwou/turbo-walnut/releases/latest). It needs no administrator,
and Windows lists Turbo Walnut among the installed apps, where it can be removed again. The setup is
not signed, so Windows may warn about it. So far it was only tried on Windows 10 22H2.

Then press the Windows key, or <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Space</kbd>.

| Key | |
|---|---|
| <kbd>Enter</kbd> | open |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | show in its folder |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Enter</kbd> | run as administrator |
| <kbd>Ctrl</kbd>+<kbd>T</kbd> | next skin; or type "skin" |
| <kbd>Esc</kbd> | clear, then close |
| <kbd>Win</kbd>+<kbd>1</kbd> to <kbd>0</kbd> | what is at that place of the panel; with <kbd>Shift</kbd> another window of it |

The pages of the Windows Settings are found as well, by "wifi" or "dark mode", and "kill" with a part
of a name ends a program that hangs.

It also calculates, and knows "lock", "sleep", "restart", "shut down" and "quit Turbo Walnut".
"Windows key", "taskbar" and "start with Windows" turn each of these on or off. The hotkey, the
place (`corner` or `center`) and the scale are in `%APPDATA%\Turbo Walnut\config.toml`, which is
read at the start.

## Commands on the panel

Whatever a command prints can be on the panel, in the look of the skin. In `config.toml`:

```toml
[[widget]]
run = "curl -s wttr.in/?format=3"   # as in a command prompt; its first line is shown
every = 1800                        # seconds, 60 if it is left out
wide = 160                          # 110 if it is left out
open = "https://wttr.in"            # what a click opens; without it, a click runs it again
```

There can be up to eight. A command that takes longer than 30 seconds is ended. Commands only ever come
from this file, never from a skin.

## Updates

Once a day Turbo Walnut asks GitHub for the latest release, downloads it if it is newer, and shows
what is new with an "Update now" button. That one click is all: it is back a few seconds later. To
look right away, type "check for updates". "Automatic updates" turns the daily look off.

GitHub is told nothing about you or your computer beyond what any download tells it. The setup has
to come from the releases of this project and match the SHA-256 that GitHub gives for it, or it is
not run. Should a new version not start, the one from before comes back.

## Building

`cargo run --release`. To release a version, raise it in `Cargo.toml`, say what is new in
`CHANGELOG.md`, and push a tag such as `v0.2.0`; [the workflow](.github/workflows/release.yml) does
the rest.
