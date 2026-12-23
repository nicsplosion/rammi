# rammi shaders for kitty

Two custom shaders for [kitty](https://sw.kovidgoyal.net/kitty/custom-shaders/), made for
the rammi desktop widgets and usable in any kitty window:

- **rammi-chromatic-aberration**: red and blue read from either side, like a CRT whose
  color guns are slightly out of line. Bright text and lines get colored fringes; on
  see-through windows the fringes show as faint halos.
- **rammi-rounded-corners**: rounds the window's corners by making the pixels outside a
  rounded rectangle transparent, with a soft edge.

Needs kitty 0.49 or later and the slang shader compiler, `slangc` (Arch: `pacman -S
shader-slang`). Without `slangc` kitty logs an error and draws windows as before.

## Install

```sh
./install.sh            # into ~/.config/kitty/shaders (or $KITTY_CONFIG_DIRECTORY/shaders)
./install.sh --force    # also replace pipeline files you have edited
```

Or copy the `rammi-*.slang` and `rammi-*.pipeline` files into that folder yourself. Then, in
`kitty.conf`:

```conf
custom_shaders rammi-chromatic-aberration rammi-rounded-corners
```

Either name works on its own. With both, list the aberration first so the corners trim its
fringes.

## Configure

Each `.pipeline` file is that shader's settings (kitty's `var` lines). Edit the installed
copy; `install.sh` keeps it unless you pass `--force`. kitty picks up changes on restart.

| Setting | Shader | Default | Meaning |
|---|---|---|---|
| `SPLIT` | aberration | `2.0` | Red/blue split at the window's edges, device px |
| `RADIAL` | aberration | `0.65` | `0`: the same split everywhere (misaligned color guns); `1`: none at the centre, growing toward the edges (a lens) |
| `ANGLE` | aberration | `0.0` | Direction of the even part, degrees: `0` red to the right, `90` red up |
| `RADIUS` | corners | `10` | Corner radius, device px |

Values are in device pixels: on a screen scaled 2x, double them.

The corners only clear kitty's own drawing. A compositor that blurs behind the window (KDE's
blur effects) still blurs a square unless it gets the same radius (Better Blur DX: Corner
radius).

## In rammi panels

rammi widgets need no install: the shaders are inside each widget, which writes them out and
sets them at the right size for the screen's scale. In the widget's config, in logical px:

```toml
[panel]
corner_radius = 9
aberration = 2          # or, with every setting:

# [panel.aberration]
# split = 2
# radial = 0.65
# angle = 0
```

## License

MIT OR Apache-2.0, like the rest of rammi.
