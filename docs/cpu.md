# CPU

Processor load, flat or in 3D.

![CPU on the desktop](img/cpu.jpg)

```sh
rammi cpu            # in a terminal
rammi cpu --panel    # on the desktop
```

- Load over time, a tile per core, or a 3D shape made of the cores
- Temperature, clock and load average with more detail

## Displays

![CPU: its displays, in three themes](img/systm-cpu.png)

![CPU: its displays, in three themes](img/systm-cpu-3d.png)

Press `s` in the panel to change these, or edit `~/.config/systm/cpu.toml`:

```toml
detail = "more"       # simple, full
[cpu]
view = "3d"           # mirror, graph, grid
[cpu.view3d]
shape = "3d-bars"     # 3d-mesh, bars, fan, tunnel
```

More: [systm's README](../systm/README.md)

---

[← Music](music.md) · [All panels](../README.md#panels) · [Memory →](mem.md)
