# blad

A few Markdown notes in tabs, for the terminal or the Linux desktop, framed like a
btop box. Part of **rammi**, a family of desktop panels.

*Blað* is Icelandic for a sheet of paper.

```
╭─┐ideas ✕┌─┐shopping┌─┐work┌─┐+┌──────────────╮
│ Panel ideas                                  │
│                                              │
│ • a notes panel, with tabs                   │
│ ☑ pick a name                                │
│ ☐ write the README                           │
│                                              │
│ ▌ Keep it simple: a few notes, always at     │
│   hand.                                      │
╰───────────────────────────────────┘18 words└─╯
```

- **A tab per note** in the top edge: click one to open it, double-click the open
  one to rename it, `✕` closes it and `+` adds one
- **Edit in the box**: click in the text (or Enter) and type. Selection, undo, and
  lists that carry on when you press Enter
- **Markdown as you type**: headings, bold, italic, strike, code, links, lists,
  tasks, quotes and rules are styled, and their marks are hidden except on the
  line you are editing. A click on a task's box ticks it
- **Markdown hints**: with *Hints button* on, a `?` in the top edge shows a sheet
  of what to type and what it becomes while the pointer is on it
- **Plain files**: each note is a `.md` file named for its title, in one folder.
  Saved a moment after you stop typing; a change made elsewhere shows up here
- **Settings**: `≡` or `s`/Tab; arrows, Enter and Esc work too. Changes apply at once
  and are saved
- **Colors**: border, text, and an accent for headings, bullets and links, with
  scheme presets and a color picker

## Displays

