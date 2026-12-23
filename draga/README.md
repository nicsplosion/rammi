# draga

Drag a desktop panel to a new spot. Part of **rammi**, a family of desktop panels.

*Draga* is Old Norse for "to drag, to draw".

![A panel dragged until it lines up with two others](docs/lining-up.gif)

draga covers a monitor with a light dim and four registration marks around a panel's
rectangle, plus a small popup listing the keys and the live position and size. Drag to
move, drag a corner to resize (with `--resize`), let go to finish. It prints the new
rectangle as `x y width height`; the panel applies it.

## Use

```
cargo build --release
target/release/draga --output DP-1 --rect 2985,234,450,94 --resize --min-size 240,60 --color '#e6500a'
3120 410 520 94
```

Coordinates are logical px relative to the output. Exit status: 0 placed, 1 cancelled, 2 error.

rammi's panels run it for you: hold the `≡`, or use the grab bar or `m` in its
settings. They pass their place, a color from their theme and the other panels on the
same output, so panels line up with each other.

## Settings

draga has no config file; the caller sets it all with options (`draga --help`):

| Option | Sets |
|---|---|
| `--rect X,Y,W,H` | where the panel is now (required) |
| `--output NAME` | the monitor to cover, e.g. `DP-1`; the compositor's choice without it |
| `--resize`, `--min-size W,H`, `--step W,H` | allow resizing from the corners, the smallest size, and sizes in whole steps (a terminal's cells) |
| `--snap-to X,Y,W,H` | another rectangle to line up with; repeatable |
| `--gap N` | the space kept from the output's edges and from those rectangles when snapping (0) |
| `--snap N` | the snap distance in px (12); 0 starts with snapping off |
| `--follow` | the rectangle follows the pointer, centered on it, and a click places it (the popup says "Click to choose a location"): for something new that has no place yet |
| `--color`, `--dim`, `--font` | the color of the marks and popup frame, the opacity of the dim (0.15), the popup's font file |

### Lining up

Within 12 px (`--snap`) the rectangle jumps into line. Across and down are separate, so it can
take its left edge from one panel and its middle from another, as in the picture above. It
lines up with:

| With | Across | Down |
|---|---|---|
| the other panels (`--snap-to`) | left to left, center to center, right to right | top to top, middle to middle, bottom to bottom |
| the other panels, side by side | against its left or right side, `--gap` apart | above or below it, `--gap` apart |
| the monitor | the edges, `--gap` in, and the center | the same |

The nearest wins. While it is in line with a panel or the monitor's center, a line runs
through everything it lines up with. Hold Ctrl to place freely, or press `s` to turn snapping off.

The picture is recorded from real panels by the workshop's `shots/draga-gif`.

## Keys and clicks

| Input | Does |
|---|---|
| Drag, release | move, place |
| Drag a corner, release | resize (with `--resize`), place |
| Arrow keys (Shift: ×10) | nudge |
| Alt + arrow keys | resize from the bottom-right corner (with `--resize`) |
| `s` / hold Ctrl | snapping on or off / skip it while dragging |
| `h` | show or hide the popup |
| Enter | place |
| Esc, right-click | cancel |

## Where it runs

On a Wayland compositor with wlr-layer-shell and wp_viewporter: KDE Plasma, Hyprland, Sway,
niri, river, Wayfire and others. GNOME has no layer-shell. wp_fractional_scale is used when
available for sharp marks.

## Requirements

- fontconfig's `fc-match`, to find the popup's monospace font (not with `--font`)
- Rust 1.89 or later, to build

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
