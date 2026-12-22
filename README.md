<img src="docs/icon.png" width="96" align="right" alt="">

# Turbo Walnut

A start menu and taskbar for Windows that look however you want.

![The taskbar in 17 of the skins](docs/panels.png)

![The start menu in 17 of the skins](docs/menus.png)

![Windows 98, 2000, XP, Vista and 7](docs/windows.png)

- **Skins** of any shape: a text file and some pictures. 22 come with it, and
  [SKINS.md](SKINS.md) says how to make one. "Export skin" packs one into a file, and opening such
  a `.walnut` file adds it. There is nothing in a skin that could run.
- **Everything can be changed** in the settings, which have the look of the skin too: every color of it, its
  corners, text and font, what is on the taskbar, where that is and how large, widgets, keys. You see it
  at once, and what you made can be saved as a skin of your own.
- **Stays put.** Results that come in late go below what is there. They never move or replace
  what you selected, and the same text always gives the same order.
- **Learns** what you pick after typing something, on this computer only.
- **Files** come from [issai](https://github.com/ouwou/issai), if it is installed.
- **Taskbar.** A skin can have a panel that takes its place on every screen: windows with previews,
  what is pinned, virtual desktops to drop windows on, and the icons of running programs. The one of
  Windows is hidden meanwhile, and a second process brings it back should Turbo Walnut crash. Drag it by
  any free place to another edge of the screen, or lock it with a right click.
- **A bar at the top**, if you want one: always there, with the title of the active window, the clock and icons.
  It has a look of its own, so any bar goes with any skin, or with the taskbar of Windows.
- **Space around windows**, if you want it, so that maximized windows leave some of the desktop visible.
- **What plays** has its buttons on the panel, and below the previews of its app, with the volume of
  that app alone.
- **Folders** that are pinned open as a menu, and icons beside the clock are dragged to where you
  want them. When the panel is full, the windows of an app share a button.
- **Widgets**: the speed of the network, free memory, the battery, the weather, or what any command prints.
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
| <kbd>Ctrl</kbd>+<kbd>T</kbd> | next skin; or type "skin" and look through them with the arrows |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | settings |
| <kbd>Esc</kbd> | clear, then close |
| <kbd>Win</kbd>+<kbd>1</kbd> to <kbd>0</kbd> | what is at that place of the panel; with <kbd>Shift</kbd> another window of it |

The pages of the Windows Settings are found as well, by "wifi" or "dark mode", and "kill" with a part
of a name ends a program that hangs.

It also calculates, and knows "lock", "sleep", "restart", "shut down" and "quit Turbo Walnut".
"Windows key", "taskbar" and "start with Windows" turn each of these on or off.

## Settings

Right-click the taskbar, press <kbd>Ctrl</kbd>+<kbd>,</kbd> in the menu, type "Turbo Walnut settings", or run
`turbo-walnut --settings`. All of it can be used with the keyboard as well.

What is set there is in `%APPDATA%\Turbo Walnut`, and can be written by hand while Turbo Walnut does not
run. `config.toml` has the settings, `looks.toml` what was changed about each skin, and `skins` and `bars`
those that are your own. "Back up settings" on the page "General" puts all of it into one file, and "Restore
settings" brings it back.

Some of what is in `config.toml`:

```toml
autohide = "overlapped"     # hide the taskbar only while a window is over it; or true, or false
wheel_volume = true         # the wheel changes the volume anywhere on the taskbar
middle_click_closes = false # or else a middle click opens another window of the app
top_bar = "glass"           # a bar from `bars`, or a skin with a taskbar; "" for none
top_bar_scale = 1.0
window_gap = 10             # space around maximized windows, in pixels at 100 %
```

## Widgets

A widget is something that Turbo Walnut knows itself, or whatever a command prints. There can be up to
eight. In `config.toml` they look like this:

```toml
[[widget]]
show = "network"                    # or memory, disk, battery, uptime, week
every = 2
wide = 170

[[widget]]
run = "curl -s wttr.in/?format=3"   # as in a command prompt; its first line is shown
every = 1800                        # seconds, 60 if it is left out
wide = 160                          # 110 if it is left out
open = "https://wttr.in"            # what a click opens; without it, a click runs it again
```

A command that takes longer than 30 seconds is ended. Commands only ever come from this file or the settings,
never from a skin.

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
