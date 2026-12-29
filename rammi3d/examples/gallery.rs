//! rammi3d gallery: a few models in one frame, drawn alike. Where the terminal shows pictures
//! (kitty, Ghostty) they are a grid of spaced round dots like omr's album art, in one-colour
//! or odd palettes; elsewhere braille dots or half blocks. A rammi widget, so it runs in a
//! terminal, a pane, or as a desktop panel.
//!
//! Models:
//! - **earth**: a turning globe, ocean, land and ice per vertex.
//! - **terrain**: endless generated hills and seas, flown over, as a topographic map with
//!   contour lines.
//! - **moon**: a cratered sphere.
//! - **knot**: a (2,3) torus knot.
//! - **file**: your own Wavefront OBJ (`--file PATH`, or `file = "PATH"` in the config),
//!   turning, coloured by height. Positions and faces are read; normals, UVs and materials
//!   are ignored. Files over 250,000 triangles (or 64 MB) are refused so a 3D scan can't
//!   make every frame slow; `max_triangles = N` in the config raises the limit.
//!
//!   cargo run --release --example gallery                        # in this terminal
//!   cargo run --release --example gallery -- --model terrain     # start on a model
//!   cargo run --release --example gallery -- --file teapot.obj   # show your own model
//!   cargo run --release --example gallery -- --panel             # as a desktop panel
//!
//! Options: `--model`, `--file`, `--x`, `--y` (panel position, logical px) and `--config FILE`
//! (default `$XDG_CONFIG_HOME/rammi-gallery/config.toml`, written on the first change). Keys:
//! `m` / `M` next / previous model (or click the title), Space pauses, ← → turn by hand.
//!
//! The coastlines come from Natural Earth's 1:110m land polygons (public domain,
//! <https://www.naturalearthdata.com>), rasterised by `earth-land.py` into
//! `earth-land.txt`: 256×128, equirectangular, `.` ocean, `#` land, `*` ice.

use std::f32::consts::{PI, TAU};
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::Widget as _;
use serde::{Deserialize, Serialize};

use rammi::color::Rgb;
use rammi::colors::{Colors, Names, Resolved};
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::image::Swap;
use rammi::list::{Kind, Row};
use rammi::look::{self, Look, Palette};
use rammi::panel::{self, Panel, Place, Size};
use rammi::shell::{Click, Cx, Draw, Widget};
use rammi3d::mesh::{Mesh, V3};
use rammi3d::render::{self, Mode, View};

const APP: &str = "rammi-gallery";

const LAND: &str = include_str!("earth-land.txt");

/// Earth's vertex values, read by the palette: its first, middle and last stops.
const OCEAN: f32 = 0.0;
const GROUND: f32 = 0.5;
const ICE: f32 = 1.0;

/// Frame interval: 10 a second is smooth for a slow turn and keeps the CPU low.
const FRAME: Duration = Duration::from_millis(100);
/// Image ids, used in turn so frames don't blink.
const IMAGE_IDS: [u32; 2] = [31, 32];
/// Facing the Americas at the start (yaw is minus the longitude facing the viewer).
const START_YAW: f32 = 100.0 * PI / 180.0;

/// Terrain grid: columns across, rows deep.
const TERRAIN_COLS: usize = 72;
const TERRAIN_ROWS: usize = 100;
/// How far ahead the terrain reaches (z from -`TERRAIN_FAR` to 1); deeper than wide so it
/// fills a square box when seen from above at a slant.
const TERRAIN_FAR: f32 = 1.8;
/// Terrain heights at or below this are sea.
const SEA: f32 = 0.36;
/// Terrain palette steps between contour lines, of 100 across the height range.
const CONTOUR_STEP: usize = 6;
/// Kilometres per terrain row, for the distance flown.
const KM_PER_ROW: f32 = 0.25;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Model {
    #[default]
    Earth,
    Terrain,
    Moon,
    Knot,
    /// The user's OBJ file.
    File,
}

impl Model {
    /// The built-in models; `File` joins them when a file is loaded.
    const ALL: [Model; 4] = [Model::Earth, Model::Terrain, Model::Moon, Model::Knot];

    fn name(self) -> &'static str {
        match self {
            Model::Earth => "earth",
            Model::Terrain => "terrain",
            Model::Moon => "moon",
            Model::Knot => "knot",
            Model::File => "file",
        }
    }

    fn parse(s: &str) -> Option<Model> {
        Model::ALL.into_iter().find(|m| m.name() == s)
    }
}

/// Seconds per turn; the terrain flies at the matching pace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Speed {
    Slow,
    #[default]
    Normal,
    Fast,
}

impl Speed {
    const ALL: [Speed; 3] = [Speed::Slow, Speed::Normal, Speed::Fast];

    fn period(self) -> f32 {
        match self {
            Speed::Slow => 90.0,
            Speed::Normal => 40.0,
            Speed::Fast => 12.0,
        }
    }

    /// Terrain rows flown per second.
    fn rows_per_sec(self) -> f32 {
        match self {
            Speed::Slow => 1.5,
            Speed::Normal => 3.5,
            Speed::Fast => 9.0,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Speed::Slow => "slow",
            Speed::Normal => "normal",
            Speed::Fast => "fast",
        }
    }
}

