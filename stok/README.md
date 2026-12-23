# stok

Stock and crypto prices with the day's sparklines, for the terminal or the Linux desktop,
framed like a btop box. Part of **rammi**, a family of desktop panels.

*Stok* reads as stock; Old Norse *stokkr* is a log or a beam.

```
╭────────────────────────────────────────────────╮
│ ^GSPC 7,301.33 +1.46%  ⣀⣀⣠⣤⣶⣶⣿⣿⣿⣿⣿⣷⣾⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿ │
│ AAPL    337.76 +2.75%  ⣀⣤⣴⣶⣾⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿⣿ │
│ NVDA    141.22 +2.50%  ⣀⣀⣀⣀⣠⣤⣤⣤⣶⣶⣶⣶⣶⣶⣶⣶⣶⣶⣾⣿⣷⣿⣿ │
│ BTC     45,588 -1.89%  ⣶⣶⣤⣶⣶⣾⣷⣤⣴⣶⣶⣶⣾⣿⣷⣦⣤⣤⣤⣄⣠⣄⣀ │
╰─────────────────────────────────┘updated 7:37└─╯
```

- **Rows**: a row per symbol: symbol, price, change and the day's sparkline. When the
  box is narrow the sparkline shrinks first, then the change goes. More symbols than rows
  step up a row at a time (Scroll: every 1-30 s, or off) and the wheel moves them.
  **Ticker**: one line
  scrolling right to left (still when it fits), each symbol with a short sparkline
- **Stocks, ETFs and indices** (`AAPL`, `VTI`, `^GSPC`) from Yahoo's chart endpoint: price,
  change against the previous close, and 15-minute closes for the sparkline, in the
  exchange's currency. **Crypto** by CoinGecko id (`bitcoin`, `ethereum`) from CoinGecko:
  price and 24-hour change in `currency`, and the last day's chart (fetched again every
  15 minutes at most). Both are free without a key and rate-limited. Yahoo's endpoint is
  unofficial (the one its own pages use): it can change or stop without notice, and the
  prices are for a glance, not for trading
- **Sparklines** in braille dots (two points a cell, filled from the bottom) or block bars;
  `"fill"` takes the room the row has left, or a fixed number of columns, or none
- Fetches every `refresh_minutes` (2-60, default 5); click the box or press `r` to fetch
  now (at most every 30 s). The last quotes are kept in `~/.cache/stok/quotes.json`, so
  they show at once after login and stay when a fetch fails: old ones are dimmed and the
  bottom edge says "offline · h:mm"
- **Settings**: `≡` or `s`/Tab; arrows, Enter and Esc work too. Changes apply at once
  and are saved
- **Colors**: border, text, accent and a 1-, 3- or 5-color gradient (Gains/losses), with
  scheme presets and a color picker. Changes in the theme's colors (the gradient's top for
  gains, its bottom for losses; sparklines colored by height) or in green and red

## Displays

<!-- shots:stok -->
![stok: rows, ticker and graphs](docs/shots/stok.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| rows, dots | `graph = "dots"` |
| rows, bars | `graph = "bars"` |
| market colors | `change_colors = "market"` |
| ticker | `display = "ticker"` |
<!-- /shots:stok -->

## Where it runs

- **Any terminal**, at whatever size it gets: a kitty or Ghostty window or split, a
  tmux or zellij pane. In tmux, `set -g mouse on` for clicks (keys work without). Rows
  past the pane's height scroll as above.
- **The desktop**, with `--panel` (kitty's `kitten panel`, Wayland layer-shell): sized
  to its symbols at first (a row each, 7 rows at least; the ticker is 72x5 cells), a
  see-through inside, and moving and resizing to any size (44x5 cells at least) with
  [draga](../draga) from settings or by holding `≡`; the size is kept.
  `✖` at the top right of the panel's settings (or `q`) closes it; `rammi-setup enable stok` (rammi's
  `tools/rammi-setup`) runs it at login.

## Use

```sh
cargo build --release
target/release/stok            # in a terminal or pane
target/release/stok --panel    # on the desktop, placed by the config
target/release/stok --print    # fetch every symbol once and print the prices
```

Settings live in `~/.config/stok/config.toml` (written on the first change):

```toml
stocks = ["^GSPC", "AAPL", "NVDA"]   # Yahoo symbols
crypto = ["bitcoin", "ethereum"]     # CoinGecko ids
currency = "usd"                     # for crypto
refresh_minutes = 5
spark_width = "fill"                 # or columns; 0 hides them
graph = "dots"                       # or "bars"
display = "rows"                     # or "ticker"
change_colors = "theme"              # or "market" (green/red)
scroll_seconds = 4                   # rows that don't fit step up this often; 0 is off
```

plus `frame` (`on`, `off`, or `auto`: no box in tmux and zellij panes), `[colors]`,
`[panel]` (as in [timi](../timi), rounded corners included; a `[[panel.place]]` with
`width` and `height` opens at that size instead of the symbols') and, rarely needed,
`[host]` (see timi's README). `--x`, `--y` and `--config` override the config for one run.
Theme colors, `frame` and the panel's look default to the shared `~/.config/rammi/rammi.toml` (rammi's README, "Config files"); this file keeps only what differs.

The settings rows: Stocks and Crypto (text rows, symbols separated by commas or spaces),
Currency (USD, EUR, GBP, JPY, CAD, AUD, CHF, BTC; the file takes any currency CoinGecko
knows), Refresh, Display, Sparkline (off, 8-32 columns, fill), Sparkline style, Changes
(theme, green/red), Scroll, then Frame and Colors.

Requires Rust to build, with the shared [rammi](../rammi) library next to this repo;
`--panel` needs kitty 0.40 or later.

## Settings

`≡` (or `s`, Tab) opens stok's own settings; a change applies at once and is saved.
`rammi settings` is the editor for every panel: the same rows, the theme and the look they
share, and adding, placing, starting and stopping panels. There a change shows on
the running panel at once and is kept by **Save**.

`--sample` runs it with made-up values in place of live ones, for screenshots and demos.

## Status line

`stok --status` prints the quotes in one line and exits, for a tmux or zjstatus status bar.
It never waits on the network: it reads `~/.cache/stok/quotes.json` (written by any running
stok) and, when that's older than `refresh_minutes`, starts `stok --refresh-cache` in the
background for the next call. It prints nothing before the first fetch, or when the quotes
are a day old.

```
^GSPC +1.46% · AAPL +2.75% · BTC -1.89%                           --status=short
^GSPC 7,301.33 +1.46% · AAPL 337.76 +2.75% · BTC 45,588 -1.89%    --status
^GSPC 7,301.33 +1.46% ▁▃▇█▆▇▇▇ · AAPL 337.76 +2.75% ▁▆██▇███ · …  --status=long
```

`--tmux` adds tmux color codes from `[colors]`; `--width N` drops to a shorter line to fit.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
