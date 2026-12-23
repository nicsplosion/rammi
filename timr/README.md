# timr

A focus (pomodoro) timer for the terminal or the Linux desktop, framed like a btop box.
Part of **rammi**, a family of desktop panels; `rammi timer` runs it.

*Timr* is Old Norse *tímr*, "time".

```
╭─┐focus┌──────────────────────────────────╮
│        ▀▀  ▀▀▀▀▀▀      ▀▀  ▀▀  ▀▀▀▀▀▀    │
│        ▀▀      ▀▀  ▀▀  ▀▀  ▀▀      ▀▀    │
│        ▀▀      ▀▀      ▀▀▀▀▀▀  ▀▀▀▀▀▀    │
│        ▀▀      ▀▀  ▀▀      ▀▀  ▀▀        │
│        ▀▀      ▀▀          ▀▀  ▀▀▀▀▀▀    │
│ ━━━━━━━━━━━━──────────────────────────── │
│ [ pause ]  [ skip ]               2 of 4 │
╰──────────────────────────────────────────╯
```

<!-- shots:timr -->
![timr: the focus timer](docs/shots/timr.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| 25 minute focus | `plan.focus_minutes = 25` |
| 50 minute focus | `plan.focus_minutes = 50` |
| corners | `frame = "corners"` |
<!-- /shots:timr -->

- **The cycle**: focus, a short break, focus, … and a long break after a set number of
  focus rounds, then round again
- **The phase** (focus, break, long break) in the top edge, **the time left** in big
  digits in the theme's gradient (plain digits where they don't fit), **a bar** that fills
  as the phase goes by, and **the round** in the cycle (`2 of 4`)
- **Start, pause, resume**: a click anywhere, the first button, Space or Enter.
  **Skip** to the next phase (it waits for a start): the button or `n`. **Reset** to the
  first focus round: `r`
- When a phase ends the next one starts by itself (or waits, with **Auto-start** off), and
  a desktop notification says so if `notify-send` is installed (**Notify**)
- **Settings**: `≡` or `s`/Tab; arrows, Enter and Esc work too. Changes apply at once
  and are saved. A phase not yet begun takes its new length; one under way is only cut
  short if the new length is under what is left
- **Colors**: border, text and a 1-, 3- or 5-color gradient for the time and the bar,
  with scheme presets and a color picker

The timer lives in the running panel: closing it forgets where it was.

## Where it runs

- **Any terminal**, at whatever size it gets: a kitty or Ghostty window or split, a
  tmux or zellij pane. In tmux, `set -g mouse on` for clicks (keys work without).
- **The desktop**, with `--panel` (kitty's `kitten panel`, Wayland layer-shell): one size
  (44 by 9 cells), a see-through inside, and moving with [draga](../draga) from settings
  or by holding `≡`. `✖` at the top right of the panel's settings (or `q`) closes it.

## Use

```sh
cargo build --release
target/release/timr            # in a terminal or pane
target/release/timr --panel    # on the desktop, placed by the config
target/release/timr --plan     # print the cycle: phases and their lengths
target/release/timr --run      # a plain countdown on one terminal line, until Ctrl+C
```

`--run` rings the terminal bell at the end of each phase. `--sample` shows a made-up
moment (17:42 left of the second focus round) that never moves, for screenshots.

Settings live in `~/.config/timr/config.toml` (written on the first change):
`auto_start`, `notify`, `frame` (`on`, `off`, or `auto`: no box in tmux and zellij panes),
`[plan]`, `[colors]`, `[panel]` (position, monitor, font size, tint, draga,
`corner_radius`, `aberration` and `shaders`: see rammi's README) and, rarely needed,
`[host]` to override what the terminal is detected to support.
`--x`, `--y` and `--config` override the config for one run.
Theme colors, `frame` and the panel's look default to the shared
`~/.config/rammi/rammi.toml` (rammi's README, "Config files"); this file keeps only what
differs.

```toml
auto_start = true
notify = true

[plan]
focus_minutes = 25
short_break_minutes = 5
long_break_minutes = 15
rounds_before_long = 4
```

Requires Rust to build, with the shared [rammi](../rammi) library next to this
repo; `--panel` needs kitty 0.40 or later.

## Settings

| Row | Sets | Values |
|---|---|---|
| Focus | `plan.focus_minutes` | 5 to 120 minutes, in fives |
| Break | `plan.short_break_minutes` | 1 to 30 minutes |
| Long break | `plan.long_break_minutes` | 5 to 60 minutes, in fives |
| Rounds | `plan.rounds_before_long` | 1 to 8 focus rounds before the long break |
| Auto-start | `auto_start` | on: the next phase starts when one ends; off: it waits |
| Notify | `notify` | on: `notify-send` at each phase's end |

The file takes any whole minutes up to those limits; the rows step back onto fives.

## Keys

| Key | Does |
|---|---|
| Space, Enter | start, pause, resume |
| `n` | skip to the next phase |
| `r` | reset to the first focus round |
| `s`, Tab | settings |
| `q` | close |

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
