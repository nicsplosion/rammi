//! The eight views, each built as a `Soup` from the scene's data. Model space: the floor is
//! at `BASE`, x and z span about -1..1 (the camera stretches x by `width`), full load
//! stands `peak` above the floor.

use std::f32::consts::{PI, TAU};

use rammi3d::mesh::V3;
use serde::{Deserialize, Serialize};

use super::data::Snaps;
use super::geom::{BASE, BarLook, Soup, bar, brackets, cell, floor, grid, line, shrink};

/// The 3D form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    /// A plane, one vertex per core raised by its load.
    #[default]
    #[serde(rename = "plane", alias = "cpu-plane")]
    Plane,
    /// A bar per core standing on the plane.
    #[serde(rename = "bars", alias = "cpu-bars")]
    Bars,
    /// A row of bars per sample, receding into the screen, newest at the front.
    #[serde(rename = "3d-bars", alias = "cpu-3d-bars", alias = "cpu-history")]
    History,
    /// cpu-3d-bars as one surface: a vertex per core per sample.
    #[serde(rename = "3d-mesh", alias = "cpu-3d-mesh")]
    Surface,
    /// Alpine's fan analyzer: a wedge per core spreading from a far point, samples
    /// running back along each wedge.
    #[serde(rename = "fan", alias = "cpu-fan")]
    Fan,
    /// Flying down a tube: cores round the wall, samples as depth, load pushes the wall in.
    #[serde(rename = "tunnel", alias = "cpu-tunnel")]
    Tunnel,
    /// A CD changer's carousel: a bar per core on a turning ring, the average at the hub.
    #[serde(rename = "carousel", alias = "cpu-carousel")]
    Carousel,
    /// A glowing line per core, receding with its history like an oscilloscope trace.
    #[serde(rename = "ribbons", alias = "cpu-ribbons")]
    Ribbons,
    /// cpu-3d-bars with each bar split by kind of load: user, system, iowait stacked, each
    /// its own colour from the theme.
    #[serde(rename = "3d-stack", alias = "cpu-3d-stack")]
    Stack,
}

impl Shape {
    pub const ALL: [Shape; 9] = [
        Shape::Plane,
        Shape::Bars,
        Shape::History,
        Shape::Surface,
        Shape::Fan,
        Shape::Tunnel,
        Shape::Carousel,
        Shape::Ribbons,
        Shape::Stack,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Shape::Plane => "plane",
            Shape::Bars => "bars",
            Shape::History => "3d-bars",
            Shape::Surface => "3d-mesh",
            Shape::Fan => "fan",
            Shape::Tunnel => "tunnel",
            Shape::Carousel => "carousel",
            Shape::Ribbons => "ribbons",
            Shape::Stack => "3d-stack",
        }
    }

    /// Stands on a floor that can mirror it.
    pub fn has_floor(self) -> bool {
        self != Shape::Tunnel
    }

    /// The model's box before the camera's stretch and slope.
    pub fn extent(self, peak: f32, mirror: bool) -> (V3, V3) {
        // Under a mirror floor, room for only the top of the reflection: a full-load
        // reflection is rare, and making room for it left a black band at the bottom.
        let lo_y = if mirror {
            BASE - peak * REFLECTION
        } else {
            BASE
        };
        match self {
            Shape::Tunnel => ([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
            Shape::Fan => {
                let x = FAN_R * (FAN_MAX / 2.0).sin();
                ([-x, lo_y, -1.0], [x, BASE + peak, 1.0])
            }
            Shape::Carousel => (
                [-CAROUSEL, lo_y, -CAROUSEL],
                [CAROUSEL, BASE + peak, CAROUSEL],
            ),
            // Framed for most of a peak, not all: full load on every core is rare, and room
            // for it left the plane small in the middle of a wide box.
            Shape::Plane => ([-1.0, lo_y, -1.0], [1.0, BASE + peak * HEADROOM, 1.0]),
            _ => ([-1.0, lo_y, -1.0], [1.0, BASE + peak, 1.0]),
        }
    }

    /// Points the camera frames: the extent's corners, or for the round carousel its
    /// cylinder (a box's corners would leave wide margins round the ring).
    pub fn outline(self, peak: f32, mirror: bool) -> Vec<V3> {
        let (lo, hi) = self.extent(peak, mirror);
        if self == Shape::Carousel {
            return (0..48)
                .map(|i| {
                    let a = (i % 24) as f32 * TAU / 24.0;
                    let y = if i < 24 { lo[1] } else { hi[1] };
                    [CAROUSEL * a.cos(), y, CAROUSEL * a.sin()]
                })
                .collect();
        }
        (0..8)
            .map(|k| {
                [
                    if k & 1 == 0 { lo[0] } else { hi[0] },
                    if k & 2 == 0 { lo[1] } else { hi[1] },
                    if k & 4 == 0 { lo[2] } else { hi[2] },
                ]
            })
            .collect()
    }
}

/// How much of a full-load peak the plane's frame keeps room for.
const HEADROOM: f32 = 0.6;
/// How much of a reflection's depth is kept in frame.
const REFLECTION: f32 = 0.3;
/// The carousel's outer radius: the ring plus its bars.
const CAROUSEL: f32 = RING + 0.15;

/// What's under the shapes that stand on a floor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Floor {
    #[default]
    Solid,
    /// Lines in a grid, brighter than the solid floor, so the shape stands out on black.
    Grid,
    /// Only the corners marked, like a viewfinder.
    Brackets,
    Off,
}

