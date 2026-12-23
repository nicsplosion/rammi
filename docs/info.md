# System info

Your system in a few lines.

![System info on the desktop](img/info.jpg)

```sh
rammi info            # in a terminal
rammi info --panel    # on the desktop
```

- Kernel, uptime, packages and so on
- Every line can be turned off; live readings can be added

## Displays

![System info: its displays, in three themes](img/systm-info.png)

Press `s` in the panel to change these, or edit `~/.config/systm/info.toml`:

```toml
[info]
live = true
hide = ["user", "host"]
```

More: [systm's README](../systm/README.md)

---

[← Battery](battery.md) · [All panels](../README.md#panels) · [Processes →](procs.md)
