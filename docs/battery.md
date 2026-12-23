# Battery

Charge, power and time left.

![Battery on the desktop](img/battery.jpg)

```sh
rammi battery            # in a terminal
rammi battery --panel    # on the desktop
```

- Graph the charge or the watts
- Can show the battery's health

## Displays

![Battery: its displays, in three themes](img/systm-battery.png)

Press `s` in the panel to change these, or edit `~/.config/systm/battery.toml`:

```toml
[battery]
shows = "charge"      # watts
```

More: [systm's README](../systm/README.md)

---

[← Disks](disk.md) · [All panels](../README.md#panels) · [System info →](info.md)
