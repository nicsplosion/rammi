# The rammi editor

The editor for the rammi panels (`rammi settings`, or `rammi editor`). It
opens on a list of every panel there is, running or not; from there a panel, the settings
they all share, or the theme is opened on a page of its own, and the page's top row leads
back.

```
╭───────────────────── ⠶⠶⠶⠶ ───────────────────────╮
│  Changes           none                          │
│    Discard them    [ discard ]                   │
│Your Panels                                       │
│  ● music           ✕                             │
│  ● clock           ✕                             │
│  ○ weather         ✕                             │
│Add a Panel                                       │
│  Panel             ◀ stocks ▶                    │
│    Add it          [ add ]                       │
│All Panels                                        │
│  Shared settings   [ edit ]                      │
│  Theme colors      [ edit ]                      │
│                                                  │
│● running  ○ not running                          │
│Click a name to edit it, ✕ to remove it.          │
│Changes show at once; Save keeps them.            │
╰───────────────────────────────┘all panels└───────╯
```

## Pages

<!-- shots:editor -->
![The editor: the list of panels, and a panel's page](docs/shots/editor.png)

A setting each column, the rammi theme.

| Column | Sets |
|---|---|
| the list | the defaults |
| a panel | `rammi settings --page clock` |
<!-- /shots:editor -->

<!-- shots:editor-pages -->
![The editor: the shared settings and the theme](docs/shots/editor-pages.png)

A setting each column, the rammi theme.

| Column | Sets |
|---|---|
| shared | `rammi settings --page shared` |
| theme | `rammi settings --page theme`, 128 x 28 cells |
<!-- /shots:editor-pages -->

## Changes are live, and kept by Save

There is no preview and no Apply: a change shows on the running panels themselves, at
once, and is unsaved until **Save**. Every page starts with the same two rows.

- **Changes** reads `none`, or `● Unsaved (n)` with **save**: n files have changes. Save
  writes them all.
- **Discard them** drops them all: the running panels go back to what their files say,
  and a panel added and never saved closes.
- Closing the editor without saving discards too. The first close with unsaved changes is
  held with a note; the second closes. In its own window (`--window`) kitty asks before
  the window closes.

An unsaved change lives in a draft of the file under `$XDG_RUNTIME_DIR/rammi/draft`, which
the running panels read in the file's place. A draft left by an editor that was killed is
picked up as unsaved changes by the next one.

## The list

Panels go by what they show, here as in the `rammi` command: clock (timi), weather (vedr),
music (omr), news (fregn), stocks (stok), todo (verk), view (kvik), and systm's boxes by
their own names (cpu, mem, net, gpu, disk, battery, info). Config files and units keep the
program's name (`~/.config/omr/config.toml`, `rammi-omr.service`), and `--page` takes either.

- **Your Panels**: every instance with a file, a running copy or a unit that starts at
  login; `●` runs, `○` doesn't. Click its name (or Enter) to open its page. **✕** (or
  Delete) removes it: it closes and leaves the list at once, its file is removed by Save
  (and the first instance's unit no longer starts at login), and Discard brings it back,
  running again if it ran. One started by hand on a file of its own is only closed.
- **Add a Panel**: pick which, then **add**. On a desktop the new one opens at once and
  follows the pointer: click where it should go. Like any change it is there until
  discarded and kept by Save.
- **All Panels**: the shared settings and the theme.

In its own window the editor is as wide as the page needs: the rows and swatches on the
list and a panel's page, room for the mockups beside the shared settings, and wider still
for the theme, whose three groups (Colors, Colors from, Theme) sit side by side with the
mockups across the window under them. Clicking a color opens the picker as a grid of
swatches.

```sh
rammi settings                   # here: a terminal, or a tmux or zellij pane
rammi settings --window          # in a kitty window of its own, "Rammi Editor"
rammi settings --page clock      # open on a page: theme, shared, or a panel
rammi settings --panel           # on the desktop, as a kitty panel
```

The window is see-through (`window_opacity` in its config, 0-1; 0.85), so a panel behind it
stays in view while it's edited. In tmux or zellij a panel's page has **Beside**, which
opens the panel in a pane next to the editor.

## The theme page

The theme being made is the editor's own colors, so the whole editor wears it.

| Row | |
|---|---|
| Colors | start from a theme (Scheme), each color with the picker, the gradient's preset, how many stops (3, 5, 7), and the stops on a row of their own |
| Pick into | which color the eyedropper sets: border, text, accent or a gradient stop |
| Screen | pick a color anywhere on screen: the desktop portal's color picker (KDE, GNOME), else `hyprpicker` if installed |
| Picture | a picture's path (or drop it from a file manager): its main colors become the theme |
| Variant | themes made from the picture's colors, or from the theme as it was: match, contrast, analogous, mono, pastel, neon; each kept readable on the panel |
| Name | what Save calls the theme |
| Save | writes `[themes.<name>]` into rammi.toml at once (not under a built-in theme's name: those stay as they came, so name yours first), apart from the unsaved changes (comments and the rest kept; a file without `[themes]` gets rammi's own first), and restyles the running panels |
| Share | copies the theme as rammi.toml text (`wl-copy`), to paste into another rammi.toml |

## The shared page

`~/.config/rammi/rammi.toml` (or `$RAMMI_CONFIG`): the theme, `frame`, the panels' font size
and `threads`, then **Pane**, the look of the kitty panels: Opacity (`tint`), Corners
(`corner_radius`), Aberration and Shaders. Only those keys change; comments, order, the
themes and the gradient presets stay. Every change reaches the running panels at once: the
theme and the pane rows as they run, the others by starting each again where it is. Beside
the rows the colors show on mockups of the panels' parts.

## A panel's page

One for every panel (clock, weather, music, news, stocks, todo, view, and systm's boxes). The
running panel is the preview: each row changes it as it is set.

- **Name**: what the panel is called in the editor: click it and type. Until it has one
  it goes by what it shows (`clock`, and `clock 2` for a second instance); clearing the
  name goes back to that. Names are kept by Save in rammi.toml's `[names]` (one line per
  instance: `timi-2 = "Tokyo"`), and a removed panel's name goes with it.
- **Theme swatches**: the Theme row (here and on the shared settings) shows the colors
  the page ends up with beside the name: border, text, accent, then the gradient. Clicking
  a swatch (or Enter on the row) asks first, under the row, since a theme is shared:
  **edit** opens the theme's page on that theme, **cancel** leaves it. A built-in theme
  can't be saved over: give yours a new name, then Save, and the page it was edited for
  (the panel's own file if it names a theme, else the shared settings) moves to the new
  theme, unsaved like any change. So there is never a built-in to reset.
- **Which one**: opening a running panel's page, or stepping to another instance, lights
  that panel's frame up for a moment (bright, fading back within two seconds, and drawn
  even where its Frame setting hides it), so it is plain which of several is being edited.
  **show** under State does it again. It fades by itself, so it never sits over a look
  being tuned.
- **Instance**: a panel can run more than once, each instance numbered and with its own
  file. The row steps through those that exist (with a file, running, or with a unit);
  **New instance** adds the next one, with every setting at its default, and a panel with
  none yet shows only that. On a desktop (not inside tmux or zellij) the new one opens as a
  panel at once and follows the pointer: click where it should go (Esc leaves it where it
  opened). The first is `~/.config/<name>/config.toml` (systm:
  `~/.config/systm/<box>.toml`), the one `rammi setup` makes a unit for; the others are
  `2.toml`, `3.toml` (systm: `<box>-2.toml`) beside it, started from here on their own
  file (`--config`). **This instance** removes one past the first, once stopped, on the
  second press. The rest of the page is about the instance shown.
- **State**: running (in a panel), running in a pane, stopped.
- **Theme**, **Frame**: `shared`, or its own, in its file. Colors its file sets over its theme show as **Own
  colors**. A theme change reaches the running panel at once.
- **Pane**: `shared` or `own`. Own copies the shared look into its file (`[panel] look =
  "own"`, only the look keys) and shows its own Opacity, Corners, Aberration and Shaders
  under it, indented as every row that another row's choice reveals.
- **Its own rows** (Size, Font, Location, …) come from the panel itself: the editor runs its
  program with `--settings-serve` while the page is shown, so each change goes through the
  panel's own code, and the running copies are asked to work the same row (`ASK_ROW`).
  Rows that act on what the running panel is doing say `in the panel`.
- **Run**: **Panel** starts it as a desktop panel or stops it (its `rammi-<name>.service`
  if `rammi setup` made one, else the program itself, which then runs until stopped or
  logout); **Place** asks the running panel to start a move, the same draga as
  its grip; **Beside** (in tmux or zellij) opens it in a pane next to the editor.

Running panels are found by their processes, so a panel started by hand and a copy in a
pane are edited like one a unit runs. A copy started on a file of its own (another
`--config`) is an instance too while it runs, named by that file under **Instance**; its
page edits that file. They're told with rammi's signals (`RELOAD_PANEL`, and
`OPEN_SETTINGS` after a request such as `ASK_MOVE`, `ASK_ROW` or `ASK_RELOAD`), only when
built to catch them.

Its own settings are kept in `~/.config/rammi/editor.toml`; the theme being made is its `[colors]`, so
it survives a restart.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