/// The renderer's mode for a look.
fn mode(look: Look) -> Mode {
    match look {
        Look::Leds | Look::Pixels => Mode::Pixels,
        Look::Blocks => Mode::Blocks,
        Look::Dots => Mode::Picture,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    model: Model,
    speed: Speed,
    /// `look`, `palette`, `dots` (Resolution), `dot_size` and `pixel`.
    #[serde(flatten)]
    draw: look::Settings,
    /// An OBJ file to show as the `file` model.
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<PathBuf>,
    /// The most triangles the file may have (`rammi3d::mesh::MAX_TRIANGLES` by default): a
    /// guard against a huge scan making every frame slow.
    #[serde(skip_serializing_if = "is_max_triangles")]
    max_triangles: usize,
    #[serde(skip_serializing_if = "FrameMode::is_default")]
    frame: FrameMode,
    colors: Colors,
    panel: Panel,
    #[serde(skip_serializing_if = "HostConfig::is_default")]
    host: HostConfig,
}

fn is_max_triangles(n: &usize) -> bool {
    *n == rammi3d::mesh::MAX_TRIANGLES
}

impl Default for Config {
    fn default() -> Self {
        Config {
            model: Model::default(),
            speed: Speed::default(),
            draw: look::Settings::default(),
            file: None,
            max_triangles: rammi3d::mesh::MAX_TRIANGLES,
            frame: FrameMode::default(),
            colors: Colors::default(),
            panel: Panel {
                width: 300,
                height: 300,
                corner_radius: 9.0,
                ..Panel::default()
            },
            host: HostConfig::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Setting {
    Model,
    Speed,
    /// Look, Palette and the look's sizes.
    Look(look::Step),
}

/// Next model; the title is clickable.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NextModel;

// --- Noise ---------------------------------------------------------------------------

fn hash(x: i32, y: i32, z: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65535.0
}

/// Smooth value noise, 0..1.
fn noise(p: V3) -> f32 {
    let f = |v: f32| v - v.floor();
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (ix, iy, iz) = (
        p[0].floor() as i32,
        p[1].floor() as i32,
        p[2].floor() as i32,
    );
    let (fx, fy, fz) = (s(f(p[0])), s(f(p[1])), s(f(p[2])));
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let corner = |dx: i32, dy: i32, dz: i32| hash(ix + dx, iy + dy, iz + dz);
    let x00 = lerp(corner(0, 0, 0), corner(1, 0, 0), fx);
    let x10 = lerp(corner(0, 1, 0), corner(1, 1, 0), fx);
    let x01 = lerp(corner(0, 0, 1), corner(1, 0, 1), fx);
    let x11 = lerp(corner(0, 1, 1), corner(1, 1, 1), fx);
    lerp(lerp(x00, x10, fy), lerp(x01, x11, fy), fz)
}

/// Fractal noise: `octaves` layers, each twice as fine and half as strong; 0..1.
fn fbm(p: V3, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut total, mut q) = (0.0, 1.0, 0.0, p);
    for _ in 0..octaves {
        sum += amp * noise(q);
        total += amp;
        amp *= 0.5;
        q = [q[0] * 2.03, q[1] * 2.03, q[2] * 2.03];
    }
    sum / total
}

// --- Models --------------------------------------------------------------------------

/// A UV sphere, `lons`×`lats` cells, with `f(direction)` giving each vertex its radius and
/// value.
fn sphere(lons: usize, lats: usize, f: impl Fn(V3, usize, usize) -> (f32, f32)) -> Mesh {
    let mut verts = Vec::with_capacity((lons + 1) * (lats + 1));
    let mut vals = Vec::with_capacity(verts.capacity());
    for j in 0..=lats {
        let lat = PI / 2.0 - PI * j as f32 / lats as f32;
        for i in 0..=lons {
            let lon = -PI + TAU * i as f32 / lons as f32;
            let d = [lat.cos() * lon.sin(), lat.sin(), lat.cos() * lon.cos()];
            let (r, v) = f(d, i, j);
            verts.push([d[0] * r, d[1] * r, d[2] * r]);
            vals.push(v);
        }
    }
    let mut tris = Vec::with_capacity(2 * lons * lats);
    let at = |i: usize, j: usize| (j * (lons + 1) + i) as u32;
    for j in 0..lats {
        for i in 0..lons {
            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
            if j > 0 {
                tris.push([a, c, b]);
            }
            if j + 1 < lats {
                tris.push([b, c, d]);
            }
        }
    }
    Mesh {
        verts,
        tris,
        vals: Some(vals),
    }
}

/// The Earth: a vertex per mask cell corner, valued by the mask.
fn globe() -> Mesh {
    let rows: Vec<&[u8]> = LAND.lines().map(str::as_bytes).collect();
    let (mw, mh) = (rows[0].len(), rows.len());
    sphere(mw, mh, |_, i, j| {
        // The mask cell this corner starts (wrapping east, clamped at the south pole).
        let v = match rows[j.min(mh - 1)][i % mw] {
            b'#' => GROUND,
            b'*' => ICE,
            _ => OCEAN,
        };
        (1.0, v)
    })
}

/// The Moon: dark seas from broad noise, and craters (a bowl with a bright rim) pressed in.
fn moon() -> Mesh {
    // Crater centres and sizes, from the hash so they're the same every run.
    let craters: Vec<(V3, f32)> = (0..70)
        .map(|k| {
            let u = hash(k, 1, 7) * 2.0 - 1.0;
            let a = hash(k, 2, 7) * TAU;
            let r = (1.0 - u * u).sqrt();
            let size = 0.04 + 0.22 * hash(k, 3, 7).powi(3);
            ([r * a.cos(), u, r * a.sin()], size)
        })
        .collect();
    sphere(160, 80, |d, _, _| {
        let seas = fbm([d[0] * 1.6 + 5.0, d[1] * 1.6, d[2] * 1.6], 3);
        let mut v = 0.55 + 0.35 * (seas - 0.45).clamp(-0.4, 0.4) * 2.0;
        let mut height = 0.0;
        for (c, size) in &craters {
            let ang = (d[0] * c[0] + d[1] * c[1] + d[2] * c[2])
                .clamp(-1.0, 1.0)
                .acos();
            let x = ang / size;
            if x < 1.0 {
                height -= (1.0 - x * x) * size * 0.25;
                v -= (1.0 - x) * 0.25;
            } else if x < 1.35 {
                let rim = 1.0 - (x - 1.175).abs() / 0.175;
                height += rim * size * 0.08;
                v += rim * 0.3;
            }
        }
        v += (fbm([d[0] * 9.0, d[1] * 9.0, d[2] * 9.0], 2) - 0.5) * 0.15;
        (1.0 + height, v.clamp(0.25, 1.0))
    })
}

/// A (2,3) torus knot as a tube, valued by height so the palette runs bottom to top.
fn knot() -> Mesh {
    let (segs, sides) = (260usize, 14usize);
    let (p, q) = (2.0f32, 3.0f32);
    let curve = |t: f32| -> V3 {
        let r = 2.0 + (q * t).cos();
        [
            r * (p * t).cos() / 3.2,
            -(q * t).sin() / 3.2,
            r * (p * t).sin() / 3.2,
        ]
    };
    let tube = 0.12;
    let mut verts = Vec::with_capacity(segs * sides);
    for s in 0..segs {
        let t = TAU * s as f32 / segs as f32;
        let (a, b) = (curve(t), curve(t + 0.001));
        let tan = norm([b[0] - a[0], b[1] - a[1], b[2] - a[2]]);
        // A side vector: the curve's direction from the knot's centre, made square to it.
        let out = norm(a);
        let side = norm(cross(tan, out));
        let up = cross(side, tan);
        for k in 0..sides {
            let ang = TAU * k as f32 / sides as f32;
            let (sn, cs) = ang.sin_cos();
            verts.push([
                a[0] + tube * (cs * up[0] + sn * side[0]),
                a[1] + tube * (cs * up[1] + sn * side[1]),
                a[2] + tube * (cs * up[2] + sn * side[2]),
            ]);
        }
    }
    let at = |s: usize, k: usize| ((s % segs) * sides + k % sides) as u32;
    let mut tris = Vec::with_capacity(2 * segs * sides);
    for s in 0..segs {
        for k in 0..sides {
            // Counter-clockwise seen from outside the tube, for back-face culling.
            tris.push([at(s, k), at(s, k + 1), at(s + 1, k)]);
            tris.push([at(s + 1, k), at(s, k + 1), at(s + 1, k + 1)]);
        }
    }
    let (lo, hi) = verts
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v[1]), b.max(v[1])));
    let vals = verts
        .iter()
        .map(|v| 0.4 + 0.6 * (v[1] - lo) / (hi - lo))
        .collect();
    Mesh {
        verts,
        tris,
        vals: Some(vals),
    }
}

