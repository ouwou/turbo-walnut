# Making a skin

A skin is a folder with a `skin.toml` in it, and PNG files if you want them. Put it into
`%APPDATA%\Turbo Walnut\skins\` (type "open skins folder" into Turbo Walnut). The folder's name is what you type
after "skin" to pick it. While the menu is open, a skin is read again whenever you save it. If
there is a mistake in it, the last good version stays and `{note}` says what is wrong.

To give it to others, type "share this skin": a `.walnut` file is then in your downloads, which adds
the skin when it is opened. It is a zip archive with the `skin.toml` and its pictures.

To look at a skin without opening the menu: `turbo-walnut --shot NAME "some text" out.png`

```toml
name = "Mine"
size = [300, 400]          # everything is in these units, and scales with the screen
pixels = false             # true: hard edges, for pixel art
font = "Segoe UI"
sharp = false              # true: letters without smoothing, as in old versions of Windows
gap = [8, 8]               # from the side of the screen, and from the panel

[colors]
pink = "#ff4fa3"           # used as "$pink"

[[element]]                # drawn in order, later ones on top
type = "shape"
rect = [0, 0, 300, 400]    # x, y, width, height
radius = 20
fill = ["#201030", "$pink"]

[[element]]
type = "search"
rect = [20, 20, 260, 30]

[[element]]
type = "list"
rect = [20, 60, 260, 320]
```

Whatever no element covers is not part of the window, so it can have any shape.
`search` and `list` are the only elements a skin has to have.

| For | Keys |
|---|---|
| all | `rect`, `fill`, `hover` (fill under the mouse), `angle` (of gradients; 90 is down), `stroke`, `stroke_width`, `radius`, `bevel = [light, dark]`, `inner_bevel` (a second one inside of it), `bevel_width`, `flat = true` (bevels only under the mouse and while it is on), `opacity` |
| any shape | `points = [[x, y], ...]` relative to the rect; `smooth = true` makes a blob of it |
| pictures | `image = "file.png"`, `slice = [left, top, right, bottom]` for edges that do not stretch, and in place of `image` `hover_image` (under the mouse), `selected_image` (held down, on, or chosen) and `mark_image` (a window that wants attention) |
| text | `text`, `font` ("Segoe UI Black" and "Bahnschrift Condensed" work too), `size`, `weight` (400, 700...), `italic` (of a search box, only its hint), `color`, `hover_color`, `align`, `inset = [left, right]`, `sharp` (as for the whole skin, but for one element) |
| `list` | `row` (height; from 2.5 times `size` on, there are two lines), `icon`, `selected`, `selected_color`, `dim`, `mark` |
| `clock` | `color` of the hands, `dim` of the ticks |
| `visualizer` | `fill`, `bars` (up to 64), `gap`, `block` (height of LED blocks), `peak` |

Types are `shape`, `image`, `text`, `button`, `search`, `list`, `clock` and `visualizer`, and in the
panel also `windows`, `pinned`, `tray` and `meter`.

- `all_row` and `all_icon` of a list are its `row` and `icon` while all programs are listed. Then `{all programs}` in a
  text is "Back", or else "All Programs", and images with a `mark_image` show that.
- `fade = [0.12, 0.3]` at the top of the file: how many seconds it takes until what is under the mouse is lit up, and
  until that is gone again. With it, `hover_image` is painted over `image`, not in place of it.
- `image = "{place}"` is the icon of the place under the mouse, such as Documents. Elements with `yields = true` make
  room for it.
- `blur = true` at the top of the file blurs what is behind the menu, and in `[panel]` what is behind the panel.
  Windows has no official way for that, so choose colors that look right without it too. What is painted is cut
  out with a hard edge then, so there is no room for soft shadows.
- Texts can have `{time}`, `{date}`, `{local time}` and `{local date}` (as Windows is set to show them, like
  3:14 PM and 10/26/2009), `{day}`, `{month}`, `{skin}`, `{user}` (the name
  of who is logged in), `{count}` and `{note}` in them. `image = "{user}"` is the picture of the account.
- Colors are `#rgb`, `#rrggbb` or `#rrggbbaa`. A list of colors is a gradient, and `"#fff/#ccc"` as a `fill` a
  checkerboard of two, pixel by pixel.
- In a `list` and in `windows`, `inset` is what is left free before the icon, and between it and the text.
- `action` of a button is `close`, `next-skin`, or `type:` and what to type, as in `type:shut down`. "all
  programs" lists every app, and "power menu" the ways to leave. `open:` and one of these opens it: `user`,
  `desktop`, `documents`, `pictures`, `music`, `videos`, `downloads`, `games`, `recent`, `favorites`,
  `computer`, `network`, `connections`, `trash`, `printers`,
  `programs`, `control`, `defaults`, `settings`, `run`, `help`.
- Dragging anything that is not a button, the search box or the list moves the window.

## The panel

With a `[panel]`, a skin takes the place of the taskbar too. Without one, the taskbar stays.

```toml
[panel]
size = [1210, 82]          # a width of 0 is that of the screen

[[panel.element]]
type = "windows"
rect = [19, 6, -19, 21]    # x below 0 counts from the right; a width of 0 or less ends that far from it
row = 182                  # the most a window takes
icon = 16
fill = "$gray"

[panel.popup]              # how tips, previews and the drawer look
type = "shape"
rect = [0, 0, 0, 0]
fill = "$deep"
color = "$paper"
row = 28                   # the size of a cell in the drawer
icon = 18
```

- `windows` are the open ones: `selected` is the active one, `dim` a minimized one, and `mark` one
  that wants attention. `selected_weight` is that of the title of the active one, and `mark_color` the color of
  the title of one that wants attention. `pinned` is what is pinned to the taskbar. Pictures of both are plates
  behind open windows, and `hover_image` is behind all of them.
