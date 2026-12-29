//! Geometry for the views: a triangle soup where every triangle carries a brightness, so
//! dim parts (the floor, unlit VFD segments, reflections, far rows) draw in one pass with
//! correct occlusion.
//!
//! rammi3d colours a triangle by its interpolated per-vertex value along the gradient. The
//! value here encodes both the height (0..1) and the brightness: the gradient handed to
//! the renderer is the theme's gradient repeated `BANDS` times, each copy dimmer (see
//! `banded`). A triangle never spans two bands (each triangle has its own vertices), so
//! interpolation stays within its band.

use rammi::color::{Rgb, gradient_at};
use rammi::colors::Resolved;
use rammi3d::mesh::{Mesh, V3};

/// Floor height of an idle core; full load reaches `BASE + peak`.
pub const BASE: f32 = -0.3;

/// Brightness levels, 0 (black) to 1 (full).
const BANDS: usize = 24;
/// Gradient samples per band.
const STEPS: usize = 48;

/// The value for height `v` (0..1) at brightness `light` (0..1).
pub fn encode(v: f32, light: f32) -> f32 {
    let band = (light.clamp(0.0, 1.0) * (BANDS - 1) as f32).round() as usize;
    let pos = band * STEPS + (v.clamp(0.0, 1.0) * (STEPS - 1) as f32).round() as usize;
    pos as f32 / (BANDS * STEPS - 1) as f32
}

/// `c` with its gradient repeated per brightness band, for values made by `encode`.
pub fn banded(c: &Resolved) -> Resolved {
    let mut stops: Vec<Rgb> = Vec::with_capacity(BANDS * STEPS);
    for b in 0..BANDS {
        let f = b as f32 / (BANDS - 1) as f32;
        for s in 0..STEPS {
            let (r, g, bl) = gradient_at(&c.gradient, s as f64 / (STEPS - 1) as f64);
            stops.push((
                (r as f32 * f) as u8,
                (g as f32 * f) as u8,
                (bl as f32 * f) as u8,
            ));
        }
    }
    Resolved {
        gradient: stops,
        ..c.clone()
    }
}

/// Triangles, each with its own three vertices, a height value per vertex and a
/// brightness per triangle.
#[derive(Default)]
pub struct Soup {
    pub verts: Vec<V3>,
    vals: Vec<f32>,
    lights: Vec<f32>,
}

impl Soup {
    pub fn tri(&mut self, p: [V3; 3], v: [f32; 3], light: f32) {
        if light <= 0.0 {
            return;
        }
        self.verts.extend(p);
        self.vals.extend(v);
        self.lights.push(light);
    }

    /// The quad a b c d (in order round its edge).
    pub fn quad(&mut self, p: [V3; 4], v: [f32; 4], light: f32) {
        self.tri([p[0], p[1], p[2]], [v[0], v[1], v[2]], light);
        self.tri([p[0], p[2], p[3]], [v[0], v[2], v[3]], light);
    }

    /// A prism over the floor outline `foot` (four corners in order; their y is ignored)
    /// from `y0` to `y1`; sides run from value `v0` at the bottom to `v1` at the top, the
    /// top is `v1`.
    pub fn prism(&mut self, foot: [V3; 4], y0: f32, y1: f32, v0: f32, v1: f32, light: f32) {
        let at = |p: V3, y: f32| [p[0], y, p[2]];
        let bot = foot.map(|p| at(p, y0));
        let top = foot.map(|p| at(p, y1));
        self.quad(top, [v1; 4], light);
        self.quad(bot, [v0; 4], light);
        for i in 0..4 {
            let j = (i + 1) % 4;
            self.quad([bot[i], bot[j], top[j], top[i]], [v0, v0, v1, v1], light);
        }
    }

