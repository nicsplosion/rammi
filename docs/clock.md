# Clock

The time and date.

![Clock on the desktop](img/clock.jpg)

```sh
rammi clock            # in a terminal
rammi clock --panel    # on the desktop
```

- Seven built-in fonts, or any font you have installed
- 12 or 24 hours, seconds, and the date in the top edge

## Displays

![Clock: its displays, in three themes](img/timi.png)

Press `s` in the panel to change these, or edit `~/.config/timi/config.toml`:

```toml
[clock]
font = "leds"     # block, segment, thin, sans, mono, serif, system
date = "short"    # long, numeric, off
```

More: [timi's README](../timi/README.md)

---

[← Pictures](view.md) · [All panels](../README.md#panels) · [Weather →](weather.md)
