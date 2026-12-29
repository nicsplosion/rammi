# systm

System status for the terminal or the Linux desktop: big braille graphs and little text, a
cleaner take on btop. Part of **rammi**, a family of desktop panels.

Each component is its own box, like the boxes of a btop column: `systm cpu`, `mem`, `net`,
`gpu`, `disk` and `battery`, plus `info`, a quiet summary of facts. Each has its own config
file, panel, size and colors, so each moves and saves on its own.

<!-- shots:systm -->
![systm: one box per component](docs/shots/systm.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| cpu | `systm cpu` |
| mem | `systm mem` |
| net | `systm net` |
| gpu | `systm gpu` |
| info | `systm info`, `info.hide = ["user", "host"]` |
<!-- /shots:systm -->

## Displays

A section per box: the settings that change what it shows (in `~/.config/systm/<box>.toml`)
and a grid of them, with made-up values.

`detail = "simple" | "more" | "full"` shows more than a box's simple view, which is the
default: `more` adds btop-style numbers beside the graph, and `full` a list under it. The box
keeps its size: the detail takes room from the graph, which keeps at least half the box, and a
bigger box gives the graph its room back first, then lets the detail grow. A detail that
doesn't fit is left out. disk's `full` is the exception: its per-disk graphs take the I/O
graph's place instead of sharing it. cpu, mem, net and disk have all three levels and gpu the
first two; battery and info have none.

`graph = "line"` draws the plain graphs as a line instead of filled.

### cpu

```toml
detail = "simple"      # more, full
[cpu]
view = "mirror"        # graph, grid, 3d
upper = "total"        # user, system, iowait: the mirror's halves
lower = "total"
per_core = "auto"      # always, never
```

<!-- shots:systm-cpu -->
![systm cpu: each view](docs/shots/systm-cpu.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| mirror | `cpu.view = "mirror"` |
| graph | `cpu.view = "graph"` |
| line | `graph = "line"`, `cpu.view = "graph"` |
| grid | `cpu.view = "grid"` |
| per core | `cpu.per_core = "always"` |
<!-- /shots:systm-cpu -->

- **Views** of the load from `/proc/stat`, the newest sample at the right:
  - **mirror** (the default): btop's up/down cpu graph. One field grows up from a center
    line and another down from it, colored by distance from the line, so peaks are the
    hottest. Each half shows total, user (+nice), system (+irq, softirq) or iowait; both
    are total by default, as in btop (`cpu_graph_upper`/`_lower = "Auto"`). Two different
    fields get a row between the halves naming them (`user ▲▼ iowait`)
  - **graph**: one graph of the total, filled or line, colored by height
  - **grid**: a tile per logical CPU, its load over its own graph, arranged to keep the
    tiles square-ish for any core count and box size
  - **3d**: the cores' loads as a 3D shape (below)
- **Temperature** of the CPU package from hwmon (coretemp `Package id 0`, k10temp/zenpower
  `Tdie`/`Tctl`) or the thermal zones (`x86_pkg_temp`); hidden when there's none
- **Per core** (mirror and graph, at simple detail): a strip of bars while a core is pinned
  (90% or more, held 3 s), or always, or never
- **Top process**: while the total is 60% or more, the command using the most CPU (summed
  over its processes, in % of one core like top) in the bottom edge
- **Info** (each off by default, in `[cpu.info]`): the `model` at the left of the bottom
  edge, the average `clock` and `uptime` (`1.1 GHz up 1d 10h`, read once a second) at its
  right, where the top process takes over while the CPU is busy

#### 3d view

```toml
[cpu]
view = "3d"
[cpu.view3d]
shape = "3d-mesh"
```

<!-- shots:systm-cpu-3d -->
![systm cpu: 3d shapes](docs/shots/systm-cpu-3d.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| 3d-mesh | `cpu.view = "3d"`, `cpu.view3d.shape = "3d-mesh"` |
| 3d-bars | `cpu.view = "3d"`, `cpu.view3d.shape = "3d-bars"` |
| bars | `cpu.view = "3d"`, `cpu.view3d.shape = "bars"` |
| fan | `cpu.view = "3d"`, `cpu.view3d.shape = "fan"` |
| tunnel | `cpu.view = "3d"`, `cpu.view3d.shape = "tunnel"` |
<!-- /shots:systm-cpu-3d -->

Rendered with rammi3d and colored by height along the theme's gradient.

- **Shape**: `3d-mesh` (the default: a surface of a vertex per core per sample, receding into
  the screen as samples age), `3d-bars` (a row of bars per sample, the same way), `3d-stack`
  (those bars split into user, system and iowait), `plane` (a vertex per core raised by its
  load), `bars` (a bar per core on the plane), `fan` (a wedge per core spreading from a far
  point), `tunnel` (flying down a tube that load pushes in), `carousel` (bars on a turning
  ring) and `ribbons` (a glowing trace per core)
- **Look**: `leds` (spaced round dots, with Resolution and Dot size), `pixels`, or as text
  `dots` (braille) and `blocks` (half blocks). The picture looks, `leds` and `pixels`, need
  kitty graphics and become `dots` and `blocks` elsewhere. Unless set, a dot's size follows
  how close together the dots are on screen (in the tunnel it's 72%)
- **Brightness** lifts the colors so small dots still read; **Contrast** (150% unless set)
  deepens the dim parts, leaving the brightest as they are
- Each shape's camera, form and look come from its preset; `look`, `dots`, `dot_size`,
  `pixel`, `brightness` and `contrast` go over it. Choosing another shape in the settings goes
  back to the preset's look
- It draws at 25 frames a second (it eases between samples and fades the newest row in), so
  it costs more CPU than the braille views, and it keeps running behind the settings so a
  change shows as you make it

#### cpu detail

<!-- shots:systm-cpu-detail -->
![systm cpu: detail levels](docs/shots/systm-cpu-detail.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| simple | `detail = "simple"` |
| more | `detail = "more"` |
| full | `detail = "full"` |
| 3d, more | `detail = "more"`, `cpu.view = "3d"` |
<!-- /shots:systm-cpu-detail -->

- `more`: a column beside the graph: on hybrid CPUs a meter per kind of core
  (`P 27% 43°`, `E 4% 41°`: the mean load and the hottest core, from coretemp's per-core
  sensors), a bar per core with the kinds apart, the load average and the clock (it
  replaces the per-core strip). On a hybrid CPU the 3d view keeps the whole box instead, with
  the P and E readings in the top edge
- `full`: the graph across the whole width, and under it the commands using the most CPU
  (up to five) at the left with that column at the right

### mem

```toml
detail = "simple"      # more, full
[mem]
view = "strata"        # graph, mirror
lower = "swap"         # cache: the mirror's lower half
[mem.warn]             # from where a reading is marked; 0 never
swap = 50              # % of the swap in use
swap_in = 200          # KB a second read back from swap
pressure = 10          # % of the last 10 s a task waited for memory
```

<!-- shots:systm-mem -->
![systm mem: each view](docs/shots/systm-mem.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| strata | `mem.view = "strata"` |
| graph | `mem.view = "graph"` |
| line | `graph = "line"`, `mem.view = "graph"` |
| mirror: swap | `mem.view = "mirror"`, `mem.lower = "swap"` |
| mirror: cache | `mem.view = "mirror"`, `mem.lower = "cache"` |
<!-- /shots:systm-mem -->

- **strata** (the default): used (total − available, as `free` counts it) at the bottom,
  the cache the kernel can hand back (available − free) above it, free on top, stacked to
  the total over time; used and cache take the two ends of the scheme's gradient, free
  the text color as a sparse stipple
- **graph**: used alone
- **mirror**: used grows up from a center line and swap (while in use) or buff/cache down
- `57% 18.1/32 GB` in the top edge (GiB, as free and btop count them)
- **Top process**: while used is 80% or more, the command holding the most memory (summed
  over its processes) in the bottom edge
- **Running short**: `swap 18.0 GB in 1.2 MB/s` at the left of the bottom edge, in the
  accent color, while half the swap or more is in use (the swap amounts take the color too)
  or pages are being read back from swap, which is when a machine that swaps to zram starts
  to lag. Swap in use below that is not marked. Under memory pressure (`some avg10` of
  `/proc/pressure/memory`) the % in the top edge takes the theme's alarm color, named
  Pressure in the colors. The levels are in `[mem.warn]`

#### mem detail

<!-- shots:systm-mem-detail -->
![systm mem: detail levels](docs/shots/systm-mem-detail.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| simple | `detail = "simple"` |
| more | `detail = "more"` |
| full | `detail = "full"` |
<!-- /shots:systm-mem-detail -->

- `simple` (the default): the graph and the reading in the top edge
- `more`: the amounts in a column at the right (used, available, cache, free, and swap on
  machines with swap), the labels in their stratum's color
- `full`: a sparkline of each amount's history, zram's compression on machines that swap to
  zram (`zram 3.4× 717 MB`: what it holds per byte of RAM, and the RAM it takes), and the
  commands holding the most memory (up to five) under the graph

### net

```toml
detail = "simple"      # more, full
[net]
interface = "auto"     # or a name
scale = "separate"     # shared
log = true
upload = "contrast"    # the hue opposite download's, or match
```

<!-- shots:systm-net -->
![systm net: scales and detail](docs/shots/systm-net.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| log scale | `net.log = true` |
| linear scale | `net.log = false` |
| more | `detail = "more"` |
| full | `detail = "full"`, 60 x 14 cells |
<!-- /shots:systm-net -->

- **Interface**: `auto` follows the default route, wired before Wi-Fi (a docked laptop has
  both), looked at again every 3 s; or pin one by name
- **Download** grows up from a center line in the scheme's gradient and **upload** down in
  its complement (the same colors with the hue turned half way round), so the halves read
  apart; the rates in the top edge take their half's color
- **Log scale** (on by default): 1 KB/s to the peak, so a trickle keeps its shape beside a
  burst; off, linear from zero
- Each half is scaled to its own peak, or both to the larger one (`scale = "shared"`), rounded
  to 1, 2 or 5 × 10ⁿ; the scale shows dim in the left corners (`20M`, `500K`)
- **Info** (in `[net.info]`): the interface `name` (on by default) and IPv4 address (`ip`) at
  the left of the bottom edge, the Wi-Fi network and signal (`wifi`) at its right
- **Detail** `more`: btop's numbers in a column beside the graph, per direction the rate now
  (with a meter of the peak), the peak since the box began watching the interface and the
  total since boot; then the interface's IPv4 address and gateway. `full`: that, plus the
  established TCP connections, and a row per interface that's up under the graph (the shown
  one first, then the busiest) with its rates and, where there's room, a sparkline of its
  traffic

### gpu

```toml
detail = "simple"      # more
[gpu]
view = "graph"         # mirror, engines
lower = "freq"         # power: the mirror's lower half
```

<!-- shots:systm-gpu -->
![systm gpu: views and detail](docs/shots/systm-gpu.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| graph | `gpu.view = "graph"` |
| mirror | `gpu.view = "mirror"` |
| engines | `gpu.view = "engines"` |
| more | `detail = "more"` |
<!-- /shots:systm-gpu -->

- **Busy**: the busiest engine, from every GPU client's `/proc/<pid>/fdinfo` (the kernel's
  drm-usage-stats, as nvtop and intel_gpu_top read them; the user's own processes, so no
  root), or amdgpu's `gpu_busy_percent`. Without any readable client it falls back to the
  clock's share of its maximum, marked `~`. It reads xe, i915 and amdgpu cards; NVIDIA's own
  driver isn't supported yet, and the box says so (`nvidia driver: not supported`)
- **graph** (the default): busy alone, filling the box. **mirror**: busy grows up, the
  clock (or power, on cards with a sensor) down. **engines**: a band per engine (render,
  compute, copy, video, enhance) with its own graph
- `14% 2.1 GHz` in the top edge, plus temperature and watts when the card's hwmon has them
  (Intel's integrated GPUs don't; `sensors = false` hides them); the busiest client while
  busy is 50% or more; the card's name from pci.ids (`model = true` in `[gpu.info]`)
- Samples once a second to start with: each sample reads every client's fdinfo, which costs
  the kernel a little per client
- **Detail** `more`: a column beside the graph with the clock against its highest
  (`0.9/2.5G`), the GPU memory in use (amdgpu's VRAM of its size; otherwise the clients'
  resident buffers from fdinfo, a buffer two clients share counted once), temperature and
  power (of the limit, `12/35 W`) when the card's hwmon has them, the limits holding the
  clock down (xe's throttle reasons, `pl1`), and a meter per engine (not in the engines view,
  which has them). Rows the card can't read are left out

### disk

```toml
detail = "simple"      # more, full
[disk]
io = true              # false: the meters alone
```

<!-- shots:systm-disk -->
![systm disk: detail levels](docs/shots/systm-disk.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| simple | `detail = "simple"` |
| line | `graph = "line"` |
| more | `detail = "more"` |
| full | `detail = "full"` |
<!-- /shots:systm-disk -->

- A **meter** per filesystem, one per device (btrfs subvolumes and bind mounts share
  theirs, named by the shortest mount point: `root`, `boot`, `home`), used as df counts it,
  colored along the gradient
- **I/O**: bytes read + written by the physical disks (`/proc/diskstats`; partitions, loop,
  zram and device-mapper devices left out so nothing counts twice) as a graph under the
  meters, scaled to its peak (at least 1 MB/s); `r 1.2 MB/s w 30 KB/s` in the top edge
- Samples once a second to start with
- **Detail** `more`: each meter row gets its device's read and write rates (a short row
  drops the meter first, then the rates), and the hottest disk's temperature goes in the top
  edge (NVMe drives' hwmon, or SATA drives with `drivetemp`). `full`: the I/O graph becomes
  one graph per physical disk, reads growing up and writes down from a center line, on the
  disk's own scale, its name at the left and its rates at the right. Each disk takes at least
  2 rows; when they don't all fit, the busiest show and `+2` under the last name counts the
  rest. With the I/O graph off, a row of rates per disk instead

### battery

```toml
[battery]
shows = "charge"       # watts
[battery.info]
adapter = false
health = false
```

<!-- shots:systm-battery -->
![systm battery: charge and watts](docs/shots/systm-battery.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| charge | `battery.shows = "charge"` |
| watts | `battery.shows = "watts"` |
| line | `graph = "line"`, `battery.shows = "charge"` |
| health | `battery.info.health = true` |
<!-- /shots:systm-battery -->

- **Charge** history (a sample a minute) or **watts** (every sample, auto-scaled) while
  charging or discharging; plugged in and full, one thin line of charge and `100% AC`
- `87% ↓ 12 W` in the top edge; time left (`2h 41m left`, `1h 5m to full`, or to the
  charge limit when the battery has one) in the bottom, from watts averaged over 30 s
- **Info** (off by default): the USB-C charger's rating (`adapter`), battery health and
  cycles (`health`)
- `no battery` on a desktop

### info

A fastfetch-style summary instead of a graph: a row per fact, an icon and a label at the
left and the value at the right.

```toml
[info]
live = false
icons = true
hide = ["host", "user"]
```

<!-- shots:systm-info -->
![systm info: facts, readings and hidden lines](docs/shots/systm-info.png)

A setting each column, a theme each row (rammi, dracula, synthwave).

| Column | Sets |
|---|---|
| facts | `info.live = false`, 46 x 10 cells |
| no icons | `info.icons = false`, 46 x 10 cells |
| hidden lines | `info.hide = ["shell", "pkgs", "user", "host"]`, 46 x 6 cells |
| live | `info.live = true`, 46 x 14 cells |
| live only | `info.live = true`, `info.hide = ["kernel", "uptime", "shell", "mem", "pkgs", "user", "host", "distro"]`, 46 x 6 cells |
<!-- /shots:systm-info -->

- **Facts**: kernel, uptime, login shell (the account's, not `$SHELL`), memory used, installed
  packages (pacman's database, else dpkg's; read once a minute), user, host name, and the
  distro (os-release's `PRETTY_NAME`). One that can't be read shows `–`
- **Live** (off by default): cpu load and temperature, gpu busy, net down and up (the
  default route's interface) and battery, their numbers in the accent color, so one small
  box can stand in for the graph boxes. Below the facts; beside them in the wide size, and in
  a custom size with the room. The gpu is read every 2 s at most (reading its clients costs
  more than the rest)
- Each line has its own toggle, facts and readings alike: its row in the settings (Kernel,
  Uptime, Shell, Memory, Packages, User, Host, Distro, then under Live CPU, GPU, Network and
  Battery), or its name in `hide`: `kernel`, `uptime`, `shell`, `mem`, `pkgs`, `user`, `host`,
  `distro`, `cpu`, `gpu`, `net`, `battery`
- **Icons** (on by default): Nerd Font glyphs before the labels; kitty and Ghostty draw them
  without a Nerd Font installed. Off for terminals without them
- The panel's height follows the lines shown, except in a custom size

## Use

```sh
cargo build --release
target/release/systm cpu            # in a terminal or pane
target/release/systm cpu --panel    # on the desktop, placed by the config
```

Requires Rust to build, with the shared [rammi](../rammi) and [rammi3d](../rammi3d) libraries
next to this repo; `--panel` needs kitty 0.40 or later. `--x`, `--y` and `--config` override
the config for one run; `systm --help` lists the options.

## Settings

Each box saves to `~/.config/systm/<box>.toml` (written on the first change). Besides the
settings under its section above:

| Key | Sets |
|---|---|
| `size` | the panel's size: `medium`, `large`, `wide`, or `custom`: the panel's own `width` and `height`, which draga then resizes too |
| `interval_ms` | the time between samples: 250 ms to 5 s in the settings, 100 to 10000 in the file. 500 where the file leaves it out; with no file yet, gpu and disk start at 1000 |
| `graph` | `filled` or `line` |
| `detail` | `simple`, `more` or `full` |
| `spike` in `[cpu]` and `[gpu]`, `top` in `[mem]` | the % from which the top process shows; 0 never |
| `temperature`, `pinned` in `[cpu]` | the temperature on or off; the % from which a core counts as pinned |
| `frame` | `on`, `off`, or `auto`: no box in tmux and zellij panes |

`[colors]`, `[panel]` (position, monitor, font size, tint and shaders) and `[host]` are as in
rammi's README. Theme colors, `frame` and the panel's look default to the shared
`~/.config/rammi/rammi.toml` ("Config files" there); a box's file keeps only what differs.

`≡` (or `s`, Tab) opens the box's own settings; a change applies at once and is saved.
`rammi settings` is the editor for every panel: the same rows, the theme and the look they
share, and adding, placing, starting and stopping panels. There a change shows on
the running panel at once and is kept by **Save**.

`--sample` runs it with made-up values and reads or fetches nothing: for screenshots and
demos.

## Keys and clicks

| Key | Does |
|---|---|
| `s`, Tab, or click `≡` | open or close the settings (Esc closes them too) |
| ↑ ↓, ← →, Enter | in the settings: pick a row, change it, act on it |
| `m` in a panel's settings, or hold `≡` | move the panel with draga (and resize it, in a custom size) |
| `q` | quit |

`≡` shows in the top edge while the pointer is near it.

## Where it runs

- **Any terminal**, at whatever size it gets: a kitty or Ghostty window or split, a
  tmux or zellij pane. In tmux, `set -g mouse on` for clicks (keys work without).
- **The desktop**, with `--panel` (kitty's `kitten panel`, Wayland layer-shell):
  preset sizes (medium, large, wide) or your own, a see-through inside, and moving with
  [draga](../draga) from settings or by holding `≡`.
  `✖` at the top right of the panel's settings (or `q`) closes it; `rammi-setup enable systm-cpu`
  (rammi's `tools/rammi-setup`) runs it at login, one per box.

## Status line

`systm <box> --status` prints the box in one line and exits, for a tmux or zjstatus status bar.

```
cpu 23% 54°                    long adds the load average
mem 57% 18.1/32 GB             long adds swap while in use
net ↓ 12 MB/s ↑ 0.4 MB/s       long adds the interface
gpu 14% 2.1 GHz                long adds temperature and watts
disk 44% 412G/930G             the root filesystem; long lists them all
bat 87% ↓ 12 W 2h 41m
Arch Linux up 5h 12m           info; long adds the kernel and memory
```

`--status=short` prints less and `--status=long` more; `--tmux` adds tmux color codes from
`[colors]`, and `--width N` drops to a shorter line to fit.

`cpu --status` and `net --status` give the average since the previous call (kept in
`$XDG_RUNTIME_DIR/systm/`), so a status bar shows the load or rate between its refreshes;
without a call in the last minute they measure for a moment instead.

## Requirements

Only for some readings; the rest works without them:

- `ip` (iproute2), for net's IPv4 address
- `iw`, for net's Wi-Fi network and signal (both run in the background, so a slow one never
  holds the panel up)
- the pci.ids database (`hwdata`), for the GPU's name

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in this work by you, as defined in the Apache-2.0 license, shall be dual licensed
as above, without any additional terms or conditions.
