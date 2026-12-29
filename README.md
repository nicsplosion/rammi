# rammi

Desktop panels for Linux, written in Rust with [ratatui](https://ratatui.rs). They run on the
desktop through [kitty](https://sw.kovidgoyal.net/kitty/), or in any terminal or tmux pane.
One theme file restyles them all.

*Rammi* is Icelandic for "frame", or "framework".

| | |
|---|---|
| <a href="docs/img/look-paper.jpg"><img src="docs/img/look-paper.jpg" alt="paper"></a><br>**paper**: George Hull, *Blade Runner 2049* spinner | <a href="docs/img/look-dust.jpg"><img src="docs/img/look-dust.jpg" alt="dust"></a><br>**dust**: *Blade Runner 2049*, shot by Roger Deakins |
| <a href="docs/img/look-tyrell.jpg"><img src="docs/img/look-tyrell.jpg" alt="tyrell"></a><br>**tyrell**: Syd Mead, *Blade Runner* lightning | <a href="docs/img/look-caliban.jpg"><img src="docs/img/look-caliban.jpg" alt="caliban"></a><br>**caliban**: Cornelius Dämmrich, *Caliban* |

Four desktops, the same panels. Only the theme, layout and wallpaper change; the wallpapers
belong to their artists and aren't included.

## Panels

Each has a short page with screenshots and its main settings.

| Panel | | Command |
|---|---|---|
| [Clock](docs/clock.md) | The time and date. | `rammi clock` |
| [Weather](docs/weather.md) | The weather now, and the next days where there's room. | `rammi weather` |
| [Music](docs/music.md) | What's playing, with a live spectrum. | `rammi music` |
| [CPU](docs/cpu.md) | Processor load, flat or in 3D. | `rammi cpu` |
| [Memory](docs/mem.md) | Memory and swap in use. | `rammi mem` |
| [Network](docs/net.md) | Download above, upload below. | `rammi net` |
| [GPU](docs/gpu.md) | Graphics load. | `rammi gpu` |
| [Disks](docs/disk.md) | Space used, and reads and writes. | `rammi disk` |
| [Battery](docs/battery.md) | Charge, power and time left. | `rammi battery` |
| [System info](docs/info.md) | Your system in a few lines. | `rammi info` |
| [Processes](docs/procs.md) | What's running, like btop's list. | `rammi procs` |
| [News](docs/news.md) | Headlines from RSS feeds. | `rammi news` |
| [Stocks](docs/stocks.md) | Prices with the day's graph. | `rammi stocks` |
| [To-do](docs/todo.md) | A [todo.txt](https://github.com/todotxt/todo.txt) list. | `rammi todo` |
| [Notes](docs/notes.md) | A few Markdown notes in tabs. | `rammi notes` |
| [Timer](docs/timer.md) | A focus timer, in rounds. | `rammi timer` |
| [Pictures](docs/view.md) | Any picture as a grid of lights. | `rammi view` |

[Moving panels](docs/moving.md): drag one and it lines up with the others.

`rammi settings` edits all of them, and the theme, while they run.

## Try it

You need Rust 1.89 or later and a C compiler. To put panels on the desktop: kitty 0.40 or later,
and a Wayland desktop with layer-shell (KDE Plasma, Hyprland, Sway; not GNOME). In a terminal
they run anywhere.

```sh
git clone https://github.com/nicsplosion/rammi
cd rammi
cargo build --release
./install             # to ~/.local (its bin must be on your PATH); --uninstall removes it
rammi setup init      # writes ~/.config/rammi/rammi.toml
rammi clock           # in this terminal
rammi clock --panel   # on the desktop
```

That is the latest. Each release is tagged, so `git clone --branch v0.2.0 …` gets that
version and stays there; the [releases](https://github.com/nicsplosion/rammi/releases) say
what changed.

`rammi setup enable clock music` opens panels now and at login, each in a free spot; drag them
from there. `rammi help` lists everything.

## One theme

Colors are set once, in `~/.config/rammi/rammi.toml`:

```toml
[colors]
theme = "ember"

[themes.ember]
border = "#ffb000"
text = "#ffd890"
accent = "#fff0c4"
gradient = ["#5c2e00", "#d17f00", "#ffd060"]
```

## About

A personal project, built with a lot of help from Claude. MIT or Apache-2.0, as you prefer.