    /// Adds every triangle again mirrored in the floor, at `light` times its brightness:
    /// a reflection on a glossy floor.
    pub fn mirror(&mut self, light: f32) {
        let n = self.lights.len();
        for t in 0..n {
            let p = [0, 1, 2].map(|k| {
                let v = self.verts[3 * t + k];
                [v[0], 2.0 * BASE - v[1], v[2]]
            });
            let v = [0, 1, 2].map(|k| self.vals[3 * t + k]);
            self.tri(p, v, self.lights[t] * light);
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.lights.len()
    }

    pub fn into_mesh(self) -> Mesh {
        let vals = self
            .vals
            .iter()
            .enumerate()
            .map(|(i, &v)| encode(v, self.lights[i / 3]))
            .collect();
        let tris = (0..self.lights.len() as u32)
            .map(|t| [3 * t, 3 * t + 1, 3 * t + 2])
            .collect();
        Mesh {
            verts: self.verts,
            tris,
            vals: Some(vals),
        }
    }
}

/// How a bar is drawn.
#[derive(Clone, Copy, Debug)]
pub struct BarLook {
    /// Full-load height in model units.
    pub peak: f32,
    /// 0: one solid bar; else stacked segments, an old VFD meter.
    pub segments: u8,
    /// Brightness of unlit segments (0: not drawn).
    pub ghost: f32,
}

/// Shortest bar drawn, so idle cores still show.
const MIN: f32 = 0.02;
/// Gap between segments, share of a segment's height.
const GAP: f32 = 0.3;
/// A peak cap's thickness, share of the full height.
const CAP: f32 = 0.025;

/// A bar for `load` (0..1) standing on the floor over `foot`, at brightness `light`, with
/// a floating cap at `cap` if given.
pub fn bar(s: &mut Soup, foot: [V3; 4], load: f32, cap: Option<f32>, look: BarLook, light: f32) {
    let load = load.clamp(0.0, 1.0);
    if look.segments == 0 {
        let top = BASE + load.max(MIN) * look.peak;
        s.prism(foot, BASE, top, 0.0, load, light);
    } else {
        let n = look.segments as usize;
        let seg = look.peak / n as f32;
        let lit = (load * n as f32).round() as usize;
        for i in 0..n {
            let y0 = BASE + i as f32 * seg;
            let y1 = y0 + seg * (1.0 - GAP);
            let v = (i as f32 + 1.0) / n as f32;
            if i < lit.max(1) {
                s.prism(foot, y0, y1, v, v, light);
            } else if look.ghost > 0.0 {
                s.prism(foot, y0, y1, v, v, light * look.ghost);
            }
        }
    }
    if let Some(c) = cap {
        let c = c.clamp(0.0, 1.0);
        let y = BASE + c * look.peak + look.peak * CAP;
        s.prism(foot, y, y + look.peak * CAP, c, c, light);
    }
}

/// `foot` shrunk toward its centre to `fill` of its size.
pub fn shrink(foot: [V3; 4], fill: f32) -> [V3; 4] {
    let c = foot.iter().fold([0.0; 3], |a, p| {
        [a[0] + p[0] / 4.0, a[1] + p[1] / 4.0, a[2] + p[2] / 4.0]
    });
    foot.map(|p| {
        [
            c[0] + (p[0] - c[0]) * fill,
            c[1] + (p[1] - c[1]) * fill,
            c[2] + (p[2] - c[2]) * fill,
        ]
    })
}

/// The axis-aligned square cell x0..x1, z0..z1 on the floor.
pub fn cell(x0: f32, x1: f32, z0: f32, z1: f32) -> [V3; 4] {
    [[x0, 0.0, z0], [x1, 0.0, z0], [x1, 0.0, z1], [x0, 0.0, z1]]
}

/// The floor under x0..x1, z0..z1, just below `BASE` so bars stand on it.
pub fn floor(s: &mut Soup, x0: f32, x1: f32, z0: f32, z1: f32, light: f32) {
    let y = BASE - 0.004;
    s.quad(
        [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]],
        [0.0; 4],
        light,
    );
}

