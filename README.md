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
- **Visualizer** for skins that want one. It only listens while the menu is open, and nothing is
  recorded.

`cargo run --release`, then press the Windows key, or <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Space</kbd>.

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
