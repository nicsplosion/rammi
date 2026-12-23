# vedr

The weather for the terminal or the Linux desktop, framed like a btop box. Part of
**rammi**, a family of desktop panels; its clock sibling is [timi](../timi).

*Veðr* is Old Norse for weather.

```
╭─┐Los Angeles┌────────────────────────────────────────────────────────╮
│               65°F Partly cloudy       Sun    Mon    Tue    Wed      │
│   ▀▄▄█▄       ↑68°  ↓51°              ▄████▄ ██▄▄▄   ▄██▄  ▄████▄    │
│ ▀ ██▀▄███▄▄   feels 63°               ▀▄▀▄▀▄ ▀▀▀▀▀▀  ▀██▀  ▀▄▀▄▀▄    │
│ ▀ ▀▄████████  rain 10% wind 5 mph      69°    70°    71°    72°      │
│     ▀▀▀▀▀▀▀   humidity 40%             51°    51°    51°    51°      │
╰───────────────────────────────────────────────────────┘updated 6:40└─╯
```

- **Now**: an icon in LED dots, temperature, high and low, feels-like, rain, wind, humidity
- **Next days** beside or below, and an **hourly temperature chart**, as room allows
- **Sources**: [Open-Meteo](https://open-meteo.com) (default) and [wttr.in](https://wttr.in),
  both free without a key, or any command that prints the weather as JSON (the format
  is documented in `src/weather/mod.rs`)
- **Location**: a place name, postal code or `lat, lon`, typed in settings
- Refreshes every 10-60 minutes; click it or press `r` to refresh now (at most every 30 s); shows
  "offline" with the last time it worked
- **Settings**: `≡` or `s`/Tab; arrows, Enter and Esc work too. Changes apply at once
  and are saved
- **Colors**: border, text, accent (temperature, icons) and a 1-, 3- or 5-color
  gradient for the chart, with scheme presets and a color picker; icons in the
  scheme's colors or natural ones
- **Icon fill**: leds (round dots, a picture in kitty and Ghostty; braille dots in other
  terminals and in tmux), dots (always braille) or solid (half blocks)

## Displays

<!-- shots:vedr -->
![vedr: icons and units (Los Angeles)](docs/shots/vedr.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| theme icons | `weather.icons = "theme"` |
| natural icons | `weather.icons = "natural"` |
| dots | `weather.icon_fill = "dots"` |
| solid | `weather.icon_fill = "solid"` |
| metric | `weather.units = "metric"` |
| wide | `size = "wide"`, 70 x 7 cells |
<!-- /shots:vedr -->

## Where it runs

- **Any terminal**, at whatever size it gets: a kitty or Ghostty window or split, a
  tmux or zellij pane. In tmux, `set -g mouse on` for clicks (keys work without).
- **The desktop**, with `--panel` (kitty's `kitten panel`, Wayland layer-shell):
  preset sizes (medium, wide, large), a see-through inside, and moving with
  [draga](../draga) from settings or by holding `≡`.
  `✖` at the top right of the panel's settings (or `q`) closes it; `rammi-setup enable vedr` (rammi's `tools/rammi-setup`)
  runs it at login.

## Use

```sh
cargo build --release
target/release/vedr            # in a terminal or pane
target/release/vedr --panel    # on the desktop, placed by the config
```

Settings live in `~/.config/vedr/config.toml` (written on the first change):
`size`, `frame` (`on`, `off`, or `auto`: no box in tmux and zellij panes), `[weather]` (`location` or `latitude`/`longitude`, `source`, `command`,
`units`, `refresh_minutes`, `24_hour`, `icons`, `icon_fill`), `[colors]`, `[panel]` (as in timi, rounded corners included)
and, rarely needed, `[host]` (see [timi](../timi)'s README). `--x`, `--y` and
`--config` override the config for one run.
Theme colors, `frame` and the panel's look default to the shared `~/.config/rammi/rammi.toml` (rammi's README, "Config files"); this file keeps only what differs.

Requires Rust to build, with the shared [rammi](../rammi) library next to this repo;
`--panel` needs kitty 0.40 or later.

## Settings

`≡` (or `s`, Tab) opens vedr's own settings; a change applies at once and is saved.
`rammi settings` is the editor for every panel: the same rows, the theme and the look they
share, and adding, placing, starting and stopping panels. There a change shows on
the running panel at once and is kept by **Save**.

`--sample` runs it with made-up values in place of live ones, for screenshots and demos.

## Status line

`vedr --status` prints the weather now in one line and exits, for a tmux or zjstatus status
bar. It never waits on the network: it reads the last weather fetched
(`~/.cache/vedr/weather.json`, written by any running vedr) and, when that's older than
`refresh_minutes`, fetches a new one in the background for the next call. The very first call
prints nothing.

```
☀ 58°F                             --status=short
☀ 58°F ↑78° ↓47°                   --status
Los Angeles ☀ 58°F ↑78° ↓47° · rain 0%  --status=long
```

`--tmux` adds tmux color codes from `[colors]`; `--width N` drops to a shorter line to fit.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