/// Terrain height at grid column `x`, world row `z` (rows count up as the flight goes on);
/// 0..1, sea below `SEA`.
fn terrain_height(x: f32, z: f32) -> f32 {
    let h = fbm([x * 0.04, z * 0.04, 3.7], 4);
    // Wider plains and sharper peaks than plain noise.
    let t = ((h - 0.28) / 0.5).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The terrain under the camera after flying `flown` rows: a grid over x in -1..1 and z in
/// -`TERRAIN_FAR`..1 whose rows slide toward the viewer, the far edge dropping away like a
/// horizon.
fn terrain(flown: f32) -> Mesh {
    let (cols, rows) = (TERRAIN_COLS, TERRAIN_ROWS);
    let whole = flown.floor();
    let frac = flown - whole;
    let (dx, dz) = (2.0 / cols as f32, (1.0 + TERRAIN_FAR) / rows as f32);
    let mut verts = Vec::with_capacity((cols + 1) * (rows + 1));
    let mut vals = Vec::with_capacity(verts.capacity());
    for j in 0..=rows {
        // Row 0 is the far edge; each row moves `frac` of a step toward the viewer.
        let z = -TERRAIN_FAR + (j as f32 + frac) * dz;
        let world = j as f32 - whole;
        for i in 0..=cols {
            let x = -1.0 + i as f32 * dx;
            let h = terrain_height(i as f32, world);
            let ground = (h.max(SEA) - SEA) / (1.0 - SEA);
            let far = (1.0 - z) / (1.0 + TERRAIN_FAR);
            let y = ground * 0.4 - 0.2 - 0.3 * far * far;
            verts.push([x, y, z]);
            // Seas on the first two stops, land from the middle up to the peaks.
            vals.push(if h <= SEA {
                0.3 * h / SEA
            } else {
                0.42 + 0.58 * ground
            });
        }
    }
    let at = |i: usize, j: usize| (j * (cols + 1) + i) as u32;
    let mut tris = Vec::with_capacity(2 * cols * rows);
    for j in 0..rows {
        for i in 0..cols {
            tris.push([at(i, j), at(i, j + 1), at(i + 1, j)]);
            tris.push([at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)]);
        }
    }
    Mesh {
        verts,
        tris,
        vals: Some(vals),
    }
}

/// A topographic gradient from the palette: 100 steps, seas dimmed, land lit, with (if
/// `lines`) a dark contour line every `CONTOUR_STEP` steps above the sea.
fn topographic(stops: &[Rgb], lines: bool) -> Vec<Rgb> {
    let dim = |(r, g, b): Rgb, by: f32| {
        let d = |v: u8| (v as f32 * by) as u8;
        (d(r), d(g), d(b))
    };
    (0..=100)
        .map(|k| {
            let f = k as f64 / 100.0;
            let c = rammi::color::gradient_at(stops, f);
            if f < 0.42 {
                dim(c, 0.4)
            } else if lines && k % CONTOUR_STEP == 0 {
                dim(c, 0.35)
            } else {
                c
            }
        })
        .collect()
}