/// Line width on the floor, and the brightness of grid lines and brackets.
const LINE_W: f32 = 0.022;
/// Corner marks stand alone, so they're drawn thicker and brighter than grid lines to read
/// at small dot sizes.
const BRACKET_W: f32 = 0.05;
const BRACKET_LIGHT: f32 = 0.9;
const LINE_LIGHT: f32 = 0.6;

/// What a frame draws from.
pub struct Scene<'a> {
    /// Per-core load now (eased), 0..1.
    pub loads: &'a [f32],
    /// Live peak holds per core.
    pub peaks: &'a [f32],
    pub snaps: &'a Snaps,
    /// The history split by kind of load (user, system, iowait), as `snaps`.
    pub parts: &'a [Snaps; 3],
    /// How far the history has glided toward its next row, 0..1.
    pub frac: f32,
    /// How far the newest row has blended in from the one behind it, 0..1.
    pub ease: f32,
    /// Seconds run, for turning.
    pub time: f32,
}

/// The shape settings a build reads.
#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub bar: BarLook,
    /// Peak caps: live (bars, carousel) or trailing down the history.
    pub caps: bool,
    /// How far a history cap falls per row.
    pub cap_fall: f32,
    /// Steps between neighbouring cores on the plane, 1 = flat facets.
    pub smooth: usize,
    /// A bar's footprint, share of its cell.
    pub fill: f32,
    pub rows: usize,
    /// Brightness lost toward the back, 0..1.
    pub far_fade: f32,
    pub floor_look: Floor,
    /// Solid floor brightness.
    pub floor: f32,
    /// Reflection brightness (0: none).
    pub mirror: f32,
    /// Fan opening, radians.
    pub spread: f32,
    /// Carousel and tunnel turn, radians per second.
    pub spin: f32,
    /// Tunnel: how far full load pushes the wall in, share of the radius.
    pub depth: f32,
}

/// The fan's outer radius and widest opening; its point is at z = -1.
const FAN_R: f32 = 2.0;
const FAN_MAX: f32 = 100.0 * PI / 180.0;
/// Where the fan's oldest row ends, short of the point.
const FAN_IN: f32 = 0.15;

pub fn build(shape: Shape, sc: &Scene, p: &Params) -> Soup {
    let mut s = Soup::default();
    match shape {
        Shape::Plane => plane(&mut s, sc, p),
        Shape::Bars => bars(&mut s, sc, p),
        Shape::History => history(&mut s, sc, p),
        Shape::Surface => surface(&mut s, sc, p),
        Shape::Fan => fan(&mut s, sc, p),
        Shape::Tunnel => tunnel(&mut s, sc, p),
        Shape::Carousel => carousel(&mut s, sc, p),
        Shape::Ribbons => ribbons(&mut s, sc, p),
        Shape::Stack => stack(&mut s, sc, p),
    }
    if p.mirror > 0.0 && shape.has_floor() {
        s.mirror(p.mirror);
    }
    s
}

