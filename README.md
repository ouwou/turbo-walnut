# whip

A start menu for Windows that looks however you want.

- **Skins** of any shape: a text file and some pictures. See [SKINS.md](SKINS.md).
- **Stays put.** Results that come in late go below what is there. They never move or replace
  what you selected, and the same text always gives the same order.
- **Learns** what you pick after typing something, on this computer only.
- **Files** come from [issai](https://github.com/ouwou/issai), if it is installed.
- **Taskbar.** A skin can have a panel that takes its place on every screen: windows with previews,
  what is pinned, virtual desktops to drop windows on, and the icons of running programs. The one of
  Windows is hidden meanwhile, and a second process brings it back should whip crash.
- **Volume and network** open in the look of the skin, a right click on an app offers its recent
  files and tasks, and a small meter shows how busy the computer is.
- **Updates itself.** See below.
- **Visualizer** for skins that want one. It only listens while the menu is open, and nothing is
  recorded.

Run `whip-setup.exe`. It needs no administrator, and Windows lists whip among the installed apps,
where it can be removed again. Then press the Windows key, or <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Space</kbd>.

| Key | |
|---|---|
| <kbd>Enter</kbd> | open |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | show in its folder |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Enter</kbd> | run as administrator |
| <kbd>Ctrl</kbd>+<kbd>T</kbd> | next skin; or type "skin" |
| <kbd>Esc</kbd> | clear, then close |

It also calculates, and knows "lock", "sleep", "restart", "shut down" and "quit whip". "Windows
key", "taskbar" and "start with Windows" turn each of these on or off. The hotkey, the place
(`corner` or `center`) and the scale are in `%APPDATA%\whip\config.toml`, which is read when whip
starts.

## Updates

Once a day whip asks GitHub for the latest release, downloads it if it is newer, and shows what is
new with an "Update now" button. That one click is all: whip is back a few seconds later. To look
right away, type "check for updates". "Automatic updates" turns the daily look off.

GitHub is told nothing about you or your computer beyond what any download tells it. The setup has
to come from the releases of this project and match the SHA-256 that GitHub gives for it, or it is
not run. Should a new version not start, the one from before comes back.

## Building

`cargo run --release`. To release a version, raise it in `Cargo.toml`, say what is new in
`CHANGELOG.md`, and push a tag such as `v0.2.0`; [the workflow](.github/workflows/release.yml) does
the rest.