- With `align = "center"`, `windows` only have icons, and those of an app always share a button.
- `[panel.jumps]` is the same for jump lists. `selected` is behind the lower part, `selected_color` is that of
  headings, `hover_image` goes behind the row under the mouse, and `inset` is the room around them.
- With `glow = true`, buttons of windows light up in the color of their icon, where the mouse is.
- With `joined = true`, what is `pinned` and its windows are one button, as in Windows 7. If `windows` have the
  same `row`, `gap`, height and place from the top, they begin right where what is pinned ends.
- `tray` has the icons of running programs, in cells of the size `row`, in as many rows as fit.
- With `dark_icons = true` in a `tray`, white icons are painted dark, for one on something light.
- With `snug = true`, a `tray` or what is `pinned` is only as wide as its icons. What is between it and the windows
  moves with it, and windows get the room.
- `over = 4` in `[panel]` lets the upper 4 of its height be over the windows, for a start button that stands out.
- `meter` shows how busy the processor was, a bar for each second: `bars` (up to 60), `gap`, their
  `color`, and `dim` for the line that says how full the memory is.
- `action` can also be `tasks` (the Task Manager), `volume`, `network`, `menu`, `show-desktop`, `drawer` (the other icons), `calendar`, `notifications`, `language`,
  or `desktop:1` and so on. The button of the desktop that is shown gets `selected` and
  `selected_color`, and windows can be dropped on it.
- Texts can also have `{language}`, `{weekday}`, `{cpu}` and `{memory}` in them, the last two in percent.
- `when = "media"` is for elements that are only there while something plays or is paused, and
  `when = "no media"` for those that make room for them. The actions `media:previous`, `media:toggle`,
  `media:next` and `media:open` (its window) go with them, and the texts `{play}` (the symbol of the
  button, in the font `Segoe MDL2 Assets`), `{title}` and `{artist}`.
- `popup` is also how the volume, the network, the calendar and folders look. Its `fill` should not be
  see-through, `color` has to be easy to read on it, and today is marked with the two swapped.
- `[panel.tip]`, with the same keys as `popup`, is for tips that look different.
- `[panel.previews]` is the same for previews of windows. `hover_image` goes behind the one under the mouse,
  `mark_image` is the button that closes it, `selected_image` that with the mouse on it, `inset` is the room around them, and with `blur = true` they are glass.
- Commands of the user go to the right end of `windows`, in its `fill`, `hover`, `color` and `radius`.
- Where windows would get less than 84 wide, those of an app share a button.

Everybody can take parts off the panel in the settings: the start button, what is pinned, the media, the
desktops, the tray, the meter, the language, the notifications and the clock. What is on a part or around
only that part goes with it, what is beside it moves up, and windows get the room. Where windows have a row of
their own, the panel gets narrower instead. A picture that is behind several parts keeps them where they are,
as it may have holes for them. If it does not, `loose = true` below `[panel]` says so. `stays = true` is for
decoration that does not move along with the parts beside it, like the bubbles of Ooze.

### A bar for the top of the screen

A bar is a file `bar.toml` in a folder of its own in `%APPDATA%\Turbo Walnut\bars`. It has `name`, `author`, `font`,
`[colors]`, `[panel]` and `[panel.popup]` as above, but no `size` and no `[[element]]` of a menu. All that a panel
can have works in it. The folders in [bars](bars) are good to start from.

- With `middle = true`, the x of an element counts from the middle of the bar: `rect = [-85, 3, 170, 22]` is centered.
- `{window}` in a text is the title of the active window, and `{app}` the name of its program.
- Without `windows`, a `snug` tray keeps its right end where it is. What is right before it, and a shape around
  it, go along with it.
- Bars are made to fit on 1280. On a screen that is less wide, all of the bar is smaller.
- Widgets need `windows`, so most bars do not show them.

### At the left and the right

The panel can be dragged to any edge. At the sides, each part of it (the menu button with all that is drawn
on it, what is pinned, the windows, the time...) goes below the one before, with the frame that is around it.
That happens by itself. What is behind the parts, and how wide it is, can be said:

```toml
[panel.side]
width = 112
margin = [5, 16, 5, 16]    # from the edge of the screen, the top, the desktop and the bottom

[[panel.side.element]]     # behind everything, for a panel at the left; it is mirrored at the right
type = "shape"
rect = [0, 0, 0, 0]        # x and y below 0 count from the right and the bottom, and a width or
fill = "$gray"             # height of 0 or less ends that far from them
```

- A frame is a `shape` without `points`, or a picture with a `slice`, that is around a part and few others.
- What is drawn on a button moves with it if its middle is on the button.
- Buttons that are neither round nor have `points` get as wide as the panel.

Tips from those who drew the skins in [skins](skins):

- Pictures are sharp on every screen when they are twice as large as their `rect`. With `slice` they
  have to be as large as it, since its numbers are pixels of the picture too, unless their name ends in `@2x.png`:
  then there are two pixels for each.
- Icons of programs come in every color, and those beside the clock are often white. Something of a
  middle tone behind them keeps all of them visible.
- `visualizer` is for the menu. In a panel, `meter` is what moves.
- Look at the panel with and without media, and at a width of 1280.

`turbo-walnut --shot-panel NAME out.png` draws it into a file, as it looks while something plays (with
`left`, `right` or `top` after that, at another edge), and
`--shot-popups` what opens over it. `--shot-settings NAME skins out.png 880` draws the settings, whose look
comes from `[panel.popup]`; the other pages are `colors`, `taskbar`, `menu`, `widgets` and `general`. What is
wrong with a skin is written to the command line then.
