# proc

A process list for the terminal or the Linux desktop, like btop's proc box, framed
like a btop box. Part of **rammi**, a family of desktop panels.

```
╭─┐proc┌─┐/filter┌─────────────────────────────────────────────────────────────╮
│   Pid Name            Command                 Thr User       Mem  Cpu%       │
│› 4310 rustc           rustc --crate-name syn…   9 alice     1.0G  48.2 ⣿⣿⣿⣿⣀ │
│  4200 cargo           cargo build --release     4 alice      80M  12.0 ⡇⣀⣀⣀⣀ │
│  1577 kitty           kitty                     7 alice     116M   2.4 ⡇⣀⣀⣀⣀ │
│ 15602 firefox         /usr/lib/firefox/firef… 163 alice     795M   0.8 ⣀⣀⣀⣀⣀ │
╰──────────────────────────────────────────────────────────────────┘312 procs└─╯
```

- Every process: pid, name, command line, threads, user, resident memory and CPU %,
  with a small CPU meter in the theme's gradient
- **Sort** by CPU (the default), memory, pid or name; the selection follows its
  process as the list re-sorts
- **Tree**: each process under its parent, siblings sorted
- **Filter** by name, command line, user or pid (every word must match)
- **Signals** to the selected process, as in btop: TERM, KILL or one from a list,
  asked about first in the bottom edge. Only your own processes, never with sudo
- Columns drop as the box narrows: threads first, then the command, the meter, the
  user and the pid; the name, memory and CPU always show
- CPU % from `/proc/<pid>/stat` between two samples, as btop computes it: of the
  whole machine, or of one core like top
- **Settings**: `≡` or `s`/Tab; arrows, Enter and Esc work too. Changes apply at once
  and are saved
- **Colors**: border, text, an accent for the selection and the sorted column, and a
  gradient for CPU, with scheme presets and a color picker

## Displays

<!-- shots:proc -->
![proc: sorting, the tree and narrow boxes](docs/shots/proc.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| by cpu | the defaults |
| by memory | `sort = "mem"` |
| tree | `tree = true` |
| narrow | 49 x 12 cells |
<!-- /shots:proc -->

## Keys and clicks

| Key | Does |
| --- | --- |
| `j` `k` `↑` `↓`, PgUp PgDn, Home End (`g` `G`) | select a process (or click its row) |
| `c` `m` `p` `n`, `←` `→` | sort by CPU, memory, pid or name (or click a header) |
| `t` | tree view on or off |
| `f` `/` | type a filter (or click the funnel in the top edge; `/filter` with icons off) |
| `x` | send TERM to the selected process |
| `X` | send KILL |
| `S` | pick a signal: TERM, KILL, INT, HUP, STOP, CONT, USR1, USR2 |
| Esc | deselect, then clear the filter |

While typing the filter, the list follows each key; ↑ ↓ still move the selection,
Enter keeps the filter and Esc clears it. The mouse wheel scrolls the list.

btop's `k`, `t` and `s` are taken here (moving, the tree and settings), so signals are
on `x`, `X` and `S`. Each one asks first in the bottom edge,
`┘kill 1234 firefox (TERM)? y/n└`: `y` or Enter sends it, `n` or Esc doesn't (clicking
`y` or `n` works too). In the `S` list, ← → (or `h` `l`) and Enter pick a signal, or
type its number from 1 to 8, or click it. The result shows in the edge for a few
seconds (`sent TERM to 1234`, `no such process`) and the list is sampled again.

Only processes you own can be signalled; for anyone else's (root's, another user's)
the edge says `not yours` and nothing is sent. proc never asks for more rights (no
sudo, no pkexec). Just before sending, it checks that the pid still belongs to the
process you selected (by its start time), so a pid the kernel has since given to a new
process isn't signalled.

## Where it runs

- **Any terminal**, at whatever size it gets: a kitty or Ghostty window or split, a
  tmux or zellij pane. In tmux, `set -g mouse on` for clicks and the wheel (keys work
  without).
- **The desktop**, with `--panel` (kitty's `kitten panel`, Wayland layer-shell):
  a see-through inside, and moving with [draga](../draga) from settings or by
  holding `≡`. The panel takes the keyboard only while a process is selected or the
  filter is being typed. `✖` at the top right of the panel's settings (or `q`) closes it.

## Use

```sh
cargo build --release
target/release/proc              # in a terminal or pane
target/release/proc --panel      # on the desktop, placed by the config
```

Settings live in `~/.config/proc/config.toml` (written on the first change):
`sort` (`cpu`, `mem`, `pid` or `name`), `tree`, `interval` (seconds between
samples, default 2), `per_core` (CPU % of one core instead of the whole machine), `icons` (a Nerd Font
funnel for the filter, which kitty and Ghostty draw without the font; `false` for `/filter`),
`frame` (`on`, `off`, or `auto`: no box in tmux and zellij panes), `[colors]`,
`[panel]` (position, size, monitor, font size, tint, draga, `corner_radius`,
`aberration` and `shaders`: see rammi's README) and, rarely needed, `[host]` to
override what the terminal is detected to support. `--x`, `--y` and `--config`
override the config for one run.
Theme colors, `frame` and the panel's look default to the shared `~/.config/rammi/rammi.toml` (rammi's README, "Config files"); this file keeps only what differs.

Requires Rust to build, with the shared [rammi](../rammi) library next to this
repo; `--panel` needs kitty 0.40 or later. Linux only: it reads `/proc`.

## Settings

`≡` (or `s`, Tab) opens proc's own settings; a change applies at once and is saved.
`rammi settings` is the editor for every panel: the same rows, the theme and the look they
share, and adding, placing, starting and stopping panels. There a change shows on
the running panel at once and is kept by **Save**.

`--sample` runs it with made-up values in place of live ones, for screenshots and demos.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
