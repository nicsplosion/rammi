# omr

A small now-playing box for the Linux desktop, framed like a btop box, drawn in
a kitty panel or in any terminal pane (tmux, zellij, kitty or Ghostty splits).
Part of **rammi**, a family of desktop panels.

*Ómr* is Old Norse for a sound or voice; in modern Icelandic *ómur* is also an
echo, a sound heard from afar. The box echoes whatever is playing elsewhere.

```
╭─┐Artist – Title┌─────────────┐ ◀◀  ❚❚  ▶▶ ┌───╮
│ █ ▅ █ ▆ ▃ ▁ ▄ ▇ ▅ ▂   audio bars (cava)      ▆ │
╰━━━━━━━━━━━━━━━━━━━━━──────────┘1:23 / 3:45└─┘ └╯
```

- **Title and buttons**: artist and track from an MPRIS player (Spotify,
  browsers, mpv…); previous, play/pause, next. With several players open it shows the
  one playing, in the `players` order; or lock it onto one player (`players = "spotify"`,
  the Players setting lists the open ones, or `l` locks onto the one shown)
- **Progress**: along the bottom edge, with the time; click it to seek
- **Album art**: the cover left of the bars; needs at least 3 rows inside the frame.
  `album_art = "dots"` (the default) is a dot-matrix picture: where the terminal shows
  pictures (kitty, Ghostty) round dots in their own colors, `cover_dots` across (16–128,
  default 32), else braille dots. `"photo"` is the cover itself (blocks where pictures
  don't work), `"blocks"` a low-res pixel grid, `"off"` none. Covers come from files, the web, or `data:` URLs
  (Jellyfin)
- **Audio bars**: live spectrum from cava, as blocks or btop-style braille dots
- **Volume**: the slider at the right, ten segments; click, drag, or scroll
  anywhere over the box. It sets the player's volume, or the system volume
  (PipeWire) for players without one. Where the terminal can't show pictures
  (tmux, most terminals) it is a column of text blocks. Where the mouse is reported
  in cells, not pixels (tmux, zellij), a click on the slider steps the volume toward
  it, and a drag sets it by row, with each column sideways adding or removing 1%
- **Keys**: Space or Enter play/pause, ← → (or `p` `n`) previous/next,
  ↑ ↓ (or `+` `-`) volume, `l` lock onto the shown player (again: any player), `s` or Tab settings (↑ ↓ pick a row, ← → change it,
  Esc closes), `q` quits
- **Settings**: click ≡ to open and again to close; changes apply at once and
  are saved
- **Moving**: in the panel, the grab bar mid-edge in settings (or `m` there), or holding ≡,
  opens [draga](../draga) to move and resize it; moves are saved
- **Colors**: border, text and volume colors and a 1-, 3- or 5-color bar
  gradient, with color scheme presets. Click a swatch for the picker: pick from
  the stripe, or click the box and type or paste a hex code (Ctrl+V or
  Ctrl+Shift+V)

## Displays

<!-- shots:omr -->
![omr: album art and bar styles](docs/shots/omr.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| no art | `album_art = "off"` |
| art: blocks | `album_art = "blocks"` |
| art: dots | `album_art = "dots"` |
| art: photo | `album_art = "photo"` |
| dot bars | `bar_style = "dots"` |
<!-- /shots:omr -->

## Requirements

- Any terminal; [kitty](https://sw.kovidgoyal.net/kitty/) 0.40 or later gets
  everything (graphics, pixel mouse, text sizing), and `--panel` needs kitty and
  a Wayland compositor with layer-shell (KDE Plasma, Hyprland, Sway…). In tmux,
  set `mouse on` for clicks (see rammi's `examples/layouts/`)
- An MPRIS player on the session D-Bus
- PipeWire's `wpctl` and `pactl`, for the system volume fallback
- curl, for album art from the web
- [cava](https://github.com/karlstav/cava) with PipeWire input
- draga (rammi), for moving and resizing; set `panel.draga` if it isn't on `PATH`
- Rust, to build; the shared [rammi](../rammi) library sits next to this repo

## Use

```sh
cargo build --release

# in a terminal or a tmux pane (about 54x5 cells looks right)
target/release/omr

# on the desktop, placed by the config
target/release/omr --panel
```

Settings live in `~/.config/omr/config.toml` (written on the first change):
colors (`[colors]`: `border`, `text`, `accent` for the volume slider, and
`gradient` for the bars; older files that say `volume`/`bars` still load), player order, wheel step, album art (`dots`, `photo`, `blocks`, `off`; older `true`/`false` still load), cover dots, bar style, `frame` (`on`, `off`, or `auto`: no box in tmux and zellij panes), and the panel's
position, size, monitor, font size and tint, and the panel shaders (`corner_radius`, `aberration`; see rammi's README, "Panel shaders"). `[[panel.place]]` entries place the
panel by which screens are on (first match wins), e.g. docked and undocked:
Theme colors, `frame` and the panel's look default to the shared `~/.config/rammi/rammi.toml` (rammi's README, "Config files"); this file keeps only what differs.

```toml
[[panel.place]]
screen = "7680x2160"   # by native resolution; connector names can swap
x = 2875
y = 212
width = 613
height = 126

[[panel.place]]
screen = "builtin"     # the laptop's own screen
x = 828
y = 178
width = 744
height = 126
```

To start it at login: `rammi-setup enable omr` (rammi's `tools/rammi-setup`). The
panel's `✖` (top right of its settings, or `q`) closes it until the next login (`rammi-setup start omr` opens it again).
`--x`, `--y` and `--config` override the config for one run;
`--output` picks the monitor by connector name (`DP-1`) and ignores the places;
`omr --help` lists the options.

`legacy/music-box` is the earlier single-file Python version.

## Settings

`≡` (or `s`, Tab) opens omr's own settings; a change applies at once and is saved.
`rammi settings` is the editor for every panel: the same rows, the theme and the look they
share, and adding, placing, starting and stopping panels. There a change shows on
the running panel at once and is kept by **Save**.

`--sample` runs it with made-up values in place of live ones, for screenshots and demos.

## Status line

`omr --status` prints what's playing in one line and exits, for a tmux or zjstatus status bar;
nothing when no player is playing or paused, so its space disappears.

```
▶ Artist – Title                                  --status=short
▶ Artist – Title  20:51/1:40:48                   --status
▶ Artist – Title  ━━────────── 20:51/1:40:48 · vol 50%     --status=long
❚❚ Artist – Title  20:51/1:40:48                  paused
```

`--tmux` adds tmux color codes from `[colors]`; `--width N` shortens the title to fit.

```tmux
set -g status-interval 2
set -g status-right-length 120
set -g status-right "#(omr --status --tmux --width 40) │ #(vedr --status --tmux) │ #(timi --status --tmux)"
```

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
