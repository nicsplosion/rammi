# Weather

The weather now, and the next days where there's room.

![Weather on the desktop](img/weather.jpg)

```sh
rammi weather            # in a terminal
rammi weather --panel    # on the desktop
```

- From Open-Meteo or wttr.in, no key needed
- Set the place in its settings: a name, postal code or coordinates

## Displays

![Weather: its displays, in three themes](img/vedr.png)

Press `s` in the panel to change these, or edit `~/.config/vedr/config.toml`:

```toml
[weather]
icons = "theme"       # natural
icon_fill = "leds"    # dots, solid
units = "metric"
```

More: [vedr's README](../vedr/README.md)

---

[← Clock](clock.md) · [All panels](../README.md#panels) · [Music →](music.md)