/// A floor line from `a` to `b` (on the floor), `w` wide.
pub fn line(s: &mut Soup, a: [f32; 2], b: [f32; 2], w: f32, light: f32) {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dz * dz).sqrt().max(1e-6);
    // Half the width, across the line.
    let (nx, nz) = (-dz / len * w / 2.0, dx / len * w / 2.0);
    let y = BASE - 0.002;
    s.quad(
        [
            [a[0] + nx, y, a[1] + nz],
            [b[0] + nx, y, b[1] + nz],
            [b[0] - nx, y, b[1] - nz],
            [a[0] - nx, y, a[1] - nz],
        ],
        [0.0; 4],
        light,
    );
}

/// Grid lines over x0..x1, z0..z1, `n` cells each way.
#[allow(clippy::too_many_arguments)]
pub fn grid(s: &mut Soup, x0: f32, x1: f32, z0: f32, z1: f32, n: usize, w: f32, light: f32) {
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let x = x0 + (x1 - x0) * t;
        let z = z0 + (z1 - z0) * t;
        line(s, [x, z0], [x, z1], w, light);
        line(s, [x0, z], [x1, z], w, light);
    }
}

/// Corner brackets marking out x0..x1, z0..z1: an L at each corner, `arm` of each side.
#[allow(clippy::too_many_arguments)]
pub fn brackets(s: &mut Soup, x0: f32, x1: f32, z0: f32, z1: f32, arm: f32, w: f32, light: f32) {
    let (ax, az) = ((x1 - x0) * arm, (z1 - z0) * arm);
    for (x, z, sx, sz) in [
        (x0, z0, 1.0, 1.0),
        (x1, z0, -1.0, 1.0),
        (x1, z1, -1.0, -1.0),
        (x0, z1, 1.0, -1.0),
    ] {
        line(s, [x, z], [x + sx * ax, z], w, light);
        line(s, [x, z], [x, z + sz * az], w, light);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_land_in_their_band() {
        let c = Resolved {
            border: (0, 0, 0),
            text: (0, 0, 0),
            accent: (0, 0, 0),
            alarm: (0, 0, 0),
            gradient: vec![(0, 0, 200), (200, 0, 0)],
        };
        let b = banded(&c);
        let full = b.gradient_at(encode(1.0, 1.0) as f64);
        assert_eq!(full, (200, 0, 0));
        let dim = b.gradient_at(encode(1.0, 0.5) as f64);
        assert!(dim.0 > 80 && dim.0 < 120, "{dim:?}");
        let low = b.gradient_at(encode(0.0, 1.0) as f64);
        assert_eq!(low, (0, 0, 200));
    }

    #[test]
    fn segments_light_up_to_the_load_and_ghosts_fill_the_rest() {
        let look = BarLook {
            peak: 1.0,
            segments: 10,
            ghost: 0.3,
        };
        let mut s = Soup::default();
        bar(&mut s, cell(0.0, 0.1, 0.0, 0.1), 0.5, None, look, 1.0);
        // 10 prisms of 12 triangles: 5 lit, 5 ghosts.
        assert_eq!(s.len(), 120);
        assert_eq!(s.lights.iter().filter(|&&l| l == 1.0).count(), 60);
        let mut s = Soup::default();
        bar(
            &mut s,
            cell(0.0, 0.1, 0.0, 0.1),
            0.5,
            Some(0.8),
            BarLook { ghost: 0.0, ..look },
            1.0,
        );
        assert_eq!(s.len(), 72, "5 lit segments and a cap");
    }

    #[test]
    fn mirror_doubles_below_the_floor() {
        let mut s = Soup::default();
        s.prism(cell(0.0, 1.0, 0.0, 1.0), BASE, BASE + 0.5, 0.0, 1.0, 1.0);
        s.mirror(0.3);
        assert_eq!(s.len(), 24);
        assert!(s.verts[36..].iter().all(|v| v[1] <= BASE + 1e-6));
    }
}
