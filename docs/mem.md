# Memory

Memory and swap in use.

![Memory on the desktop](img/mem.jpg)

```sh
rammi mem            # in a terminal
rammi mem --panel    # on the desktop
```

- Used, cache and free as layers, or one plain graph
- Full detail adds the biggest programs

## Displays

![Memory: its displays, in three themes](img/systm-mem.png)

Press `s` in the panel to change these, or edit `~/.config/systm/mem.toml`:

```toml
detail = "full"       # simple, more
[mem]
view = "strata"       # graph, mirror
```

More: [systm's README](../systm/README.md)

---

[← CPU](cpu.md) · [All panels](../README.md#panels) · [Network →](net.md)