/// Columns × rows for `n` cores: as square as possible with no empty slot if the count
/// allows (16 → 4×4, 12 → 4×3, 8 → 4×2); an empty slot costs two steps away from square.
pub fn layout(n: usize) -> (usize, usize) {
    let n = n.max(1);
    let mut best = (n, 1);
    let mut score = usize::MAX;
    for rows in 1..=n {
        let cols = n.div_ceil(rows);
        if cols < rows {
            break;
        }
        // Ties go to fewer rows (wider, which suits the box).
        let s = 2 * (cols * rows - n) + (cols - rows);
        if s < score {
            score = s;
            best = (cols, rows);
        }
    }
    best
}

/// The load at grid point (c, r); slots past the last core take the mean of the row's
/// cores so the surface doesn't dip to the floor there.
fn at(loads: &[f32], cols: usize, rows: usize, c: isize, r: isize) -> f32 {
    let c = c.clamp(0, cols as isize - 1) as usize;
    let r = r.clamp(0, rows as isize - 1) as usize;
    let i = r * cols + c;
    if i < loads.len() {
        return loads[i];
    }
    let row = &loads[(r * cols).min(loads.len())..];
    if row.is_empty() {
        0.0
    } else {
        row.iter().sum::<f32>() / row.len() as f32
    }
}

fn catmull(p: [f32; 4], t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * (2.0 * p[1]
        + (-p[0] + p[2]) * t
        + (2.0 * p[0] - 5.0 * p[1] + 4.0 * p[2] - p[3]) * t2
        + (-p[0] + 3.0 * p[1] - 3.0 * p[2] + p[3]) * t3)
}

/// The surface height (0..1 load) at grid position (u, v), u in 0..cols-1, v in 0..rows-1.
fn sample(loads: &[f32], cols: usize, rows: usize, u: f32, v: f32) -> f32 {
    let (c, r) = (u.floor() as isize, v.floor() as isize);
    let (tu, tv) = (u - c as f32, v - r as f32);
    let mut col = [0.0; 4];
    for (k, dr) in (-1..=2).enumerate() {
        let p = [-1, 0, 1, 2].map(|dc| at(loads, cols, rows, c + dc, r + dr));
        col[k] = catmull(p, tu);
    }
    catmull(col, tv).clamp(0.0, 1.0)
}

/// The floor, unless it's mirrored (a reflection shows through a glossy black floor).
fn ground(s: &mut Soup, p: &Params, x0: f32, x1: f32, z0: f32, z1: f32) {
    match p.floor_look {
        // A solid floor would hide the reflection.
        Floor::Solid if p.mirror == 0.0 => floor(s, x0, x1, z0, z1, p.floor),
        Floor::Grid => grid(s, x0, x1, z0, z1, 8, LINE_W, LINE_LIGHT),
        Floor::Brackets => brackets(s, x0, x1, z0, z1, 0.1, BRACKET_W, BRACKET_LIGHT),
        _ => {}
    }
}

fn plane(s: &mut Soup, sc: &Scene, p: &Params) {
    let loads = sc.loads;
    let (cols, rows) = layout(loads.len());
    let sub = p.smooth.max(1);
    let (nu, nv) = ((cols - 1).max(1) * sub + 1, (rows - 1).max(1) * sub + 1);
    // Keep cells square: the longer side spans -1..1.
    let long = (cols.max(rows) - 1).max(1) as f32;
    let sx = (cols - 1).max(1) as f32 / long;
    let sz = (rows - 1).max(1) as f32 / long;
    let mut pts: Vec<(V3, f32)> = Vec::with_capacity(nu * nv);
    for j in 0..nv {
        for i in 0..nu {
            let u = (i as f32 / sub as f32).min((cols - 1) as f32);
            let v = (j as f32 / sub as f32).min((rows - 1) as f32);
            let h = if loads.is_empty() {
                0.0
            } else {
                sample(loads, cols, rows, u, v)
            };
            let x = (i as f32 / (nu - 1).max(1) as f32 * 2.0 - 1.0) * sx;
            let z = (j as f32 / (nv - 1).max(1) as f32 * 2.0 - 1.0) * sz;
            pts.push(([x, BASE + h * p.bar.peak, z], h));
        }
    }
    for j in 0..nv - 1 {
        for i in 0..nu - 1 {
            let k = [
                j * nu + i,
                j * nu + i + 1,
                (j + 1) * nu + i + 1,
                (j + 1) * nu + i,
            ];
            s.quad(k.map(|k| pts[k].0), k.map(|k| pts[k].1), 1.0);
        }
    }
}