fn norm(a: V3) -> V3 {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-9);
    [a[0] / l, a[1] / l, a[2] / l]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `Mesh` isn't `Clone`; the knot is small enough to copy each frame.
fn copy(m: &Mesh) -> Mesh {
    Mesh {
        verts: m.verts.clone(),
        tris: m.tris.clone(),
        vals: m.vals.clone(),
    }
}

/// "75°W": the longitude facing the viewer at `yaw`.
fn facing(yaw: f32) -> String {
    let lon = (-yaw.to_degrees() + 180.0).rem_euclid(360.0) - 180.0;
    let deg = lon.abs().round() as i32;
    match deg {
        0 | 180 => format!("{deg}°"),
        _ if lon < 0.0 => format!("{deg}°W"),
        _ => format!("{deg}°E"),
    }
}

/// A model from the user's OBJ file.
struct UserModel {
    /// The file's name without its extension, for the title.
    name: String,
    mesh: Mesh,
}

/// Reads an OBJ file as a model: centred, sized to the unit sphere, and coloured by height
/// (low on the palette's dark end, high on its bright end), since a plain OBJ has no values.
fn load_model(path: &Path, max_triangles: usize) -> Result<UserModel, String> {
    let mut mesh = rammi3d::mesh::load(path, max_triangles)?;
    mesh.vals = Some(
        mesh.verts
            .iter()
            .map(|v| 0.45 + 0.55 * (v[1] + 1.0) / 2.0)
            .collect(),
    );
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    Ok(UserModel { name, mesh })
}

// --- The widget ----------------------------------------------------------------------

struct Gallery {
    config: Config,
    earth: Mesh,
    moon: Mesh,
    knot: Mesh,
    /// The user's model, if a file was given.
    user: Option<UserModel>,
    /// Turn of the turning models.
    yaw: f32,
    /// Terrain rows flown.
    flown: f32,
    /// Seconds run (not paused), for the terrain's gentle sway.
    time: f32,
    paused: bool,
    last: Instant,
    next: Instant,
    /// Set while drawing: where the model goes as a picture.
    picture_area: Option<Rect>,
    picture: Swap,
}

impl Gallery {
    fn new(config: Config) -> Gallery {
        let now = Instant::now();
        Gallery {
            config,
            earth: globe(),
            moon: moon(),
            knot: knot(),
            user: None,
            yaw: START_YAW,
            flown: 0.0,
            time: 0.0,
            paused: false,
            last: now,
            next: now + FRAME,
            picture_area: None,
            picture: Swap::new(IMAGE_IDS[0], IMAGE_IDS[1]),
        }
    }

    /// The models to step through: the built-in ones, then the user's file if loaded.
    fn models(&self) -> Vec<Model> {
        let mut all = Model::ALL.to_vec();
        if self.user.is_some() {
            all.push(Model::File);
        }
        all
    }

    /// The model showing: `File` only while a file is loaded.
    fn model(&self) -> Model {
        match self.config.model {
            Model::File if self.user.is_none() => Model::default(),
            m => m,
        }
    }

    /// The model's name for the title: the file's name for the user's model.
    fn title(&self) -> &str {
        match (self.model(), &self.user) {
            (Model::File, Some(u)) => &u.name,
            (m, _) => m.name(),
        }
    }

    /// The model's mesh and view for this frame, drawn in `look`.
    fn scene(&self, look: Look) -> (Mesh, View) {
        let view = |yaw: f32, pitch: f32, zoom: f32| View {
            yaw,
            pitch,
            zoom,
            mode: mode(look),
            ortho: false,
            fit: None,
            // Every model is closed and wound outward, or (the terrain) seen from above.
            cull: true,
        };
        match self.model() {
            Model::File => {
                let mesh = self.user.as_ref().map(|u| &u.mesh).unwrap_or(&self.knot);
                // A file's faces may be wound either way, or the mesh open: draw both sides.
                let v = View {
                    cull: false,
                    ..view(self.yaw, 0.35, 1.15)
                };
                (copy(mesh), v)
            }
            Model::Earth => (copy(&self.earth), view(self.yaw, 0.35, 1.15)),
            Model::Moon => (copy(&self.moon), view(self.yaw, 0.2, 1.15)),
            Model::Knot => (copy(&self.knot), view(self.yaw, 0.55, 1.1)),
            Model::Terrain => {
                let sway = 0.18 * (self.time * 0.09).sin();
                (terrain(self.flown), view(sway, 0.75, 1.55))
            }
        }
    }

    /// The widget's colours with the palette as the gradient the renderer reads.
    fn colors(&self, base: &Resolved) -> Resolved {
        let stops = self.config.draw.palette.stops(base);
        Resolved {
            gradient: match self.model() {
                // Contour lines are finer than the LED dots; there they only add noise.
                Model::Terrain if self.config.draw.look == Look::Leds => topographic(&stops, false),
                Model::Terrain => topographic(&stops, true),
                _ => stops,
            },
            ..base.clone()
        }
    }

    /// The text under the model.
    fn caption(&self) -> String {
        match self.model() {
            Model::Earth | Model::Moon => facing(self.yaw),
            Model::Terrain => format!("{:.1} km", self.flown * KM_PER_ROW),
            Model::Knot => "(2,3) torus knot".into(),
            Model::File => {
                let n = self.user.as_ref().map_or(0, |u| u.mesh.tris.len());
                format!("{n} triangles")
            }
        }
    }