<!-- shots:blad -->
![blad: sample notes in tabs](docs/shots/blad.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| live | `markdown = "live"` |
| with marks | `markdown = "marks"` |
| off | `markdown = "plain"` |
<!-- /shots:blad -->

## Keys and clicks

While a note is only shown:

| Key | Does |
| --- | --- |
| Enter `e` `i`, or a click in the text | edit the note |
| `[` `]` `←` `→`, `1` to `9` | another tab |
| `n` `+` | a new note (type its title, Enter) |
| `r` F2, or a double click on the open tab | rename the note |
| `x` | close the note |
| `u` | bring back the note closed last |
| `j` `k` `↑` `↓`, PgUp PgDn Home End, the wheel | scroll |

While editing:

| Key | Does |
| --- | --- |
| Esc | stop editing (and save) |
| arrows, Home End, PgUp PgDn | move; with Ctrl by words, or to the start and end |
| Shift with any of those, or a drag | select; a double click selects a word |
| Ctrl+A | select everything |
| Ctrl+C, Ctrl+X | copy, cut (to the clipboard, through the terminal) |
| Ctrl+Z, Ctrl+Y | undo, redo |
| Tab, Shift+Tab | indent a list item or the selected lines, and back |
| Ctrl+Backspace | delete the word before the cursor |
| Ctrl+S | save now |
| Ctrl+T, F2 | a new note, rename this one |
| Ctrl+PgUp, Ctrl+PgDn, Alt+1 to Alt+9 | another tab |

Paste with the terminal's own paste (Ctrl+Shift+V in kitty). With nothing
selected, Ctrl+C closes blad, as it does every rammi panel; nothing typed is lost.

## Notes are files

The notes live in one folder, `~/.local/share/blad` unless *Folder* in the settings
says otherwise. Every `.md` file in it is a tab, and a note's title is its file's
name, so renaming a tab renames the file. Point *Folder* at a folder you sync or
edit elsewhere and the same notes are everywhere.

- A note is written a moment after the last change, when the panel loses the
  keyboard, and when it closes, through a temporary file, so a crash never leaves
  half a note. An empty note that was never written has no file.
- Every few seconds blad looks at the folder: a note changed by another program is
  read again, a new file becomes a tab, a deleted one's tab goes. If a note has
  changes here that are not saved yet, they win.
- Closing a tab moves its file to `closed/` in the folder (an empty note is
  deleted). `u` brings back the last one closed; older ones are there to move back
  by hand.
- `.tabs.toml` in the folder keeps the tabs' order and which one is open.

## Markdown

| Written | Shown |
| --- | --- |
| `# Title` to `###### Title` | a heading; the first two levels in the accent |
| `**bold**` `*italic*` `~~strike~~` (`__` and `_` too) | bold, italic, struck through |
| `` `code` ``, and lines between ` ``` ` fences | in the border color, left as written |
| `[text](address)`, `https://…` | the text, underlined in the accent |
| `- item` `* item` `+ item`, `1. item` | `•` bullets and numbers; wrapped rows line up under the text |
| `- [ ] task` `- [x] task` | `☐` and `☑`; a ticked task is dimmed and struck through |
| `> quote` | a bar and soft italics |
| `---` | a rule across the box |

*Markdown* in the settings chooses between **live** (as above), **with marks**
(styled, every mark shown) and **off** (the text as it is in the file). Tables,
images and HTML are left as text.

*Hints button* in the settings puts a `?` by the top right corner. Rest the pointer
on it and a sheet of these marks covers the note, each beside what it turns into;
move away (or press a key) and it is gone. Where the terminal doesn't report the
pointer moving, a click on `?` shows it and another puts it away.

## Where it runs

- **Any terminal**, at whatever size it gets: a kitty or Ghostty window or split, a
  tmux or zellij pane. In tmux, `set -g mouse on` for clicks (keys work without),
  and `set -g set-clipboard on` for Ctrl+C to reach the clipboard.
- **The desktop**, with `--panel` (kitty's `kitten panel`, Wayland layer-shell):
  a see-through inside, and moving and resizing with [draga](../draga) from
  settings or by holding `≡`. A click in the panel gives it the keyboard; a click
  anywhere else takes it away again, which saves the note and shows it clean.
  `✖` at the top right of the panel's settings (or `q`) closes it;
  `rammi-setup enable notes` (rammi's `tools/rammi-setup`) runs it at login.

## Use

```sh
cargo build --release
target/release/blad                  # in a terminal or pane
target/release/blad --panel          # on the desktop, placed by the config
target/release/blad --list           # the notes' titles
target/release/blad --print          # the open note, as text
target/release/blad --print work     # the note called work
```

With rammi installed it is `rammi notes`.

## Examples

[examples/](examples/) has something to start from:

- [`config.toml`](examples/config.toml): every setting with a comment. Copy it to
  `~/.config/blad/config.toml` and change `folder`.
- [`notes/`](examples/notes/): three sample notes, one of them a tour of the
  Markdown blad draws. From this folder, `blad --config examples/config.toml`
  opens them (edits are saved into the samples).
- [`notes-tmux.sh`](examples/notes-tmux.sh): a tmux session with the notes beside
  the to-do list ([verk](../verk)).

A note is only a Markdown file, so anything can write one:

```sh
echo "- [ ] call the plumber" >> ~/.local/share/blad/inbox.md   # shows up as a tab
blad --print inbox | grep -F "[ ]"                              # the open tasks
```

Settings live in `~/.config/blad/config.toml` (written on the first change):
`folder` (default `~/.local/share/blad`), `markdown` (`live`, `marks` or `plain`),
`words` (the word count in the bottom edge), `hints` (the `?` button), `frame` (`on`, `off`, or `auto`: no
box in tmux and zellij panes), `[colors]`, `[panel]` (position, size, monitor, font
size, tint, draga, `corner_radius`, `aberration` and `shaders`: see rammi's README)
and, rarely needed, `[host]` to override what the terminal is detected to support.
`--x`, `--y` and `--config` override the config for one run.
Theme colors, `frame` and the panel's look default to the shared `~/.config/rammi/rammi.toml` (rammi's README, "Config files"); this file keeps only what differs.

Requires Rust to build, with the shared [rammi](../rammi) library next to this
repo; `--panel` needs kitty 0.40 or later.

## Settings

`≡` (or `s`, Tab, while not editing) opens blad's own settings; a change applies at
once and is saved. `rammi settings` is the editor for every panel: the same rows,
the theme and the look they share, and adding, placing, starting and stopping
panels. There a change shows on the running panel at once and is kept by **Save**.

`--sample` runs it with made-up notes that are never written, for screenshots and demos.

## License


Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
