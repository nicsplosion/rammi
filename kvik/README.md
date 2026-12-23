# kvik

A picture viewer for the Linux desktop that draws the picture as an LED dot matrix, like
[rammi3d](../rammi3d)'s gallery, framed like a btop box. It saves what it shows as a PNG,
so any picture can get the panels' look. Part of **rammi**, a family of desktop panels.

*Kvik* is from Icelandic *kvikur*, "lively", as in *kvikmynd*, "movie".

```
╭──────────────────────────────────────────╮
│ ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ●  │
│ ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ●  │
│ ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ●  │
│ ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ●  │
│ ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ● ●  │
╰───┘venice.jpg└─┘◀ 3/12 ▶└────────────────╯
```

- **Looks**: leds (round dots, each the color of the pixels under it) or pixels (square,
  hard-edged), with the gallery's Resolution (up to 512 dots across), Dot size and Pixel size steps
- **Palettes**: original (the picture's own colors, the default), or amber, phosphor,
  mono, infrared and theme (the panel's gradient), which map each pixel's brightness onto
  their colors
- **Scale**: fit (all of the picture, with empty bands), fill (cropped to the box), or
  frame to picture (the panel's height follows the picture's shape, up to 1200 px tall;
  a taller picture narrows it instead)
- **Arrows**: ◀ ▶ either side of the count in the middle of the bottom edge, to click
  through a folder (on by default); the picture's name is at the left
- **Picture clicks**: ignored by default, so the picture takes no clicks and only the
  arrows and `≡` do; set to step, a click on its left or right half (or the wheel) steps
  back or on
- **Folders**: open a picture to step through the others in its folder, or open a folder
- **Save**: a PNG of what it shows, 1920 or 3840 px wide or as big as on screen, on black
  or see-through, into `kvik/` in your pictures folder
- Pictures: JPEG, PNG and WebP. Video (MP4, GIF; without sound) is planned.

## Displays

<!-- shots:kvik -->
![kvik: looks, palettes and scale](docs/shots/kvik.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| leds | the defaults |
| pixels | `look = "pixels"`, `pixel = 4` |
| amber | `palette = "amber"` |
| phosphor | `palette = "phosphor"` |
| theme | `palette = "theme"` |
| fill | `scale = "fill"` |
<!-- /shots:kvik -->

## Where it runs

kvik needs kitty's graphics: **on the desktop** with `--panel` (kitty's `kitten
panel`, Wayland layer-shell; moving and resizing with [draga](../draga) from settings or by
holding `≡`), or in a **kitty window**. In tmux, zellij or a terminal without kitty
graphics it says so instead of drawing.

## Use

```sh
cargo build --release
target/release/kvik ~/Pictures/los-angeles.jpg            # in a kitty window
target/release/kvik --panel ~/Pictures/trips/              # on the desktop
target/release/kvik --panel                                # the config's file
```

| Key | |
|---|---|
| ← → (or `p` `n`, Space, the wheel, a click on the left or right half) | previous / next picture in the folder |
| Home End | first / last |
| `f` | fit / fill / frame to picture |
| `w` | save a PNG (also Save → PNG in settings) |
| `s` or Tab, `≡` | settings |
| `q` | quit (in a panel: close it) |

A save is named after the picture (`los-angeles.png`, then `los-angeles-2.png`, …; never
over a file) in `$(xdg-user-dir PICTURES)/kvik/`, else `~/Pictures/kvik/`. The bottom edge
says where it went.

Settings live in `~/.config/kvik/config.toml` (written on the first change): `file` (a
picture or a folder; stepping through a folder opened at a file moves it along, so the
next start opens there), `look` (`leds`, `pixels`), `palette`, `dots`, `dot_size`,
`pixel`, `scale` (`fit`, `fill`, `frame`), `arrows`, `picture_clicks`, `save_width` (`"panel"`, `"1920"`, `"3840"`),
`background` (`black`, `transparent`), `frame`, `[colors]`, `[panel]` (position, size,
monitor, font size, tint, draga, `corner_radius`, `aberration` and `shaders`: see rammi's
README) and `[host]`. `--x`, `--y` and `--config` override the config for one run.
Theme colors, `frame` and the panel's look default to the shared `~/.config/rammi/rammi.toml`
(rammi's README, "Config files"); this file keeps only what differs.

Requires Rust to build, with the shared [rammi](../rammi) library next to this repo;
`--panel` needs kitty 0.40 or later.

## Settings

`≡` (or `s`, Tab) opens kvik's own settings; a change applies at once and is saved.
`rammi settings` is the editor for every panel: the same rows, the theme and the look they
share, and adding, placing, starting and stopping panels. There a change shows on
the running panel at once and is kept by **Save**.

`--sample` is for screenshots and demos: it shows the configured picture, or a made-up
one when there is none.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
