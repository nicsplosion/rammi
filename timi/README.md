# timi

A clock for the terminal or the Linux desktop, framed like a btop box. Part of
**rammi**, a family of desktop panels; its weather sibling is [vedr](../vedr).

*Tími* is Icelandic for time.

```
╭─┐Saturday, December 19┌──────────────────╮
│      ▀▀▀▀▀▀      ▀▀  ▀▀  ▀▀▀▀▀▀          │
│      ▀▀  ▀▀  ▀▀  ▀▀  ▀▀      ▀▀          │
│      ▀▀▀▀▀▀      ▀▀▀▀▀▀  ▀▀▀▀▀▀          │
│      ▀▀  ▀▀  ▀▀      ▀▀      ▀▀          │
│      ▀▀▀▀▀▀          ▀▀  ▀▀▀▀▀▀ PM       │
╰──────────────────────────────────────────╯
```

- **Fonts**: block (like tty-clock), segment (seven-segment), thin (box-drawing), leds
  (a 5×7 dot matrix, its unlit dots faint or off), sans, mono, serif, and system: any
  installed font by name (its **Family** row takes a
  fontconfig pattern like `Hack:bold` or `DejaVu Serif:condensed`, and **Using** shows
  the font that was found, since fontconfig always picks something). These are a picture
  in kitty and Ghostty, braille dots in other terminals and in tmux
- **Fill**: solid, or btop-style braille dots
- 12 or 24 hours, seconds, and the date (long, short, numeric or off) in the top edge
- **Settings**: `≡` or `s`/Tab; arrows, Enter and Esc work too. Changes apply at once
  and are saved
- **Colors**: border, text, accent and a 1-, 3- or 5-color gradient for the time,
  with scheme presets and a color picker

## Displays

<!-- shots:timi -->
![timi: clock fonts and date styles](docs/shots/timi.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| block | `clock.font = "block"` |
| segment | `clock.font = "segment"` |
| thin | `clock.font = "thin"` |
| leds | `clock.font = "leds"` |
| sans | `clock.font = "sans"` |
| mono | `clock.font = "mono"` |
| serif | `clock.font = "serif"` |
| short date | `clock.date = "short"` |
| numeric date | `clock.date = "numeric"` |
<!-- /shots:timi -->

## Where it runs

- **Any terminal**, at whatever size it gets: a kitty or Ghostty window or split, a
  tmux or zellij pane. In tmux, `set -g mouse on` for clicks (keys work without).
- **The desktop**, with `--panel` (kitty's `kitten panel`, Wayland layer-shell):
  preset sizes (medium, large), a see-through inside, and moving with
  [draga](../draga) from settings or by holding `≡`.
  `✖` at the top right of the panel's settings (or `q`) closes it; `rammi-setup enable timi` (rammi's `tools/rammi-setup`)
  runs it at login.

## Use

```sh
cargo build --release
target/release/timi            # in a terminal or pane
target/release/timi --panel    # on the desktop, placed by the config
```

Settings live in `~/.config/timi/config.toml` (written on the first change):
`size`, `frame` (`on`, `off`, or `auto`: no box in tmux and zellij panes), `[clock]` (`font`, `fill`, `unlit` for the leds font, `seconds`, `24_hour`, `date`, `family` for the system font), `[colors]`,
`[panel]` (position, monitor, font size, tint, draga, `corner_radius`, `aberration` and `shaders`: see rammi's README) and, rarely needed,
`[host]` to override what the terminal is detected to support (`pixel_mouse`,
`graphics`, `big_text` = auto/on/off; `background` = auto/fill/terminal).
`--x`, `--y` and `--config` override the config for one run.
Theme colors, `frame` and the panel's look default to the shared `~/.config/rammi/rammi.toml` (rammi's README, "Config files"); this file keeps only what differs.

Requires Rust to build, with the shared [rammi](../rammi) library next to this
repo; `--panel` needs kitty 0.40 or later.

## Settings

`≡` (or `s`, Tab) opens timi's own settings; a change applies at once and is saved.
`rammi settings` is the editor for every panel: the same rows, the theme and the look they
share, and adding, placing, starting and stopping panels. There a change shows on
the running panel at once and is kept by **Save**.

`--sample` is for screenshots and demos; a clock has nothing made up to show, so it
runs as usual.

## Status line

`timi --status` prints the date and time in one line and exits, for a tmux or zjstatus
status bar; it follows the config's date style and 12/24-hour setting.

```
21:44                          --status=short
Saturday, December 19 21:44    --status (the config's date style)
Saturday, December 19 · 21:44  --status=long (seconds too, if the config shows them)
```

`--tmux` adds tmux color codes from `[colors]`; `--width N` drops to a shorter line to fit.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
