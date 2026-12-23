# rammi3d

3D for the [rammi](../rammi) desktop panels, drawn into terminal cells.

- **Meshes:** OBJ files or built in code, with optional per-vertex values (e.g. load) for colouring.
  `mesh::load(path, max_triangles)` refuses files over 64 MB or `max_triangles`
  (`mesh::MAX_TRIANGLES`, 250,000 by default), so a 3D scan can't make every frame slow.
- **Camera:** turntable angles, perspective or orthographic, optionally fitted to a box so a
  model stays framed at every angle.
- **Renderer:** a small software rasteriser with a depth buffer and Lambert shading, split
  over the CPU's cores with `rammi::par` (bands of rows, each with its own part of the depth
  buffer; rammi.toml's `threads` sets how many, half the cores by default).
- **Output modes:**
  - braille dots (`rammi::dots`): dither, dither colour, solid, wire, and picture (album-art style dithering);
  - half blocks: two full-colour pixels per cell;
  - pixels: an RGBA image for kitty's graphics protocol (`rammi::image`), at any fraction of
    the window's resolution. When animating, alternate two image ids and delete the old one
    after placing the new, or kitty blinks between frames.
- **Ribbons (`wave`):** rows of values (one lane each, e.g. per CPU core, oldest to newest)
  as a plane of ribbons or lines.
- **Preview (`preview`):** a drawn buffer as a PPM picture, to look at frames without a terminal.
- **Camera maths (`camera`):** `CameraParams` (yaw, pitch, FOV, zoom, a nudge, a pan toward a
  focus point) as plain data, and `Camera::framed(params, points, w, h)`: framed on any set of
  points, `at` (world to screen, with 1 / depth) and `ground_at` (screen to the ground plane,
  for picking and drag pivots). No settings or input: a panel's preset or an interactive
  viewport fills the params each frame.
- **Canvas (`canvas`):** a colour grid with a depth buffer for wireframes over filled faces:
  faces first, then lines only where nothing is in front (or dimmed by a share), then screen
  overlays; lines are clipped to the grid; `reset` reuses the buffers. `finish` gives the
  `Option<Rgb>` grid every `rammi::look` draws. From the mapview mockup, which uses both.

The `dots3d` mockup (`../dev/mockups/dots3d`) is the demo: models on a turntable, and a per-core
CPU wave (`dots3d --wave [--demo]`).

## Gallery

<!-- shots:rammi3d -->
![rammi3d gallery: models and looks](docs/shots/rammi3d.png)

A setting each column, the rammi theme.

| Column | Sets |
|---|---|
| earth | `rammi3d --model earth` |
| terrain | `rammi3d --model terrain` |
| moon | `rammi3d --model moon` |
| knot | `rammi3d --model knot` |
| phosphor | `rammi3d --model earth`, `palette = "phosphor"` |
| pixels | `rammi3d --model knot`, `look = "pixels"` |
<!-- /shots:rammi3d -->

`examples/gallery.rs` is a rammi panel (in a terminal, a pane or on the desktop) showing one of
several models: a spinning Earth (ocean, land and ice per vertex; coastlines from Natural
Earth, public domain), a flight over generated topographic terrain, a cratered moon, a
torus knot, or your own Wavefront OBJ (`--file model.obj`, or `file = "…"` in its config),
coloured by height (`max_triangles = N` in its config raises the limit). Where the terminal shows pictures it draws them as spaced round dots like omr's
album art (`leds`) or plain `pixels`, else braille `dots` or half `blocks`; palettes amber,
phosphor, mono, infrared, or the panel's own gradient. Click the title or press `m` for the
next model, space to pause, arrows to turn.
`cargo run --release --example gallery -- [--model earth|terrain|moon|knot] [--file model.obj] [--panel]`.

## License

MIT OR Apache-2.0.
