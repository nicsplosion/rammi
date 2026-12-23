# GPU

Graphics load.

![GPU on the desktop](img/gpu.jpg)

```sh
rammi gpu            # in a terminal
rammi gpu --panel    # on the desktop
```

- Load, clock, memory, temperature and power
- Intel and AMD; NVIDIA isn't supported yet

## Displays

![GPU: its displays, in three themes](img/systm-gpu.png)

Press `s` in the panel to change these, or edit `~/.config/systm/gpu.toml`:

```toml
detail = "more"       # simple
[gpu]
view = "graph"        # mirror, engines
```

More: [systm's README](../systm/README.md)

---

[← Network](net.md) · [All panels](../README.md#panels) · [Disks →](disk.md)