fn bars(s: &mut Soup, sc: &Scene, p: &Params) {
    let n = sc.loads.len();
    let (cols, rows) = layout(n);
    let size = 2.0 / cols.max(rows) as f32;
    let (x0, z0) = (-(cols as f32) * size / 2.0, -(rows as f32) * size / 2.0);
    ground(s, p, x0, -x0, z0, -z0);
    for (i, &load) in sc.loads.iter().enumerate() {
        let (c, r) = ((i % cols) as f32, (i / cols) as f32);
        let x = x0 + c * size;
        let z = z0 + r * size;
        let foot = shrink(cell(x, x + size, z, z + size), p.fill);
        let cap = p.caps.then(|| sc.peaks.get(i).copied().unwrap_or(load));
        bar(s, foot, load, cap, p.bar, 1.0);
    }
}

/// History row `k` (0 newest): its centre z, depth step, brightness, and height scale
/// (the oldest row sinks away as the rest glide back).
fn row(k: usize, p: &Params, frac: f32) -> (f32, f32, f32, f32) {
    let rows = p.rows.max(1);
    let step = 2.0 / rows as f32;
    let z = 1.0 - (k as f32 + 0.5 + frac) * step;
    let light = 1.0 - p.far_fade * ((k as f32 + frac) / rows as f32).min(1.0);
    let scale = if k >= rows { 1.0 - frac } else { 1.0 };
    (z, step, light, scale)
}

/// How many history rows to draw.
fn shown(sc: &Scene, p: &Params) -> usize {
    (p.rows.max(1) + 1).min(sc.snaps.rows.len())
}

/// Row `k`'s value for lane `l`: the newest blends in from the row behind it.
fn value(sc: &Scene, k: usize, l: usize) -> f32 {
    let v = sc.snaps.at(k, l);
    if k > 0 || sc.snaps.rows.len() < 2 {
        return v;
    }
    let prev = sc.snaps.at(1, l);
    let e = sc.ease.clamp(0.0, 1.0);
    // Smoothstep: soft start and finish.
    prev + (v - prev) * e * e * (3.0 - 2.0 * e)
}

/// Row `k`'s value of `snaps` for lane `l`, the newest blended in like `value`.
fn blended(snaps: &Snaps, ease: f32, k: usize, l: usize) -> f32 {
    let v = snaps.at(k, l);
    if k > 0 || snaps.rows.len() < 2 {
        return v;
    }
    let prev = snaps.at(1, l);
    let e = ease.clamp(0.0, 1.0);
    prev + (v - prev) * e * e * (3.0 - 2.0 * e)
}

/// Peak caps per history row, the newest from its blended value.
fn history_caps(sc: &Scene, p: &Params, n: usize) -> Vec<Vec<f32>> {
    if !p.caps {
        return Vec::new();
    }
    let mut caps = sc.snaps.caps(n, p.cap_fall);
    let older = caps.get(1).cloned();
    if let Some(first) = caps.first_mut() {
        for (l, c) in first.iter_mut().enumerate() {
            let o = older.as_ref().map_or(0.0, |r| r[l]);
            *c = value(sc, 0, l).max(o - p.cap_fall);
        }
    }
    caps
}

fn history(s: &mut Soup, sc: &Scene, p: &Params) {
    let lanes = sc.snaps.lanes().max(1);
    let lane_w = 2.0 / lanes as f32;
    let n = shown(sc, p);
    ground(s, p, -1.0, 1.0, -1.0, 1.0);
    let caps = history_caps(sc, p, n);
    for k in 0..n {
        let (z, step, light, scale) = row(k, p, sc.frac);
        for l in 0..lanes {
            let x = -1.0 + l as f32 * lane_w;
            let foot = shrink(cell(x, x + lane_w, z - step / 2.0, z + step / 2.0), p.fill);
            let v = value(sc, k, l) * scale;
            let cap = caps.get(k).map(|r| r[l] * scale);
            bar(s, foot, v, cap, p.bar, light);
        }
    }
}

