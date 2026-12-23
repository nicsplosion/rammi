# Network

Download above, upload below.

![Network on the desktop](img/net.jpg)

```sh
rammi net            # in a terminal
rammi net --panel    # on the desktop
```

- Speeds, totals and connections with more detail
- A log scale, so small traffic still shows

## Displays

![Network: its displays, in three themes](img/systm-net.png)

Press `s` in the panel to change these, or edit `~/.config/systm/net.toml`:

```toml
detail = "full"       # simple, more
[net]
log = true
```

More: [systm's README](../systm/README.md)

---

[← Memory](mem.md) · [All panels](../README.md#panels) · [GPU →](gpu.md)