    /// RGBA for the picture over `cells` (each `cell` px), in the look's grid
    /// (`look::Settings::screen`), for kitty to stretch. Returns (w, h, rgba).
    fn picture_pixels(&self, cells: (u16, u16), cell: (i64, i64)) -> (usize, usize, Vec<u8>) {
        let px = (
            cells.0 as usize * cell.0 as usize,
            cells.1 as usize * cell.1 as usize,
        );
        let c = self.colors(&self.config.colors.resolve());
        let (mesh, view) = self.scene(self.config.draw.look);
        let l = self.config.draw.screen(px);
        let rgb = render::image(&mesh, &view, &c, l.cols, l.rows);
        (l.w, l.h, self.config.draw.rgba(&l, &rgb))
    }

    fn step_model(&mut self, dir: i8) {
        self.config.model = cycle(&self.models(), self.model(), dir);
    }
}

fn cycle<T: Copy + PartialEq>(all: &[T], now: T, dir: i8) -> T {
    let i = all.iter().position(|&v| v == now).unwrap_or(0) as i8;
    all[(i + dir.signum()).rem_euclid(all.len() as i8) as usize]
}

impl Widget for Gallery {
    type Msg = ();
    type Action = NextModel;
    type Setting = Setting;

    const NAMES: Names = Names {
        accent: Some("Accent"),
        alarm: None,
        gradient: Some("Gradient"),
    };

    fn colors(&self) -> &Colors {
        &self.config.colors
    }

    fn colors_mut(&mut self) -> &mut Colors {
        &mut self.config.colors
    }

    fn frame(&self) -> FrameMode {
        self.config.frame
    }

    fn frame_mut(&mut self) -> &mut FrameMode {
        &mut self.config.frame
    }

    fn panel(&self) -> &Panel {
        &self.config.panel
    }

    fn panel_mut(&mut self) -> &mut Panel {
        &mut self.config.panel
    }

    fn host_config(&self) -> HostConfig {
        self.config.host
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        rammi::config::save(path, &self.config)
    }

    fn handle(&mut self, _: (), _: &mut Cx) {}

    fn draw(&mut self, buf: &mut Buffer, area: Rect, d: &mut Draw<'_, NextModel>) {
        let s = d.styles;
        // A long file name is cut to leave room for the frame's corners and menu.
        let room = (area.width as usize).saturating_sub(8).max(4);
        let name: String = self.title().chars().take(room).collect();
        let width = name.chars().count() as u16;
        s.frame()
            .title_top(s.title(name))
            .title_bottom(Line::from_iter(s.bottom(self.caption(), s.plain)).centered())
            .render(area, buf);
        // "╭─┐name┌": the name and its brackets.
        d.hit(Rect::new(area.x + 2, area.y, width + 2, 1), NextModel);
        let inside = Rect {
            x: area.x + 1,
            y: area.y + 1,
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(2),
        };
        let mut look = self.config.draw.look;
        self.picture_area = None;
        if look.is_picture() {
            if d.cx.host.caps.graphics {
                // Sent as a picture after the draw.
                self.picture_area = Some(inside);
                return;
            }
            look = look.in_text();
        }
        let c = self.colors(d.colors);
        let (mesh, view) = self.scene(look);
        let (w, h) = look::text_grid(look, inside);
        look::draw_text(look, &render::image(&mesh, &view, &c, w, h), buf, inside);
    }

    fn drawn(&mut self, main: bool, cx: &mut Cx) {
        let Some(area) = self.picture_area.filter(|_| main) else {
            cx.escape(&self.picture.hide());
            return;
        };
        let cells = (area.width, area.height);
        let (w, h, rgba) = self.picture_pixels(cells, (cx.grid.cw, cx.grid.ch));
        // Sent small; kitty stretches it over the cells.
        cx.escape(&self.picture.show_in((area.x, area.y), cells, w, h, &rgba));
    }

    fn clear(&self) -> String {
        self.picture.clear()
    }

    fn act(&mut self, _: NextModel, _: Click, cx: &mut Cx) {
        self.step_model(1);
        cx.save();
    }

    fn key(&mut self, key: KeyEvent, cx: &mut Cx) {
        let step = 10f32.to_radians();
        match key.code {
            KeyCode::Char(' ') => self.paused = !self.paused,
            KeyCode::Left => self.yaw -= step,
            KeyCode::Right => self.yaw += step,
            KeyCode::Char('m') => {
                self.step_model(1);
                cx.save();
            }
            KeyCode::Char('M') => {
                self.step_model(-1);
                cx.save();
            }
            _ => {}
        }
    }

    fn wake(&self) -> Option<Instant> {
        Some(self.next)
    }

    fn tick(&mut self, _: &mut Cx) {
        let now = Instant::now();
        if !self.paused {
            let dt = now.duration_since(self.last).as_secs_f32();
            let speed = self.config.speed;
            self.yaw = (self.yaw + dt * TAU / speed.period()) % TAU;
            self.flown += dt * speed.rows_per_sec();
            self.time += dt;
        }
        self.last = now;
        while self.next <= now {
            self.next += FRAME;
        }
    }

    fn settings(&self, _panel: bool) -> Vec<Setting> {
        let mut out = vec![Setting::Model, Setting::Speed];
        out.extend(self.config.draw.steps().into_iter().map(Setting::Look));
        out
    }

    fn row(&self, s: Setting) -> Row {
        let (label, value) = match s {
            Setting::Model => ("Model", self.title().to_string()),
            Setting::Speed => ("Speed", self.config.speed.name().to_string()),
            Setting::Look(s) => return self.config.draw.row(s),
        };
        Row {
            label: label.into(),
            indent: false,
            child: false,
            kind: Kind::Value(value),
        }
    }

    fn change(&mut self, s: Setting, dir: i8, _: &mut Cx) {
        if s == Setting::Model {
            self.step_model(dir);
            return;
        }
        let c = &mut self.config;
        match s {
            Setting::Model => {}
            Setting::Speed => c.speed = cycle(&Speed::ALL, c.speed, dir),
            Setting::Look(s) => c.draw.change(s, dir, &Look::ALL, &Palette::RAMPS),
        }
    }
}