fn surface(s: &mut Soup, sc: &Scene, p: &Params) {
    let lanes = sc.snaps.lanes();
    let n = shown(sc, p);
    if lanes < 2 || n < 2 {
        return;
    }
    let step = 2.0 / p.rows.max(1) as f32;
    let pt = |k: usize, l: usize| -> (V3, f32) {
        let (_, _, _, scale) = row(k, p, sc.frac);
        let v = value(sc, k, l) * scale;
        let x = -1.0 + 2.0 * l as f32 / (lanes - 1) as f32;
        let z = 1.0 - (k as f32 + sc.frac) * step;
        ([x, BASE + v * p.bar.peak, z], v)
    };
    for k in 0..n - 1 {
        let (_, _, light, _) = row(k, p, sc.frac);
        for l in 0..lanes - 1 {
            let q = [pt(k, l), pt(k, l + 1), pt(k + 1, l + 1), pt(k + 1, l)];
            s.quad(q.map(|q| q.0), q.map(|q| q.1), light);
        }
    }
    // A skirt down the front edge, so the newest row reads as a wall.
    for l in 0..lanes - 1 {
        let (a, b) = (pt(0, l), pt(0, l + 1));
        let fa = [a.0[0], BASE, a.0[2]];
        let fb = [b.0[0], BASE, b.0[2]];
        s.quad([fa, fb, b.0, a.0], [0.0, 0.0, b.1, a.1], 1.0);
    }
}

/// A point on the fan's floor: `r` out from its point at angle `a` from straight ahead.
fn fan_at(r: f32, a: f32) -> V3 {
    [r * a.sin(), 0.0, -1.0 + r * a.cos()]
}

fn fan(s: &mut Soup, sc: &Scene, p: &Params) {
    let lanes = sc.snaps.lanes().max(1);
    let spread = p.spread.clamp(0.1, FAN_MAX);
    let da = spread / lanes as f32;
    let n = shown(sc, p);
    let rows = p.rows.max(1);
    let rstep = (FAN_R - FAN_IN) / rows as f32;
    let line_at = |s: &mut Soup, r0: f32, r1: f32, a: f32| {
        let (p0, p1) = (fan_at(r0, a), fan_at(r1, a));
        line(s, [p0[0], p0[2]], [p1[0], p1[2]], LINE_W, LINE_LIGHT);
    };
    match p.floor_look {
        // The lanes' edges and a few arcs across them.
        Floor::Grid => {
            for l in 0..=lanes {
                line_at(s, FAN_IN, FAN_R, -spread / 2.0 + l as f32 * da);
            }
            for k in 1..=4 {
                let r = FAN_IN + (FAN_R - FAN_IN) * k as f32 / 4.0;
                for l in 0..lanes {
                    let a0 = -spread / 2.0 + l as f32 * da;
                    let (q0, q1) = (fan_at(r, a0), fan_at(r, a0 + da));
                    line(s, [q0[0], q0[2]], [q1[0], q1[2]], LINE_W, LINE_LIGHT);
                }
            }
        }
        // The fan's two sides, short at the rim.
        Floor::Brackets => {
            let arm = (FAN_R - FAN_IN) * 0.2;
            line_at(s, FAN_R - arm, FAN_R, -spread / 2.0);
            line_at(s, FAN_R - arm, FAN_R, spread / 2.0);
            line_at(s, FAN_IN, FAN_IN + arm, -spread / 2.0);
            line_at(s, FAN_IN, FAN_IN + arm, spread / 2.0);
        }
        _ => {}
    }
    if p.floor_look == Floor::Solid && p.mirror == 0.0 {
        let y = BASE - 0.004;
        for l in 0..lanes {
            let a0 = -spread / 2.0 + l as f32 * da;
            let (o0, o1) = (fan_at(FAN_R, a0), fan_at(FAN_R, a0 + da));
            s.tri(
                [[0.0, y, -1.0], [o0[0], y, o0[2]], [o1[0], y, o1[2]]],
                [0.0; 3],
                p.floor,
            );
        }
    }
    let caps = history_caps(sc, p, n);
    for k in 0..n {
        let (_, _, light, scale) = row(k, p, sc.frac);
        let r = FAN_R - (k as f32 + 0.5 + sc.frac) * rstep;
        if r <= 0.0 {
            continue;
        }
        let (r0, r1) = (r - rstep / 2.0, r + rstep / 2.0);
        for l in 0..lanes {
            let a0 = -spread / 2.0 + l as f32 * da;
            let foot = shrink(
                [
                    fan_at(r0, a0),
                    fan_at(r0, a0 + da),
                    fan_at(r1, a0 + da),
                    fan_at(r1, a0),
                ],
                p.fill,
            );
            let v = value(sc, k, l) * scale;
            let cap = caps.get(k).map(|c| c[l] * scale);
            bar(s, foot, v, cap, p.bar, light);
        }
    }
}

