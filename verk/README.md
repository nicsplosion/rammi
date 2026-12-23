# verk

A [todo.txt](https://github.com/todotxt/todo.txt) list for the terminal or the
Linux desktop, framed like a btop box. Part of **rammi**, a family of desktop
panels.

*Verk* is Icelandic for work, a task.

```
╭─┐todo┌───────────────────────────────┐+┌───╮
│›A call the plumber @phone         tomorrow │
│ B book flights +travel          2027-01-08 │
│ B renew passport +travel                   │
│ C pay rent rec:+1m              2027-01-01 │
│   buy coffee filters @shop                 │
│                                            │
╰─────────────────────┘done · edit · delete└─╯
```

- The open tasks by priority, due date or file order, with due dates as *today*,
  *tomorrow*, a weekday, a date, or *2d late*
- Redrawn as soon as the file changes, whoever changed it
- **Edit in the box**: add, mark done or reopen, edit and delete tasks, or open the
  file in your editor
- **Filter** by `+project`, `@context`, words, or `-term` to leave things out
- **Settings**: `≡` or `s`/Tab; arrows, Enter and Esc work too. Changes apply at once
  and are saved
- **Colors**: border, text, an accent for priority A and a gradient for the rest,
  with scheme presets and a color picker

## Displays

<!-- shots:verk -->
![verk: a sample todo list](docs/shots/verk.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| priority | `sort = "priority"` |
| due | `sort = "due"` |
| file | `sort = "file"` |
<!-- /shots:verk -->

## Keys and clicks

| Key | Does |
| --- | --- |
| `j` `k` `↑` `↓`, PgUp PgDn Home End | select a task |
| `a` `n` `+` | add a task (or click `+` in the top edge) |
| `e` Enter | edit the selected task |
| `x` Space | mark it done, or reopen it (or click its priority) |
| `d` Delete | delete it, after a `y` |
| `o` | open the file in your editor |
| `r` | read the file again |
| Esc | deselect, or cancel typing |

While typing, Enter saves and Esc cancels; the bottom edge has `✔` and `✖` for
the mouse. A task you add gets today's date after its priority, as todo.txt asks.

Edits change only their own line, after checking it is still what was shown, and
are saved by writing a new file and renaming it over the old one: a symlinked file
stays a symlink, and Windows line endings stay as they were.

`o` uses `$VISUAL`, then `$EDITOR`, then nano, micro, vim or vi. In tmux it opens a
new window, in zellij a floating pane, and otherwise a new terminal (`$TERMINAL`,
or kitty, Ghostty, foot, Alacritty, WezTerm or Konsole).

## todo.txt extras

Beyond the format itself, verk understands these common tags:

- `due:2026-12-24`, shown at the right
- `t:2026-12-24`, a start date: hidden until then, unless *Show later* is on
- `h:1`, never shown
- `rec:1w`, repeats: marking it done adds the next one. `d`, `w`, `m`, `y`, or `b`
  for business days; `rec:+1m` counts from the old due date instead of from
  today. With no `due:`, the new task gets one
- `pri:A` on a done task, where its priority went, so reopening puts it back

## Where it runs

- **Any terminal**, at whatever size it gets: a kitty or Ghostty window or split, a
  tmux or zellij pane. In tmux, `set -g mouse on` for clicks (keys work without).
- **The desktop**, with `--panel` (kitty's `kitten panel`, Wayland layer-shell):
  a see-through inside, and moving with [draga](../draga) from settings or by
  holding `≡`. The panel takes the keyboard only while a task is selected or
  being typed.
  `✖` at the top right of the panel's settings (or `q`) closes it; `rammi-setup enable verk` (rammi's `tools/rammi-setup`)
  runs it at login.

## Use

```sh
cargo build --release
target/release/verk                      # in a terminal or pane
target/release/verk --panel              # on the desktop, placed by the config
target/release/verk --print              # the list once, with line numbers
target/release/verk add "(B) call mum"   # add a task
target/release/verk done 3               # mark line 3 done
```

Settings live in `~/.config/verk/config.toml` (written on the first change):
`file` (default `~/todo.txt`), `filter`, `sort` (`priority`, `due` or `file`),
`show_done`, `show_later`, `max_items` (0 for all that fit), `numbers`, `frame`
(`on`, `off`, or `auto`: no box in tmux and zellij panes), `[colors]`, `[panel]`
(position, size, monitor, font size, tint, draga, `corner_radius`, `aberration` and
`shaders`: see rammi's README) and, rarely needed, `[host]` to override what the
terminal is detected to support. `--x`, `--y` and `--config` override the config
for one run.
Theme colors, `frame` and the panel's look default to the shared `~/.config/rammi/rammi.toml` (rammi's README, "Config files"); this file keeps only what differs.

Requires Rust to build, with the shared [rammi](../rammi) library next to this
repo; `--panel` needs kitty 0.40 or later. File watching uses inotify, with a
check every few seconds as a fallback.

## Settings

`≡` (or `s`, Tab) opens verk's own settings; a change applies at once and is saved.
`rammi settings` is the editor for every panel: the same rows, the theme and the look they
share, and adding, placing, starting and stopping panels. There a change shows on
the running panel at once and is kept by **Save**.

`--sample` runs it with made-up values in place of live ones, for screenshots and demos.

## Status line

`verk --status` prints the open tasks in one line and exits, for a tmux or zjstatus
status bar: the count and the most pressing task.

```
☐ 3 · call the plumber @phone
```

`--status=short` gives only the count, `--status=long` adds the late count, the
priority and the due date; `--tmux` adds tmux color
codes from `[colors]`; `--width N` drops to a shorter line to fit.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