// --- Running -------------------------------------------------------------------------

struct Args {
    panel: bool,
    in_panel: bool,
    model: Option<Model>,
    file: Option<PathBuf>,
    x: Option<i32>,
    y: Option<i32>,
    config: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        panel: false,
        in_panel: false,
        model: None,
        file: None,
        x: None,
        y: None,
        config: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--panel" => a.panel = true,
            "--in-panel" => a.in_panel = true,
            "--model" => {
                let m = value("--model")?;
                let names: Vec<&str> = Model::ALL.iter().map(|m| m.name()).collect();
                a.model = Some(
                    Model::parse(&m)
                        .ok_or(format!("--model: no model {m} (try {})", names.join(", ")))?,
                );
            }
            "--file" => {
                let f = PathBuf::from(value("--file")?);
                // Absolute, so the saved config and the panel's copy of the args still find it.
                a.file = Some(
                    std::fs::canonicalize(&f)
                        .map_err(|e| format!("--file {}: {e}", f.display()))?,
                );
            }
            "--x" => a.x = Some(value("--x")?.parse().map_err(|e| format!("--x: {e}"))?),
            "--y" => a.y = Some(value("--y")?.parse().map_err(|e| format!("--y: {e}"))?),
            "--config" => a.config = Some(PathBuf::from(value("--config")?)),
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(a)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{APP}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let path = args
        .config
        .clone()
        .unwrap_or_else(|| rammi::config::default_path(APP));
    let mut config: Config = match rammi::config::load(&path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{APP}: {e}");
            return ExitCode::FAILURE;
        }
    };
    config.colors.normalize();
    if let Some(m) = args.model {
        config.model = m;
    }
    if let Some(f) = &args.file {
        config.file = Some(f.clone());
        if args.model.is_none() {
            config.model = Model::File;
        }
    }
    // Checked before a panel starts, so a bad file is reported here and not in a panel.
    let user = match config
        .file
        .as_deref()
        .map(|f| load_model(f, config.max_triangles))
        .transpose()
    {
        Ok(u) => u,
        Err(e) => {
            eprintln!("{APP}: {e}");
            return ExitCode::FAILURE;
        }
    };
    if args.panel {
        config.panel.wait_for_screen();
    } else if args.in_panel {
        config.panel.pick_screen(&rammi::screens::connected());
    }
    let pos = (
        args.x.unwrap_or(config.panel.x),
        args.y.unwrap_or(config.panel.y),
    );
    let (width, height) = (config.panel.width, config.panel.height);

    if args.panel {
        let mut p = config.panel.clone();
        (p.x, p.y) = pos;
        let mut pass = vec!["--config".to_string(), path.display().to_string()];
        if let Some(m) = args.model {
            pass.extend(["--model".into(), m.name().into()]);
        }
        if let Some(f) = &args.file {
            pass.extend(["--file".into(), f.display().to_string()]);
        }
        if let Some(x) = args.x {
            pass.extend(["--x".into(), x.to_string()]);
        }
        if let Some(y) = args.y {
            pass.extend(["--y".into(), y.to_string()]);
        }
        let err = panel::exec(&p, APP, Size::Px(width, height), &pass);
        eprintln!("{APP}: can't start `kitten panel` ({err}); --panel needs kitty");
        return ExitCode::FAILURE;
    }
    if !io::stdin().is_terminal() {
        eprintln!("{APP}: run it in a terminal, or with --panel");
        return ExitCode::FAILURE;
    }
    let at = args.in_panel.then_some(Place {
        x: pos.0,
        y: pos.1,
        width,
        height,
    });
    let mut gallery = Gallery::new(config);
    gallery.user = user;
    match rammi::shell::run(gallery, path, at) {
        Ok(ended) => ended.code(),
        Err(e) => {
            eprintln!("{APP}: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(d: &rammi::dots::Dots) -> usize {
        (0..d.h)
            .flat_map(|y| (0..d.w).map(move |x| (x, y)))
            .filter(|&(x, y)| d.get(x, y).is_some())
            .count()
    }

    #[test]
    fn the_mask_is_256_by_128_of_ocean_land_and_ice() {
        let rows: Vec<&str> = LAND.lines().collect();
        assert_eq!(rows.len(), 128);
        assert!(
            rows.iter()
                .all(|r| r.len() == 256 && r.bytes().all(|b| b".#*".contains(&b)))
        );
        // Antarctica along the bottom, open Pacific at 0°, 160°W.
        assert!(rows[127].bytes().all(|b| b == b'*'));
        assert_eq!(rows[64].as_bytes()[14], b'.');
    }

    #[test]
    fn the_globe_is_a_closed_sphere_with_land() {
        let m = globe();
        assert_eq!(m.verts.len(), 257 * 129);
        assert_eq!(m.tris.len(), 2 * 256 * 128 - 2 * 256);
        let vals = m.vals.as_ref().unwrap();
        let land = vals.iter().filter(|&&v| v == GROUND).count() as f32 / vals.len() as f32;
        assert!((0.15..0.35).contains(&land), "land share {land}");
    }

    #[test]
    fn facing_names_the_longitude_toward_the_viewer() {
        assert_eq!(facing(START_YAW), "100°W");
        assert_eq!(facing(0.0), "0°");
        assert_eq!(facing(-90f32.to_radians()), "90°E");
        assert_eq!(facing(PI), "180°");
    }

    #[test]
    fn culling_back_faces_changes_nothing_visible() {
        let mut g = Gallery::new(Config::default());
        for model in Model::ALL {
            g.config.model = model;
            let c = g.colors(&Colors::default().resolve());
            for yaw in [0.0, 2.5] {
                g.yaw = yaw;
                g.time = yaw * 10.0;
                let (mesh, view) = g.scene(Look::Pixels);
                assert!(view.cull);
                let all = View {
                    cull: false,
                    ..view
                };
                assert_eq!(
                    render::image(&mesh, &view, &c, 120, 120),
                    render::image(&mesh, &all, &c, 120, 120),
                    "{model:?} yaw {yaw}"
                );
            }
        }
    }

    #[test]
    fn every_model_draws_in_every_look() {
        let mut g = Gallery::new(Config::default());
        for model in Model::ALL {
            g.config.model = model;
            let c = g.colors(&Colors::default().resolve());
            for look in Look::ALL {
                let (mesh, view) = g.scene(look);
                let d = render::render(&mesh, &view, &c, 80, 80);
                assert!(lit(&d) > 300, "{model:?} {look:?}: {}", lit(&d));
            }
        }
    }

    #[test]
    fn earth_facing_the_americas_is_land_in_the_middle() {
        let g = Gallery::new(Config::default());
        let c = g.colors(&Colors::default().resolve());
        let (mesh, view) = g.scene(Look::Leds);
        let (r, g, b) = render::image(&mesh, &view, &c, 81, 81)[40 * 81 + 40].unwrap();
        assert!(r > 100 && r > g && g > b, "amber land: {:?}", (r, g, b));
    }

    #[test]
    fn terrain_flies_on_without_a_jump_when_rows_wrap() {
        let before = terrain(6.999);
        let after = terrain(7.0);
        // Row j a hair before the wrap sits where row j + 1 sits after it.
        let cols = TERRAIN_COLS + 1;
        for j in 0..TERRAIN_ROWS {
            for i in 0..cols {
                let a = before.verts[j * cols + i];
                let b = after.verts[(j + 1) * cols + i];
                for k in 0..3 {
                    assert!((a[k] - b[k]).abs() < 0.01, "row {j} col {i}: {a:?} {b:?}");
                }
            }
        }
        let vals = before.vals.unwrap();
        let sea = vals.iter().filter(|&&v| v < 0.42).count() as f32 / vals.len() as f32;
        assert!((0.05..0.7).contains(&sea), "some sea, some land: {sea}");
    }

    #[test]
    fn topographic_lines_are_dark_on_lit_land() {
        let stops = Palette::Amber.stops(&Colors::default().resolve());
        let t = topographic(&stops, true);
        assert_eq!(
            topographic(&stops, false)[60],
            rammi::color::gradient_at(&stops, 0.6)
        );
        assert_eq!(t.len(), 101);
        let line = t[60];
        let fill = t[61];
        assert!(line.0 < fill.0 && line.1 < fill.1, "{line:?} on {fill:?}");
        assert_eq!(t[61], rammi::color::gradient_at(&stops, 0.61));
        assert!(
            t[10].0 < rammi::color::gradient_at(&stops, 0.1).0,
            "seas dimmed"
        );
    }

    #[test]
    fn knot_and_moon_are_closed_and_sized() {
        for m in [knot(), moon()] {
            let r = m
                .verts
                .iter()
                .map(|v| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt())
                .fold(0.0, f32::max);
            assert!((0.8..1.1).contains(&r), "fits the unit sphere: {r}");
            let n = m.verts.len() as u32;
            assert!(m.tris.iter().all(|t| t.iter().all(|&v| v < n)));
        }
    }

    #[test]
    fn leds_are_spaced_dots_sent_small_for_kitty_to_stretch() {
        let mut g = Gallery::new(Config::default());
        g.config.draw.dots = 48;
        // 30×15 cells of 10×20 px: 300×300 px on screen.
        let (w, h, rgba) = g.picture_pixels((30, 15), (10, 20));
        assert_eq!(
            (w, h),
            (288, 288),
            "48 dots × 6 px, smaller than the screen"
        );
        let alpha = |x: usize, y: usize| rgba[4 * (y * w + x) + 3];
        // Dots 6 px apart: the middle one's centre lit, the corner between dots empty.
        assert_eq!(alpha(147, 147), 255);
        assert_eq!(alpha(144, 144), 0, "a gap between dots");
        let tiny = g.picture_pixels((10, 5), (10, 20));
        assert_eq!((tiny.0, tiny.1), (100, 100), "never bigger than the screen");
        let fine = Gallery::new(Config::default()).picture_pixels((30, 15), (10, 20));
        assert_eq!(
            (fine.0, fine.1),
            (300, 300),
            "96 dots × 6 px is more than the screen"
        );
    }

    /// An OBJ file in a fresh temp folder: an open box (no lid) with quads.
    fn obj_file(name: &str, text: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rammi-gallery-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    const OPEN_BOX: &str = "v 0 0 0\nv 4 0 0\nv 4 4 0\nv 0 4 0\nv 0 0 4\nv 4 0 4\nv 4 4 4\nv 0 4 4\n\
        f 1 2 3 4\nf 5 8 7 6\nf 1 5 6 2\nf 2 6 7 3\nf 4 3 7 8\n";

    #[test]
    fn a_file_loads_as_its_own_model_coloured_by_height() {
        let path = obj_file("open-box.obj", OPEN_BOX);
        let user = load_model(&path, rammi3d::mesh::MAX_TRIANGLES).unwrap();
        assert_eq!(user.name, "open-box");
        assert_eq!(user.mesh.tris.len(), 10, "quads become two triangles each");
        let vals = user.mesh.vals.as_ref().unwrap();
        let lo = vals.iter().cloned().fold(1.0, f32::min);
        let hi = vals.iter().cloned().fold(0.0, f32::max);
        assert!(lo >= 0.45 && hi <= 1.0 && hi - lo > 0.3, "{lo}..{hi}");

        let mut g = Gallery::new(Config::default());
        g.user = Some(user);
        assert_eq!(g.models().last(), Some(&Model::File));
        g.config.model = Model::Knot;
        g.step_model(1);
        assert_eq!(g.model(), Model::File);
        assert_eq!(g.title(), "open-box");
        assert_eq!(g.caption(), "10 triangles");
        let (mesh, view) = g.scene(Look::Pixels);
        assert!(!view.cull, "a file may be open or wound either way");
        assert_eq!(mesh.tris.len(), 10);
        let c = g.colors(&Colors::default().resolve());
        for look in Look::ALL {
            let (mesh, view) = g.scene(look);
            let d = render::render(&mesh, &view, &c, 80, 80);
            assert!(lit(&d) > 200, "{look:?}: {}", lit(&d));
        }
        g.step_model(1);
        assert_eq!(g.model(), Model::Earth, "round to the first again");
    }

    #[test]
    fn without_its_file_the_file_model_falls_back() {
        let mut g = Gallery::new(Config::default());
        g.config.model = Model::File;
        assert_eq!(g.model(), Model::Earth);
        assert_eq!(g.title(), "earth");
        assert!(!g.models().contains(&Model::File));
        g.step_model(-1);
        assert_eq!(g.model(), Model::Knot);
    }

    #[test]
    fn bad_files_say_why() {
        let missing = load_model(
            Path::new("/nonexistent/teapot.obj"),
            rammi3d::mesh::MAX_TRIANGLES,
        )
        .err()
        .unwrap();
        assert!(missing.contains("teapot.obj"), "{missing}");
        let empty = load_model(
            &obj_file("points.obj", "v 0 0 0\nv 1 0 0\n"),
            rammi3d::mesh::MAX_TRIANGLES,
        )
        .err()
        .unwrap();
        assert!(empty.contains("no faces"), "{empty}");
    }

    #[test]
    fn the_text_looks_draw_as_rammi3d_drew_them() {
        let mut g = Gallery::new(Config::default());
        g.config.model = Model::Earth;
        let c = g.colors(&Colors::default().resolve());
        let area = Rect::new(0, 0, 30, 12);
        let (w, h) = (area.width as usize, area.height as usize);
        for look in [Look::Dots, Look::Blocks] {
            let (mesh, view) = g.scene(look);
            let mut before = Buffer::empty(area);
            if look == Look::Blocks {
                render::draw_blocks(
                    &render::image(&mesh, &view, &c, w, 2 * h),
                    &mut before,
                    area,
                );
            } else {
                render::render(&mesh, &view, &c, 2 * w, 4 * h).draw(&mut before, area);
            }
            let mut now = Buffer::empty(area);
            let (gw, gh) = look::text_grid(look, area);
            look::draw_text(
                look,
                &render::image(&mesh, &view, &c, gw, gh),
                &mut now,
                area,
            );
            assert_eq!(before, now, "{look:?}");
        }
    }

    #[test]
    fn the_look_rows_and_keys_stay_as_they_were() {
        let mut g = Gallery::new(Config::default());
        let labels = |g: &Gallery| -> Vec<(String, Kind)> {
            g.settings(true)
                .into_iter()
                .map(|s| {
                    let r = g.row(s);
                    (r.label, r.kind)
                })
                .collect()
        };
        let v = |s: &str| Kind::Value(s.into());
        assert_eq!(
            labels(&g),
            [
                ("Model".into(), v("earth")),
                ("Speed".into(), v("normal")),
                ("Look".into(), v("leds")),
                ("Palette".into(), v("amber")),
                ("Resolution".into(), v("96 across")),
                ("Dot size".into(), v("78%")),
            ]
        );
        let grid = rammi::term::Grid {
            cols: 40,
            rows: 20,
            cw: 10,
            ch: 20,
        };
        let mut cx = Cx::new(rammi::host::Host::plain(), grid, None);
        for _ in 0..5 {
            g.change(Setting::Look(look::Step::Palette), 1, &mut cx);
        }
        assert_eq!(
            g.config.draw.palette,
            Palette::Amber,
            "five palettes, no original"
        );
        g.change(Setting::Look(look::Step::Look), -1, &mut cx);
        assert_eq!(g.config.draw.look, Look::Blocks, "all four looks");

        let dir = std::env::temp_dir().join(format!("rammi-gallery-keys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(
            &path,
            "model = \"moon\"\nlook = \"pixels\"\npalette = \"infrared\"\ndots = 48\n\
             dot_size = 65\npixel = 3\n",
        )
        .unwrap();
        let c: Config = rammi::config::load(&path).unwrap();
        assert_eq!(c.model, Model::Moon);
        assert_eq!(
            c.draw,
            look::Settings {
                look: Look::Pixels,
                palette: Palette::Infrared,
                dots: 48,
                dot_size: 65,
                pixel: 3,
            }
        );
        let out = dir.join("saved.toml");
        rammi::config::save(&out, &c).unwrap();
        let text = format!("\n{}", std::fs::read_to_string(&out).unwrap());
        let top = &text[..text.find("\n[").unwrap_or(text.len())];
        for key in [
            "look = ",
            "palette = ",
            "dots = ",
            "dot_size = ",
            "pixel = ",
        ] {
            assert!(
                top.contains(&format!("\n{key}")),
                "{key} at the top: {text}"
            );
        }
    }

    #[test]
    fn models_step_round_and_parse() {
        let mut g = Gallery::new(Config::default());
        g.step_model(-1);
        assert_eq!(g.config.model, Model::Knot);
        g.step_model(1);
        assert_eq!(g.config.model, Model::Earth);
        assert_eq!(Model::parse("terrain"), Some(Model::Terrain));
        assert_eq!(Model::parse("mars"), None);
    }
}