fn tunnel(s: &mut Soup, sc: &Scene, p: &Params) {
    let lanes = sc.snaps.lanes();
    let n = shown(sc, p);
    if lanes < 3 || n < 2 {
        return;
    }
    let step = 2.0 / p.rows.max(1) as f32;
    let turn = sc.time * p.spin;
    let pt = |k: usize, l: usize| -> (V3, f32) {
        let l = l % lanes;
        let v = value(sc, k, l);
        let a = turn + l as f32 * TAU / lanes as f32;
        let r = 1.0 - p.depth * v;
        let z = 1.0 - (k as f32 + sc.frac) * step;
        ([r * a.cos(), r * a.sin(), z], v)
    };
    for k in 0..n - 1 {
        let (_, _, light, _) = row(k, p, sc.frac);
        for l in 0..lanes {
            let q = [pt(k, l), pt(k, l + 1), pt(k + 1, l + 1), pt(k + 1, l)];
            s.quad(q.map(|q| q.0), q.map(|q| q.1), light);
        }
    }
}

/// The carousel's ring radius.
const RING: f32 = 0.72;

fn carousel(s: &mut Soup, sc: &Scene, p: &Params) {
    let n = sc.loads.len().max(1);
    let turn = sc.time * p.spin;
    ground(s, p, -CAROUSEL, CAROUSEL, -CAROUSEL, CAROUSEL);
    let half = p.fill * PI * RING / n as f32;
    let square = |c: [f32; 2], a: f32, h: f32| -> [V3; 4] {
        // Edges along the ring (t) and out from the centre (o).
        let (t, o) = ([-a.sin(), a.cos()], [a.cos(), a.sin()]);
        let at = |i: f32, j: f32| {
            [
                c[0] + (t[0] * i + o[0] * j) * h,
                0.0,
                c[1] + (t[1] * i + o[1] * j) * h,
            ]
        };
        [at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)]
    };
    for (i, &load) in sc.loads.iter().enumerate() {
        let a = turn + i as f32 * TAU / n as f32;
        let foot = square([RING * a.cos(), RING * a.sin()], a, half);
        let cap = p.caps.then(|| sc.peaks.get(i).copied().unwrap_or(load));
        bar(s, foot, load, cap, p.bar, 1.0);
    }
    // The hub: the average.
    let avg = sc.loads.iter().sum::<f32>() / n as f32;
    let hub = square([0.0, 0.0], turn, 0.24);
    bar(s, hub, avg, None, p.bar, 1.0);
}

fn ribbons(s: &mut Soup, sc: &Scene, p: &Params) {
    let lanes = sc.snaps.lanes().max(1);
    let n = shown(sc, p);
    if n < 2 {
        return;
    }
    ground(s, p, -1.0, 1.0, -1.0, 1.0);
    let step = 2.0 / p.rows.max(1) as f32;
    // A ribbon is a flat strip and an upright fin, so it reads from any angle.
    let (w, h) = (0.018, 0.022);
    for l in 0..lanes {
        let x = -1.0 + (l as f32 + 0.5) * 2.0 / lanes as f32;
        let pt = |k: usize| -> (V3, f32) {
            let (_, _, _, scale) = row(k, p, sc.frac);
            let v = value(sc, k, l) * scale;
            let z = 1.0 - (k as f32 + sc.frac) * step;
            ([x, BASE + v * p.bar.peak, z], v)
        };
        for k in 0..n - 1 {
            let (_, _, light, _) = row(k, p, sc.frac);
            let ((a, va), (b, vb)) = (pt(k), pt(k + 1));
            let off = |q: V3, dx: f32, dy: f32| [q[0] + dx, q[1] + dy, q[2]];
            s.quad(
                [
                    off(a, -w, 0.0),
                    off(a, w, 0.0),
                    off(b, w, 0.0),
                    off(b, -w, 0.0),
                ],
                [va, va, vb, vb],
                light,
            );
            s.quad(
                [
                    off(a, 0.0, -h),
                    off(a, 0.0, h),
                    off(b, 0.0, h),
                    off(b, 0.0, -h),
                ],
                [va, va, vb, vb],
                light,
            );
        }
    }
}

