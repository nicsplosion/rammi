# Music

What's playing, with a live spectrum.

![Music on the desktop](img/music.jpg)

```sh
rammi music            # in a terminal
rammi music --panel    # on the desktop
```

- Works with Spotify, browsers, mpv and other MPRIS players
- Play, skip, seek and volume, by mouse or keys
- The spectrum needs [cava](https://github.com/karlstav/cava)

## Displays

![Music: its displays, in three themes](img/omr.png)

Press `s` in the panel to change these, or edit `~/.config/omr/config.toml`:

```toml
album_art = "dots"    # photo, blocks, off
bar_style = "dots"
```

More: [omr's README](../omr/README.md)

---

[← Weather](weather.md) · [All panels](../README.md#panels) · [CPU →](cpu.md)
