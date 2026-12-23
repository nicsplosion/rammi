//! The camera: stretch the model to the box, tip it, turn it, and (with perspective)
//! project it, then frame it. rammi3d's own perspective doesn't frame the model, so the
//! projection is done here and rammi3d draws the projected mesh orthographically.

use rammi3d::mesh::{Mesh, V3};
use rammi3d::render::{Mode, View};

use super::geom::BASE;

/// The most `Cam::fill` stretches a shape upward.
const MAX_RISE: f32 = 2.5;

#[derive(Clone, Copy, Debug)]
pub struct Cam {
    /// Around the vertical, radians.
    pub yaw: f32,
    /// Down from edge-on, radians.
    pub pitch: f32,
    pub zoom: f32,
    pub perspective: bool,
    /// Field of view, degrees.
    pub fov: f32,
    /// x stretch.
    pub width: f32,
    /// Tip about x, front down, radians.
    pub slope: f32,
    /// Frame on the model's width, bottom edge on the picture's bottom: the front spans
    /// the whole width and anything too tall is cut at the top. Off: the whole model fits.
    pub fit_width: bool,
}

impl Cam {
    /// Where the camera sits: a `fov`-degree view just spans the model (-1..1), plus a
    /// unit back.
    fn distance(&self) -> f32 {
        1.0 / (self.fov.to_radians() / 2.0).tan() + 1.0
    }

    /// Tip, turn, project (with perspective), then stretch across the screen. Width is a
    /// screen stretch: done before the turn it would stretch a turned model along its
    /// own axis, and a diamond would only grow, not widen.
    fn place(&self, p: V3) -> V3 {
        let p = turn(tip(p, self.slope), self.yaw, self.pitch);
        let p = if self.perspective {
            let k = self.distance() / (self.distance() - p[2]).max(0.2);
            [p[0] * k, p[1] * k, p[2]]
        } else {
            p
        };
        [p[0] * self.width, p[1], p[2]]
    }

    pub fn transform(&self, m: &mut Mesh) {
        for v in &mut m.verts {
            *v = self.place(*v);
        }
    }

    /// Stretches the transformed mesh upward from its bottom so the `top` points reach
    /// the top of a picture `aspect` (height / width) framed on the width (`view`), when
    /// the box is taller than the model: the shape fills the box instead of leaving it
    /// empty above. Never squeezes, and no more than `MAX_RISE` times.
    pub fn fill(&self, m: &mut Mesh, outline: &[V3], top: &[V3], extent: (V3, V3), aspect: f32) {
        if !self.fit_width {
            return;
        }
        let (lo, hi) = extent;
        let low = |pts: &[V3]| {
            pts.iter()
                .map(|q| self.place(*q)[1])
                .fold(f32::MAX, f32::min)
        };
        let high = |pts: &[V3]| {
            pts.iter()
                .map(|q| self.place(*q)[1])
                .fold(f32::MIN, f32::max)
        };
        let bottom = low(outline);
        let y = BASE.max(lo[1]);
        let l = self.place([lo[0], y, hi[2]])[0];
        let r = self.place([hi[0], y, hi[2]])[0];
        let (room, model) = ((r - l).abs() * aspect, high(top) - bottom);
        if model <= 0.0 || room <= model {
            return;
        }
        let k = (room / model).min(MAX_RISE);
        for v in &mut m.verts {
            v[1] = bottom + (v[1] - bottom) * k;
        }
    }

    /// The view for the transformed mesh, framed on the model's `outline` points (its
    /// box `extent` for width framing), for a picture `aspect` (height / width) in square
    /// pixels.
    pub fn view(&self, outline: &[V3], extent: (V3, V3), mode: Mode, aspect: f32) -> View {
        let (lo, hi) = extent;
        let (mut a, mut b) = ([f32::MAX; 3], [f32::MIN; 3]);
        for &q in outline {
            let p = self.place(q);
            for j in 0..3 {
                a[j] = a[j].min(p[j]);
                b[j] = b[j].max(p[j]);
            }
        }
        if self.fit_width {
            // The width from the front edge of the floor, where the front bars stand, so
            // their bases span the picture. rammi3d fits the box's tighter side: a box
            // exactly the picture's shape makes the width the one that fits, and its
            // bottom on the model's lowest point keeps the front at the bottom.
            // At floor height, under a reflection if there is one.
            let y = BASE.max(lo[1]);
            let l = self.place([lo[0], y, hi[2]]);
            let r = self.place([hi[0], y, hi[2]]);
            (a[0], b[0]) = (l[0].min(r[0]), l[0].max(r[0]));
            b[1] = a[1] + (b[0] - a[0]) * aspect;
        }
        // Already turned by `place`.
        let (yaw, pitch) = (0.0, 0.0);
        View {
            yaw,
            pitch,
            zoom: self.zoom,
            mode,
            ortho: true,
            fit: Some((a, b)),
            cull: false,
        }
    }
}

/// Tipped about the x axis by `s` radians, the front (+z) going down.
fn tip(p: V3, s: f32) -> V3 {
    if s == 0.0 {
        return p;
    }
    let (ss, cs) = s.sin_cos();
    [p[0], p[1] * cs - p[2] * ss, p[1] * ss + p[2] * cs]
}

/// Turned like rammi3d's `rotate`: toward the viewer is +z, as rammi3d expects.
fn turn(p: V3, yaw: f32, pitch: f32) -> V3 {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let x = p[0] * cy + p[2] * sy;
    let z = -p[0] * sy + p[2] * cy;
    let y = p[1] * cp - z * sp;
    let z = p[1] * sp + z * cp;
    [x, y, z]
}