/// Where each kind of load sits on the theme's gradient: user low, system mid, iowait at
/// the hot end, so waiting on disk stands out.
const PART_COLOR: [f32; 3] = [0.15, 0.55, 1.0];

fn stack(s: &mut Soup, sc: &Scene, p: &Params) {
    let lanes = sc.parts[0].lanes().max(1);
    let lane_w = 2.0 / lanes as f32;
    let n = (p.rows.max(1) + 1).min(sc.parts[0].rows.len());
    ground(s, p, -1.0, 1.0, -1.0, 1.0);
    for k in 0..n {
        let (z, step, light, scale) = row(k, p, sc.frac);
        for l in 0..lanes {
            let x = -1.0 + l as f32 * lane_w;
            let foot = shrink(cell(x, x + lane_w, z - step / 2.0, z + step / 2.0), p.fill);
            let mut y = BASE;
            for (part, &c) in sc.parts.iter().zip(&PART_COLOR) {
                let h = blended(part, sc.ease, k, l) * scale * p.bar.peak;
                if h > 0.002 {
                    s.prism(foot, y, y + h, c, c, light);
                    y += h;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts() {
        assert_eq!(layout(16), (4, 4));
        assert_eq!(layout(12), (4, 3));
        assert_eq!(layout(8), (4, 2));
        assert_eq!(layout(6), (3, 2));
        assert_eq!(layout(7), (4, 2));
        assert_eq!(layout(1), (1, 1));
    }

    fn params() -> Params {
        Params {
            bar: BarLook {
                peak: 1.0,
                segments: 0,
                ghost: 0.0,
            },
            caps: true,
            cap_fall: 0.05,
            smooth: 1,
            fill: 0.7,
            rows: 8,
            far_fade: 0.5,
            floor_look: Floor::Solid,
            floor: 0.35,
            mirror: 0.0,
            spread: 1.2,
            spin: 0.3,
            depth: 0.6,
        }
    }

    #[test]
    fn every_shape_builds_something_inside_its_box() {
        let loads: Vec<f32> = (0..16).map(|i| i as f32 / 15.0).collect();
        let mut snaps = Snaps::new();
        for k in 0..12 {
            snaps.push(
                loads.iter().map(|l| (l + k as f32 * 0.1) % 1.0).collect(),
                8,
            );
        }
        // User, system and iowait a third of each load.
        let mut parts = [Snaps::new(), Snaps::new(), Snaps::new()];
        for part in &mut parts {
            for row in snaps.rows.iter().rev() {
                part.push(row.iter().map(|v| v / 3.0).collect(), 8);
            }
        }
        let sc = Scene {
            loads: &loads,
            peaks: &loads,
            snaps: &snaps,
            parts: &parts,
            frac: 0.3,
            ease: 0.5,
            time: 2.0,
        };
        for shape in Shape::ALL {
            for (mirror, floor_look) in [
                (0.0, Floor::Solid),
                (0.3, Floor::Grid),
                (0.0, Floor::Brackets),
            ] {
                let p = Params {
                    mirror,
                    floor_look,
                    ..params()
                };
                let s = build(shape, &sc, &p);
                assert!(s.len() > 10, "{shape:?}: {}", s.len());
                let (lo, hi) = shape.extent(1.0, mirror > 0.0);
                for v in &s.verts {
                    for j in 0..3 {
                        assert!(
                            // A reflection may run below the frame.
                            (v[j] >= lo[j] - 0.4 || (j == 1 && mirror > 0.0))
                                && (v[j] <= hi[j] + 0.1 || (j == 1 && shape == Shape::Plane)),
                            "{shape:?} mirror {mirror}: {v:?} outside {lo:?}..{hi:?}"
                        );
                    }
                }
            }
        }
    }
}
