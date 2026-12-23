# Processes

What's running, like btop's list.

![Processes on the desktop](img/procs.jpg)

```sh
rammi procs            # in a terminal
rammi procs --panel    # on the desktop
```

- Sort, filter, or show as a tree
- Can stop your own processes, and asks first

## Displays

![Processes: its displays, in three themes](img/proc.png)

Press `s` in the panel to change these, or edit `~/.config/proc/config.toml`:

```toml
sort = "mem"          # cpu, pid, name
tree = false
```

More: [proc's README](../proc/README.md)

---

[← System info](info.md) · [All panels](../README.md#panels) · [News →](news.md)
