# fregn

Tech news headlines in a small box, for the terminal or a Wayland desktop. Part of
**rammi**, a family of desktop panels. *Fregn* is Icelandic and Old Norse for news, a report.

```
╭─┐linux + hacker┌─────────────────────────────╮
│ PHORONIX · 12m                               │
│ Mesa 26.1 lands Xe3 ray-tracing fixes for    │
│ Lunar Lake and more                          │
│                                              │
╰─────────────────────────────┘3/24 ▰▰▰▱▱└─────╯
```

- **Rotate**: one headline at a time, wrapped to the box, with its source and age;
  changes every `rotate_seconds`. **Scroll**: a ticker, `◆ PHORONIX 12m Mesa 26.1 …`,
  at `scroll_speed` cells per second. The box keeps its size either way
- **Pictures**: the headline's own picture beside it, where its feed gives one:
  `picture = "dots"` (the default), `"photo"`, `"blocks"` or `"off"`. The terminal needs kitty
  graphics for the first two (braille or blocks elsewhere). Fetched from the address in the
  feed as the headline comes up; the ticker shows the one under its middle
- **Feeds**: built-in presets of free tech feeds (`fregn --list-presets`: linux, hacker,
  tech, hardware, dev, cg), plus your own; order newest first or one from each feed in turn
- **Open** the headline in your browser: click it, or Enter (or the "open" row in
  settings). The wheel, the arrow keys or `n`/`p` go to the next or previous one; `r`
  checks the feeds now
- **Polite**: one conditional GET (ETag / Last-Modified) per feed per `refresh_minutes`,
  cached in `~/.cache/fregn/feeds.json`, so headlines show at once after login and stay
  when offline (a failed feed's source is dimmed; "offline" when all fail)
- **Settings**: `≡` or `s`/Tab: mode, interval or speed, order, source and age on or off, picture,
  presets on or off, custom feeds, refresh, max age, colors, and Size on the desktop

## Displays

<!-- shots:fregn -->
![fregn: rotate and scroll](docs/shots/fregn.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| rotate | `display.mode = "rotate"` |
| scroll | `display.mode = "scroll"` |
| photo | `display.picture = "photo"` |
| no picture | `display.picture = "off"` |
| wide | `size = "wide"`, 70 x 6 cells |
<!-- /shots:fregn -->

## Use

```sh
cargo build --release
target/release/fregn               # in a terminal or pane
target/release/fregn --panel       # on the desktop (kitty), placed by the config
target/release/fregn --print       # check the feeds once and print the headlines
target/release/fregn --list-presets
```

Settings live in `~/.config/fregn/config.toml` (written on the first change): `size`
(`medium`, `wide`, `large`), `frame`, `[feeds]` (`presets`, `custom`, `muted`,
`refresh_minutes`, `max_age_hours`, `dedupe`), `[display]` (`mode`, `rotate_seconds`,
`scroll_speed`, `show_source`, `show_age`, `order`, `picture`), `[colors]`, `[panel]` and `[host]`,
as in the other rammi panels.
Theme colors, `frame` and the panel's look default to the shared `~/.config/rammi/rammi.toml` (rammi's README, "Config files"); this file keeps only what differs.

```toml
[feeds]
presets = ["linux", "hacker"]
custom = [{ name = "My blog", url = "https://example.com/feed.xml" }]
muted = ["GamingOnLinux"]

[display]
mode = "rotate"   # or "scroll"
order = "newest"  # or "interleave"
picture = "dots"  # or "photo", "blocks", "off"
```

In settings, custom feeds are one text row: `Name url; Name url` (a URL alone is named by
its host).

To start it at login: `rammi-setup enable fregn` (rammi's `tools/rammi-setup`).

## Settings

`≡` (or `s`, Tab) opens fregn's own settings; a change applies at once and is saved.
`rammi settings` is the editor for every panel: the same rows, the theme and the look they
share, and adding, placing, starting and stopping panels. There a change shows on
the running panel at once and is kept by **Save**.

`--sample` runs it with made-up values in place of live ones, for screenshots and demos.

## Status line

`fregn --status` prints one cached headline and exits (`--status=short`: the title only;
`--status=long`: with its age), for tmux or zjstatus. It picks by the clock, so it rotates
every `rotate_seconds` as the bar reruns it. It never waits on the network: when a feed is
due it starts `fregn --refresh-cache` in the background for the next call. `--tmux` adds
color codes, `--width N` shortens the title to fit.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
