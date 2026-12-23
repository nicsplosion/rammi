# Disks

Space used, and reads and writes.

![Disks on the desktop](img/disk.jpg)

```sh
rammi disk            # in a terminal
rammi disk --panel    # on the desktop
```

- A bar per drive
- Full detail adds a graph for each

## Displays

![Disks: its displays, in three themes](img/systm-disk.png)

Press `s` in the panel to change these, or edit `~/.config/systm/disk.toml`:

```toml
detail = "full"       # simple, more
```

More: [systm's README](../systm/README.md)

---

[← GPU](gpu.md) · [All panels](../README.md#panels) · [Battery →](battery.md)
