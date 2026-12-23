# News

Headlines from RSS feeds.

![News on the desktop](img/news.jpg)

```sh
rammi news            # in a terminal
rammi news --panel    # on the desktop
```

- Built-in tech feeds, plus your own
- The headline's picture beside it, where the feed has one
- One headline at a time or a ticker; click to open

## Displays

![News: its displays, in three themes](img/fregn.png)

Press `s` in the panel to change these, or edit `~/.config/fregn/config.toml`:

```toml
[feeds]
presets = ["linux", "hacker"]
[display]
mode = "rotate"       # scroll
picture = "dots"      # photo, blocks, off
```

More: [fregn's README](../fregn/README.md)

---

[← Processes](procs.md) · [All panels](../README.md#panels) · [Stocks →](stocks.md)
