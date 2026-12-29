# rammi

*Rammi* is Icelandic for "frame": every panel gets the same frame from it.

The shared library of the rammi desktop panels (omr, timi, vedr, …): the parts every panel
draws or configures the same way. Rust, Ratatui; each one runs on the desktop in its own
kitty window, or in any terminal pane (tmux, zellij, kitty or Ghostty splits).

Use it as a path dependency: `rammi = { path = "../rammi" }`. What changed between versions,
and what an app has to do to adopt it, is in `CHANGELOG.md`.

## The `rammi` command

`rammi` (this crate's binary) is the one command users type; each panel stays its own
program, and `rammi` finds it (in the install's `lib/rammi`, `rammi` being in its `bin`; then beside
itself, then on PATH, then in the checkout it was built
in) and becomes it, passing the rest of the line through:

| Command | Runs |
|---|---|
| `rammi clock`, `weather`, `music`, `news`, `stocks`, `todo`, `timer`, `procs`, `view`, `notes` | timi, vedr, omr, fregn, stok, verk, timr, proc, kvik, blad |
| `rammi cpu`, `mem`, `net`, `gpu`, `disk`, `battery`, `info` (or `rammi system <box>`) | `systm <box>` |
| `rammi settings`, `rammi editor` | editor |
| `rammi theme` | editor (`--window` unless given other options) |
| `rammi setup …` | `tools/rammi-setup` (`list` unless told otherwise) |

A panel's own name works too (`rammi timi`). Options go through unchanged (`rammi clock
--panel`, `rammi cpu --status`), and the panel's `--help` reads `rammi clock`. `rammi help`
lists the commands. A new panel gets a line in `ENTRIES` (`src/main.rs`).

## The frame

Every panel draws the same btop-style frame and takes the same `frame` setting (`on`,
`corners`, `off`, or `auto`: off inside tmux and zellij) and `[frame_style]` details.

<!-- shots:frames -->
![rammi: the frame every panel shares](docs/shots/frames.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| on | `frame = "on"` |
| corners | `frame = "corners"` |
| off | `frame = "off"` |
| title chip | `frame_style.title = "chip"` |
| ticks | `frame_style.ticks = "both"` |
<!-- /shots:frames -->

## Modules

| Module | What it gives a panel |
|---|---|
| `cache` | An app's cache folder for `--status` (`dir`, `now`, `write` whole then renamed) and the background `--refresh-cache` run with its lock file |
| `cli` | (feature `cli`) The flags every panel takes, `Common` for clap's `#[command(flatten)]`, and starting it: `start` picks the panel's place, re-runs the app in `kitten panel` with `--panel`, or checks for a terminal; `run` and `fail` give the exit code. The hidden `--settings-serve` makes `run` serve the panel's settings rows instead (`shell::serve`, "Settings from outside" below) |
| `color` | `Rgb`, `#rrggbb` parsing (also from pasted text), gradients and resampling, `FILL` (the panel's see-through inside) and `DIM` |
| `colors` | The `[colors]` config table (`theme`, `border`, `text`, `accent`, `alarm`, `gradient` of 3/5/7 stops), the themes (`themes()`: rammi.toml's `[themes]`, else `themes.toml`) and gradient presets (`gradient_presets()`: rammi.toml's `[gradients]`, else `themes.toml`), the picker's palette, and the Colors group of settings rows (`ColorRow`); the app names its accent and gradient with `Names` |
| `config` | The layered config files ("Config files" below): `default_path(app)`, `shared_path()`, `load` (the panel's file over rammi.toml; `table`/`from_table` for apps that look at the raw keys) and `save` (only what differs from rammi.toml or the defaults; only the keys this process changed since it read the file, over the file as it is now, so another program's edits stay; a bad file is an error, never overwritten; saves go through a temporary file); `peek` reads like `table` without moving what `save` compares against |
| `dots` | btop-style braille drawing (2×4 dots per cell): `Dots` from a function, RGBA (with an alpha cutoff) or a photo (`Dots::picture`: dithered dot-matrix, hues kept), Scale2x smoothing for pixel art, drawn with one color per cell (the most common of its dots, or their average) |
| `frame` | btop-style frame: rounded box, `┐title┌` / `┘label└` text in the edges (`edge_title`, `edge_label`, `edge_parts`), the buttons in the top edge (`buttons`, `buttons_after` to keep room after `≡`; `left_title` copies a `─┐title┌`: `≡` just right of a title at the left, the grab bar `GRIP` (`⠶⠶⠶⠶`) in the middle or the nearest plain stretch, `✖` by the top right corner, each inside the corner instead where the edge is taken; `Buttons::inside`), the menu button `≡` inside the top left corner, where a window's close button usually is (`menu_area`; shown while the pointer is near it, `menu_hot_area`) and the grab bar a cell right of it when the edge has no room (`move_area`), the close button `✖` as far in from the top right corner (`close_area`; `CLOSE`), ✔ ✖ buttons (also at double size over two rows, `accept_cancel_big`, and any glyph with `big_glyph`), `cut` with an ellipsis; `Styles` (border, text, plain, soft, dim, value); `FrameMode` (on, `corners`, off, or `auto`: off inside tmux and zellij; `drawn` says which for a host) and `unframe`, which blanks the box and the brackets and leaves the edge text, and `corners_only`, which also keeps the corners with short arms (edge text without its brackets, a space clear of an arm) |
| `look` | How a grid of colors is drawn, as rammi3d's gallery and kvik draw theirs: `Look` (leds, pixels, and the text stand-ins dots, blocks), `Palette` (amber, phosphor, mono, infrared, theme: five stops each, which `paint` maps a picture's luminance onto; original keeps a picture's colors), `Settings` (look, palette, `dots`, `dot_size` (0 = auto: by the spacing on screen), `pixel`; `#[serde(flatten)]` into a config) with its settings rows (Look, Palette, Resolution, Dot size, Pixel size: `steps`, `row`, `change`), `screen` (the grid to fill for an area, and the picture to send) and `rgba` (`dot_matrix` for leds, hard-edged pixels otherwise; `Layout::sized` for a file at full size), `draw_text` for dots and blocks, `flatten_onto` a solid background |
| `names` | What each panel is called where a user reads it, by what it shows: `purpose("omr")` is `music`, `purpose("systm-cpu")` is `cpu`; `program` goes back; `PURPOSES` is the table, which the `rammi` command's names are tested against |
| `list` | The settings list (in columns of groups where a widget asks for them with `Widget::columns` and there is the width: `draw_columns`): headings, rows a level deeper under a heading or as the child of the row above (`Row::child`: an option that row's choice reveals), values cycled with ◀ ▶, color swatches (3 cells), a gradient on one row (`Kind::Gradient`: ◀ preset ▶, then its stops' swatches side by side; a click on a swatch, Enter or 1-9 opens that stop's picker, `Hit::PickStop`), action buttons, entries (`Kind::Entry`: the label is the button, `press`; an optional second button such as ✕ is `Hit::Remove`, Delete on the keyboard, and calls `Widget::remove`), notes (`Kind::Note`: a line of soft text across the row that doesn't move the controls' column), info, and text rows edited in place; scrolls with ▲ ▼. Every control starts in one column, three cells after the widest label (or as far right as it fits, for long labels). `free_area` is the empty room right of the controls. Drawing returns click areas (`list::Hit`) by row index; `key` gives the same `Hit`s from the keyboard and `draw_selected` shows the selected row |
| `picker` | The color picker: hex field, ✔ ✖ (double size with `big_icons`; send `take_escapes()` after each draw), a scrolling stripe of swatches; previews live, the app restores `original()` on cancel. Where the settings have room for it (`picker::place`, `DIALOG` cells) the shell shows it as a dialog over them instead (`draw_dialog`), beside the swatch that was clicked: the hex field with the color before and now, the theme's own colors, an even grid of 24 hues by 7 lightnesses over a row of grays (`picker::grid`), and ok / cancel buttons at its bottom right |
| `hexfield` | The picker's six-digit hex field |
| `hud` | Frame details after film HUD screens, each off by default: `FrameStyle` (`[frame_style]`: `title` text/chip, `ticks` off/bottom/left/both, `grid`, `readout`) and its settings rows under Frame (`StyleRow`, `ROWS`); `apply` (ticks on the plain lines of the bottom and left edges, the first `┐title┌` as a chip in the accent, cut corners; the shell calls it), `readout` (a panel's `Widget::readout` text as `┘text└` in the bottom right corner), `grid` / `grid_dots` (faint dots in a graph's blank cells or a picture's unlit dots). `Spacing` says where ticks and dots fall, counted from the bottom right corner; a panel lines them up with its axes through `Widget::ticks` |
| `host` | Where the panel runs and what the terminal can do: `Host::panel` on the desktop, `Host::detect` in a terminal (asks for pixel mouse, kitty graphics and text sizing; all off inside tmux, zellij or screen; and whether kitty can read pictures from shared memory, i.e. runs on this machine), the `[host]` config table to override it, the frame fill, input switches and the pointer in px either way |
| `hold` | Click-and-hold on a button: `Hold` tells a short click from a hold (0.4 s) or a drag off it (more than 6 px) |
| `textfield` | A one-line text field: typing, paste, cursor keys, Ctrl+U/A/E, scrolls to the cursor |
| `par` | Heavy drawing split over the CPU's cores: `threads()` (rammi.toml's top-level `threads`: 0 or missing is half the cores, at most 8; 1 is off), `rows` runs a closure on bands of a buffer's rows, one per thread (small buffers stay on one) |
| `palette` | Color maths for themes: Oklab (`Lab`), WCAG `contrast` and `readable` (a color nudged until it reads on a background), `extract` (a picture's main colors and their shares, k-means in Oklab, deterministic), `theme` (border, text, accent and a 3/5/7-stop gradient from a palette in a `Variant`: match, contrast, analogous, mono, pastel, neon, all readable on the panel), and `check` (`Warning`s: low contrast, look-alike stops, an accent like the border) |
| `panel` | The `[panel]` config table, re-running the app inside `kitten panel` (size in px or cells; a stop signal to the app closes its panel too), moving/resizing/focusing its own panel, `apply` (from inside the panel, its look at once: opacity, corners, aberration, shaders; see "Panel look"), moving and resizing it with draga (optionally in whole cells), and kitty's cell size in logical px. `resize_window(cols, rows)` asks kitty to resize the program's own OS window. Running panels record their place per output (`record_place`, read with `others`), and `pick_place` hands the others to draga as `--snap-to`, so a moved panel lines up with its neighbours. |
| `shell` | The app runtime: `Widget` (the panel's drawing, a live view beside its settings (`preview`, drawn into `list::free_area`, right of the controls), clicks, keys, its own text field via `typing` / `paste` / `focus`, settings rows, background messages); `config_plumbing!()` writes the methods that only point at `self.config`; for tests, `Shell::for_test` and `Shell::text` and `run`, which does the rest: event loop, settings screen (the panel's rows, Frame, the Colors group; `✖` closes a panel), picker, text rows, `≡` click/hold, draga, panel moves and resizes, keyboard focus, saving. SIGUSR1 (`OPEN_SETTINGS`) opens the settings screen from outside, and SIGUSR2 (`RELOAD_PANEL`) reloads the themes and colors from the config files, and a panel's look (`Shell::reload_panel`; in a terminal or pane, the colors only): send them to the panel's own process (in a panel, the one started `--in-panel`), not to its kitty. `serve` gives the panel's own rows to another program over JSON lines (`serve::Reply`), `Widget::headless` says which rows work there; a request's `view` brings back a still picture of the panel as it is set (`serve::View`, with `Widget::sample`'s values; `View::draw` shows its cells, and asked with `at` and `cell` for a kitty screen it brings the panel's pictures too, as escape codes placed for that screen); `Widget::EDITOR` makes the settings the whole app (the editor), with `editor_colors` saying whether and where its Colors group shows. A word left in `ask_path(pid)` turns the next SIGUSR1 into another request: `ASK_MOVE` starts a move of the panel with draga, as its grip does, `ASK_PLACE` one where it follows the pointer until a click, `ASK_CLOSE` ends it as its `✖` does (a panel stays closed), `ASK_RESTART` ends it for its launcher to start it again, so it reopens in its saved place, `ASK_RELOAD` starts it again in place (same panel or pane, moved and resized to what the config says) to read its whole config, `ASK_ROW` works one of its own settings rows live, and `ASK_MARK` lights its whole frame up for a moment (`MARK_FOR`), to show which of several an editor means. With `--sample` (`shell::sampling`; `set_sampling` without the `cli` feature) the shell calls `Widget::sample` in place of `start`: made-up values, nothing read or fetched, for screenshots and demos. `Widget::closing` is asked before `q`, Ctrl+C or `✖` close it, and can keep it open (an editor with unsaved changes). A config file with a draft (`config::draft_path`: an editor's unsaved changes) is read and saved through the draft |
| `shaders` | Optional kitty custom shaders for panels: `custom_shaders` writes the chromatic-aberration and rounded-corners shaders (shipped in `shaders/`) for the panel's `aberration` and `corner_radius` at the screen's scale and adds `[panel] shaders`; `load` asks kitty to reload with them |
| `screens` | Connected screens that are on, from `/sys/class/drm` (any compositor): connector name and native resolution; a screen matches `builtin`, a resolution like `7680x2160`, or its connector name |
| `status` | One-line `--status` output for tmux's status bar, zjstatus and scripts: a `Line` of colored parts (a `flex` part, like a title, shortens first to fit `--width`), plain or with tmux color codes (`Markup::Tmux`); `Level` short/default/long, `fit` (the longest level that fits), `clock` (3:07, 1:40:48), `bar` (━━──) |
| `chip` | The solid `≡` button (main screen) as RGBA pixels for one cell (`pixels`, `Icon`): a rounded chip with the icon drawn smooth; the shell places them with `image::show_over` |
| `image` | Pictures with the kitty graphics protocol, sent through POSIX shared memory when kitty is on this machine (`Caps::shm`: no base64, the terminal carries only the object's name; `[host] shared_memory = "off"` turns it off) and as base64 otherwise; `show_in` lets kitty stretch a small picture over a cell area; `Swap` replaces a picture without blinking (two ids in turn); `dot_matrix` draws round dots in their own colors (an LED-matrix look) as RGBA |
| `thumb` | (feature `thumb`) A small square picture from JPEG, PNG or WebP bytes, drawn as a dot matrix, as itself (kitty) or as text: omr's covers, fregn's headline pictures |
| `term` | Cell size in px (`Grid`), pixel mouse reporting and paste/focus switches (`INPUT_ON`/`INPUT_OFF`) |

## Writing a panel

Implement `shell::Widget` (what the code calls a panel) and call
`shell::run(widget, config_path, panel)` (`panel`: the panel's place when started with `--in-panel`, else `None`). The panel draws its main
screen with `Draw::hit` areas and gets them back in `act`; background threads send
`Widget::Msg`s through the `Tx` given to `start`; `wake`/`tick` redraw on a timer; settings
are the panel's own `Setting` rows (values, text, actions) — the shell adds Frame and
the Colors group, and saves after each change. The Colors group has an accent row, an
alarm row and gradient rows only if `Widget::NAMES` names them (`Names { accent:
Some("Volume"), alarm: None, gradient: None }` for a panel with neither an alarm color
nor a gradient). `Cx` carries the host, the grid and the
panel's place, and takes escape codes, `save()` and `fit_panel()`.

## Settings from outside

Every panel started through `cli` takes a hidden `--settings-serve` (systm: `systm <box>
--settings-serve`): instead of running, it loads its config as usual, builds the panel
without a terminal and never starts it (no `start`, so no fetching, watching or sampling
threads), and serves its own settings rows (`Widget::settings(true)`, the rows it
shows on the desktop) as JSON lines on stdin/stdout until stdin ends. The editor uses it to show and
edit each panel's own rows.

```text
→ {"rows":[{"label":"Font","indent":false,"kind":"value","value":"block","panel_only":false,"headless":true}, …],"saved":false}
← {"change": 1, "dir": 1}          ◀ ▶ on a value or color row, by index in the last reply
← {"press": 4}                     an action row (only where `headless` is true)
← {"text": 2, "value": "Oslo"}     a text row
← {}                               the rows again
→ {"rows":[…],"saved":true}        after each request; "error" says why it did nothing
```

Kinds: `heading`, `value`, `color` (`#rrggbb`), `gradient` (with `stops`), `action` (with
`enabled`), `info`, `text`. `panel_only` rows (e.g. Size) show only on the desktop. Changes go
through the panel's own `change` / `press` / `set_text` and are saved as its settings
screen saves them; panel resizes, keyboard focus and pictures have nowhere to go and are
dropped. The shell's own rows (Position, Frame, Colors) aren't served.
`Widget::headless(s)` says whether a row works without the running panel; by default every
row but actions, which act on what the running panel is doing.

Background work belongs in `Widget::start`, not in the panel's constructor, so a panel
built to serve its settings does none. A constructor may read local files once (a cache,
one `/proc` sample).

Saves merge (`config::save`): a panel writes only the keys it changed since it read its
file, over the file as it is now. So a running panel that saves later keeps an edit made
from outside, unless it changed the same key itself. Its own copy still has the old values
until it is started again (the editor marks it for restart).

## Conventions the panels share

- The frame's inside is `FILL` (#010101); the panel makes it, and its own background, translucent
  (`[panel] tint`), and trims itself to whole cells so the tint has no edge inside the rounded corners.
- Settings open from `≡`, which shows in the top edge just right of the title (or near the top left corner) while the pointer is near it (or `s` / Tab from the keyboard; Esc closes), are saved on
  every change, and color rows open the picker. ↑ ↓ select a row, ← → change it, Enter or Space
  acts like a click on its value.
- Typing (the picker's hex field, text rows) turns on the panel's keyboard focus with
  `panel::keyboard(true)` and off again when done; the field shows a cursor only while focused.
- Moving goes through draga, started from the grab bar `⠶⠶⠶⠶` in the middle of the top edge
  (in a panel, while the settings are open), `m` on the settings screen, or by
  holding `≡` (a short click still opens settings).
  `✖` in the top edge by the top right corner closes the panel (until it's started again), as does
  `q`. While the pointer is on a button its name shows beside it: "settings" (on the main
  screen), "move" or "move + resize", "close".
  The buttons are solid chips, white on black whatever the theme:
  a small kitty picture over the text where the host shows pictures (`chip`), so they stay
  solid over a panel's own pictures, else the cell's background color.
  If draga can't start, a "Position" row appears in settings saying so, with a retry.
- In a terminal (not on the desktop) kitty-only features are used only when `host` finds them:
  images need `caps.graphics`, double-size ✔ ✖ need `caps.big_text`, and panel escapes,
  draga and holding `≡` need `host.panel`. The frame's inside is the terminal's own
  background there. `cargo run --example host` prints what a terminal reports.
- Sizes and positions are logical px (what the panel's margins and draga use). kitty reports
  its window in device px; don't pass that to draga.

## Config files

Plain TOML under `$XDG_CONFIG_HOME` (`~/.config`), in two layers:

| File | Holds |
|---|---|
| `~/.config/rammi/rammi.toml` | Shared by every panel: `threads` (cores for heavy drawing, read by rammi itself, not layered), the themes (`[themes.<name>]`), the gradient presets (`[gradients]`), `[colors]` (which theme), `frame`, `[frame_style]` (the HUD details), `[host]`, and the panel's look in `[panel]` (`font_size`, `tint`, `blur`, `corner_radius`, `aberration`, `shaders`, `kitty_config`, `draga`) |
| `~/.config/<name>/config.toml` (systm: `~/.config/systm/<box>.toml`) | The panel's own settings, its place and size (`x`, `y`, `width`, `height`, `output`, `[[panel.place]]`), `[panel] look`, and anything it sets differently from rammi.toml |

- A panel's file wins over rammi.toml key by key (`[colors] border` alone overrides only the
  border). rammi.toml can't set a panel's place or size.
- Both files are optional; missing keys get the defaults. A file with a typo is an error,
  never overwritten.
- Settings screens save to the panel's own file, and only what differs from rammi.toml (or
  from the defaults, for keys rammi.toml leaves out). Picking colors in one panel keeps that
  panel different; deleting its `[colors]` puts it back on the shared theme.
- `[panel] look = "own"` in a panel's file: its look (`tint`, `blur`,
  `corner_radius`, `aberration`, `shaders`) is its own. Saves keep those keys even where they
  match rammi.toml, so it stops following rammi.toml's look; without it (`shared`, the
  default) a save drops the ones that match. rammi.toml can't set `look`.
- `--config <file>` points a panel at another file of its own; rammi.toml stays shared.
- `RAMMI_CONFIG=<file>` makes a panel use another rammi.toml, e.g. a test theme file (the
  bench in `../dev` sets it to its own).

### Themes

A theme is a block of four colors, defined once in rammi.toml:

```toml
[colors]
theme = "dracula"          # every panel, unless its own file picks another

[themes.dracula]
border = "#bd93f9"
text = "#f8f8f2"
accent = "#ff79c6"         # what each panel calls its accent (omr: the volume slider)
alarm = "#ff5555"          # optional: what's wrong (a machine down); #ff5555 if left out
gradient = ["#8be9fd", "#50fa7b", "#f1fa8c", "#ffb86c", "#ff79c6"]   # bottom to top, 3, 5 or 7
```

- `rammi-setup init` copies rammi's themes (`themes.toml` in this repo) into rammi.toml. With
  no `[themes]` there, the panels use `themes.toml`'s, built in.
- rammi.toml's `[names]` holds the names given to panels in the editor, one per instance
  (`omr = "Kitchen"`, `timi-2 = "Tokyo"`); the panels themselves ignore it.
- Editing a theme restyles every panel that uses it. Adding one (paste a block) puts it
  in every panel's Scheme row, in file order; the first is the default.
- A panel's own file can pick another theme (`[colors] theme = "nord"`) and set single
  colors over it; its Scheme row saves just the theme's name.
- To share a theme, share its block.

### Gradient presets

The gradient row's ◀ preset ▶ steps through `[gradients]`, also in rammi.toml:

```toml
[gradients]
btop = ["#4897d4", "#5474e8", "#ff40b6"]   # bottom to top, 3, 5 or 7
mono = ["#eeeeee"]
```

- `rammi-setup init` copies rammi's presets (the end of `themes.toml`) in after the themes.
  With no `[gradients]` in rammi.toml, the panels use `themes.toml`'s, built in; with one,
  it is the whole list, in file order.
- Add a preset with a line; it shows up in every panel's gradient row. A gradient that
  matches no preset shows as `custom`. Picking a preset saves its colors, not its name, so
  editing a preset later doesn't change gradients already picked.
- To share a preset, share its line.

## Tests in a panel

A panel's tests should not depend on the rammi.toml of whoever runs them. Turn the
library's `testing` feature on for them, and the themes and presets are the built-in ones:

```toml
[dev-dependencies]
rammi = { path = "../rammi", features = ["testing"] }
```

## Installing

`install` (at the top of the public repo; `tools/install` in the library's own) copies a
built rammi to a prefix (default `~/.local`):

```sh
cargo build --release
./install                # --prefix DIR, --from DIR (a folder of binaries), -n to preview
./install --uninstall    # remove it again; configs and login services are left
```

Only `rammi` and `rammi-setup` go in `<prefix>/bin`. The panels' programs go in
`<prefix>/lib/rammi/`, where `rammi <panel>` and `rammi setup` look first, and
`themes.toml` in `<prefix>/share/rammi/`. It uses the newer of `target/dist` and
`target/release`.

## Running at login

`tools/rammi-setup` writes rammi.toml and a systemd user service per panel:

```sh
tools/rammi-setup init                 # ~/.config/rammi/rammi.toml, themes, presets (kept if it exists)
tools/rammi-setup list                 # what there is, and what runs on the desktop
tools/rammi-setup enable music cpu     # start at login, and now (rammi-omr.service, rammi-systm-cpu.service)
tools/rammi-setup enable --no-start music  # at login only
tools/rammi-setup disable music
tools/rammi-setup start music          # open it again after closing it
tools/rammi-setup -n enable clock      # print what it would do; the programs' own names (timi, systm-cpu) work too
```

Panels are found in `../lib/rammi` beside an installed rammi-setup, else on `PATH`, else built
in this checkout (`<name>/target/release/`).
systm runs one service per box (`systm-cpu`, `systm-mem`, …).

How a panel ends: `--panel` waits for kitty. Closed from its settings (Close, or `q`), it
exits 0 and stays closed (the services restart only on failure). When the screens change
it closes and the program starts itself again in the right place; if kitty closes it
(its screen went away) or it crashes, it starts again after 3 s, giving up after 5 times
in a row.

A panel opened for the first time takes a free spot, clear of the panels already open, and
keeps it in its config until it is moved.

## Places by screen

`[[panel.place]]` entries put a panel by which screens are on, like the btop panel's dock
and laptop layouts: the first entry whose `screen` is on wins, moves are saved into it, and
a panel whose screens change closes so its service starts it again in the right place.

```toml
[[panel.place]]
screen = "7680x2160"   # docked: the ultrawide, by resolution (DP-1/DP-2 swap)
x = 2828
y = 345

[[panel.place]]
screen = "builtin"     # the laptop's own screen
x = 828
y = 39
```

Apps call `panel.wait_for_screen()` before `panel::exec` (`--panel`) and
`panel.pick_screen(&screens::connected())` when started `--in-panel`.

A place can keep a size too (`width` and `height`, logical px). Freely sized panels save
draga's resizes into it; a preset-sized panel opens at it instead of its preset when both
are given (`panel.place_size()`), which is how the bench makes a column of panels one width.

## Arranging panels in panes

Started without `--panel`, each one fills whatever pane it runs in and is driven by keys as
well as the mouse. [examples/layouts/](examples/layouts/) has the clock and the weather side
by side with the now-playing box under the clock, for three hosts:

- **tmux**: `rammi-tmux.sh` builds (or reattaches to) a session `rammi`. Add `tmux.conf`'s
  lines to your own: `mouse on` for clicks, `focus-events on` for text cursors, and RGB
  so gradients keep 24-bit color. Pictures don't pass through tmux, so picture fonts and the
  slider fall back to dots and blocks.
- **zellij**: `zellij -n examples/layouts/rammi.kdl`. Its mouse and color work without
  settings; it logs "Unknown DCS escape code" for the terminal probe, which is harmless.
- **kitty**: `kitty --session "$PWD/examples/layouts/rammi.session"` (kitty looks for a
  relative session path in its config folder). kitty splits keep pixel mouse and pictures.

Pane sizes are the host's; the Size setting and the `✖` button only show on the desktop.

## Panel look

A panel's look is `[panel]`'s `tint` (opacity of the inside, 0-1), `blur`, `corner_radius`,
`aberration` and `shaders` (the last three under "Panel shaders"). Shared in rammi.toml, or a
panel's own with `look = "own"` in its file ("Config files").

```toml
[panel]
tint = 0.35     # 0 = clear, 1 = solid
blur = 20       # blur behind the panel; 0 (the default) = off
```

`blur` is kitty's `background_blur`. On Wayland kitty asks the compositor to blur behind
the window (the ext-background-effect protocol, or KDE's blur protocol), so any value over 0
turns it on and the compositor's own blur setting decides how strong; the number is the blur
radius only on macOS. A compositor effect that already blurs every kitty window (KDE's Better
Blur with `kitty` in its window classes) blurs the panel whatever this says. rammi's
panels leave blur to the desktop: the editor has no row for it, and the key is only for desktops
where kitty's request is what turns blur on.

Changing the look of a running panel: edit the files and send it SIGUSR2
(`shell::RELOAD_PANEL`, to the process started `--in-panel`). It reads its file over rammi.toml
again and calls `panel::apply`, which has kitty reload its config with the panel's options at
the new values. Tint, corners, aberration and shaders change at once; **blur doesn't**: kitty
asks the compositor for it only when the window opens, so a new blur shows after the panel is
started again. Only the look changes; the place, size and font stay as the panel started.

The same signal restyles a panel after a theme changed: it reads rammi.toml's themes again
(`colors::reload_themes`) and its colors over them, on the desktop, in a terminal or in a pane alike.

## Panel shaders

kitty 0.49 and later can run custom shaders over a window. rammi ships two for its panels:
rounded corners, and chromatic aberration (red and blue split apart toward the edges, like
a CRT's color guns out of line). In a panel's config:

```toml
[panel]
corner_radius = 9        # logical px; 0 (the default) keeps them square
aberration = 2           # the red/blue split at the edges, logical px; 0 (the default) for none
shaders = ["bloom"]      # optional: more of kitty's shaders, or paths to your own
```

`aberration` can also be a table, `[panel.aberration]` with `split` (the number above),
`radial` (0 = the same split everywhere, 1 = growing toward the edges; 0.65 by default) and
`angle` (direction in degrees, 0 = red to the right).

The shaders live in `shaders/`, with their own README: they also work in any kitty window,
outside rammi (`shaders/install.sh` puts them in kitty's shaders folder; each `.pipeline` file
holds that shader's settings).

It needs the slang shader compiler: `slangc`, in Arch's `shader-slang` package. Without it
kitty logs an error and draws the panel as before. The panel measures its screen's
scale once it is running and then asks kitty to load the shaders, so for a moment
after starting the corners are square. Only panels use these; in terminals and panes the
terminal draws the window.

The shader clears kitty's own drawing in the corners. A compositor that blurs behind the panel
(KDE's blur effects) draws its blur over the whole rectangle, so a faint square corner can still
show; give the blur effect the same corner radius (Better Blur DX: Corner radius).

## Demos

`examples/pictograms.rs` is a small panel built on `shell`: pictograms in braille dots
scroll across a frame, colored by the gradient like omr's bars, with the pictogram in the
middle named in the bottom edge. On the desktop it has both shaders on by default.

```sh
cargo run --release --example pictograms                 # in this terminal
cargo run --release --example pictograms -- --panel      # on the desktop
```

`--x`/`--y` place the panel; its settings (speed, frame, colors) save to
`~/.config/rammi-pictograms/config.toml`. To move it with ≡, set `[panel] draga` to the draga
binary.

## Status lines

Each panel also prints one line and exits with `--status`, for a tmux or zjstatus status bar.
The same flags everywhere: `--status` (or `--status=short`, `--status=long`), `--tmux` for
tmux color codes from the panel's `[colors]`, `--width N` to fit a space. Nothing to show
prints an empty line, so the panel's space disappears. It has to return at once (tmux runs it
every few seconds): no waiting on the network. zjstatus's command widgets can run the same
commands (plain output, without `--tmux`).

```tmux
set -g status-interval 2
set -g status-right-length 120   # tmux cuts status-right at 40 by default
set -g status-right "#(omr --status --tmux --width 40) │ #(vedr --status --tmux) │ #(timi --status --tmux)"
```

## Developing

Ready-made setups for working on the panels, like the bench that shows every panel in
tmux, zellij and kitty panels side by side, live in the sibling folder `../dev` (its own
repo), not here.

## Not here yet

- Choosing a monitor by model name: decided against (2026-12-19). `[panel] output` takes a
  connector name (`DP-1`), as kitty does.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
