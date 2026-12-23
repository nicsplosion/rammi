//! A colour grid with a depth buffer, for wireframes over filled faces: faces fill the depth
//! buffer (and their colour, if any) first, then lines draw only where no face is in front
//! of them (hidden-line removal, or dimmed by a `hidden` share), then screen overlays
//! (brackets, markers) go over everything. `render`'s wireframe has no depth test, so every
//! edge of a model shows through every face; this is what makes a wireframe city read as
//! buildings rather than a mesh.
//!
//! Points come from `camera::Camera::at`: screen x, y in grid pixels and 1 / depth (bigger
//! is nearer), which interpolates straight across the screen under perspective. Lines are
//! clipped to the grid first, so a zoomed-in view's long lines cost only what shows.
//! Colours add up lightest-wins in linear 0..1 and `finish` turns them into the
//! `Option<Rgb>` grid every `rammi::look` draws. `reset` reuses the buffers between frames.

use rammi::color::Rgb;

pub use crate::camera::S3;

/// How far (share of 1 / depth) an edge may sit behind the nearest face and still show:
/// an edge lies on its own faces and must not hide behind them.
const BIAS: f32 = 0.006;

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    /// Linear RGB 0..1 (and over, clipped at the end).
    col: Vec<[f32; 3]>,
    /// 1 / depth of the nearest face; 0 is nothing.
    inv: Vec<f32>,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Canvas {
        Canvas {
            w,
            h,
            col: vec![[0.0; 3]; w * h],
            inv: vec![0.0; w * h],
        }
    }

    /// Empty again at `w`×`h`, keeping the buffers' memory.
    pub fn reset(&mut self, w: usize, h: usize) {
        (self.w, self.h) = (w, h);
        self.col.clear();
        self.col.resize(w * h, [0.0; 3]);
        self.inv.clear();
        self.inv.resize(w * h, 0.0);
    }

    /// Fills a triangle into the depth buffer, and with `col` (if given) where it's the
    /// nearest so far.
    pub fn tri(&mut self, p: [S3; 3], col: Option<[f32; 3]>) {
        let [a, b, c] = p;
        if a[2] <= 0.0 || b[2] <= 0.0 || c[2] <= 0.0 {
            return;
        }
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area.abs() < 1e-9 {
            return;
        }
        let x0 = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
        let y0 = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
        let x1 = a[0].max(b[0]).max(c[0]).ceil();
        let y1 = a[1].max(b[1]).max(c[1]).ceil();
        if x1 < 0.0 || y1 < 0.0 {
            return;
        }
        let x1 = (x1 as usize).min(self.w.saturating_sub(1));
        let y1 = (y1 as usize).min(self.h.saturating_sub(1));
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let w0 = ((b[0] - px) * (c[1] - py) - (b[1] - py) * (c[0] - px)) / area;
                let w1 = ((c[0] - px) * (a[1] - py) - (c[1] - py) * (a[0] - px)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * a[2] + w1 * b[2] + w2 * c[2];
                let i = y * self.w + x;
                if z > self.inv[i] {
                    self.inv[i] = z;
                    if let Some(c) = col {
                        self.col[i] = c;
                    }
                }
            }
        }
    }

    /// Whether a point at 1 / depth `z` on pixel `i` is in front of (or on) the faces.
    fn shows(&self, i: usize, z: f32) -> bool {
        z >= self.inv[i] * (1.0 - BIAS)
    }

    /// A line from `a` to `b`; `col(t)` is its colour `t` (0..1) of the way along. Hidden
    /// parts (behind a face) are skipped, or drawn at `hidden` times the colour. Lighter
    /// wins where lines cross.
    pub fn line(&mut self, a: S3, b: S3, hidden: f32, col: impl Fn(f32) -> [f32; 3]) {
        if a[2] <= 0.0 || b[2] <= 0.0 {
            return;
        }
        // Only the part on the grid: zoomed in, lines run far off it.
        let Some((t0, t1)) = clip_to(a, b, self.w as f32, self.h as f32) else {
            return;
        };
        let len = (b[0] - a[0]).abs().max((b[1] - a[1]).abs()) * (t1 - t0);
        let steps = len.ceil().max(1.0) as usize;
        for s in 0..=steps {
            let t = t0 + (t1 - t0) * s as f32 / steps as f32;
            let x = a[0] + (b[0] - a[0]) * t;
            let y = a[1] + (b[1] - a[1]) * t;
            if x < 0.0 || y < 0.0 {
                continue;
            }
            let (xi, yi) = (x as usize, y as usize);
            if xi >= self.w || yi >= self.h {
                continue;
            }
            let i = yi * self.w + xi;
            let z = a[2] + (b[2] - a[2]) * t;
            let k = if self.shows(i, z) { 1.0 } else { hidden };
            if k <= 0.0 {
                continue;
            }
            let c = col(t);
            self.lighten(i, [c[0] * k, c[1] * k, c[2] * k]);
        }
    }

    /// One pixel, over everything (screen overlays: brackets, markers).
    pub fn dot(&mut self, x: f32, y: f32, c: [f32; 3]) {
        if x < 0.0 || y < 0.0 {
            return;
        }
        let (xi, yi) = (x as usize, y as usize);
        if xi < self.w && yi < self.h {
            self.lighten(yi * self.w + xi, c);
        }
    }

    /// A screen line over everything.
    pub fn overlay(&mut self, a: [f32; 2], b: [f32; 2], c: [f32; 3]) {
        let steps = (b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil().max(1.0) as usize;
        for s in 0..=steps.min(4 * (self.w + self.h)) {
            let t = s as f32 / steps as f32;
            self.dot(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, c);
        }
    }

    fn lighten(&mut self, i: usize, c: [f32; 3]) {
        let p = &mut self.col[i];
        for k in 0..3 {
            p[k] = p[k].max(c[k]);
        }
    }

    /// The picture, times `gain`; pixels darker than a few levels are unlit.
    pub fn finish(&self, gain: f32) -> Vec<Option<Rgb>> {
        let to = |v: f32| (v * gain * 255.0).clamp(0.0, 255.0) as u8;
        self.col
            .iter()
            .map(|c| {
                let p = (to(c[0]), to(c[1]), to(c[2]));
                (p.0 as u16 + p.1 as u16 + p.2 as u16 > 12).then_some(p)
            })
            .collect()
    }

    /// Whether anything brighter than black was drawn at (x, y).
    pub fn lit(&self, x: usize, y: usize) -> bool {
        let c = self.col[y * self.w + x];
        c[0] + c[1] + c[2] > 0.01
    }
}

/// The part of the line a→b inside 0..w × 0..h (a pixel's margin), as a range of t.
fn clip_to(a: S3, b: S3, w: f32, h: f32) -> Option<(f32, f32)> {
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    let d = [b[0] - a[0], b[1] - a[1]];
    for (p, q) in [
        (-d[0], a[0] + 1.0),
        (d[0], w + 1.0 - a[0]),
        (-d[1], a[1] + 1.0),
        (d[1], h + 1.0 - a[1]),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_behind_a_face_is_hidden_one_in_front_shows() {
        let mut c = Canvas::new(20, 20);
        // A face at depth 2 (1/depth 0.5) covering the middle.
        c.tri([[0.0, 0.0, 0.5], [20.0, 0.0, 0.5], [0.0, 20.0, 0.5]], None);
        c.tri(
            [[20.0, 0.0, 0.5], [20.0, 20.0, 0.5], [0.0, 20.0, 0.5]],
            None,
        );
        c.line([0.0, 5.0, 0.25], [19.0, 5.0, 0.25], 0.0, |_| [1.0; 3]);
        assert!(!c.lit(10, 5), "behind");
        c.line([0.0, 10.0, 0.5], [19.0, 10.0, 0.5], 0.0, |_| [1.0; 3]);
        assert!(c.lit(10, 10), "on the face");
        c.line([0.0, 15.0, 1.0], [19.0, 15.0, 1.0], 0.0, |_| [1.0; 3]);
        assert!(c.lit(10, 15), "in front");
        c.line([0.0, 7.0, 0.25], [19.0, 7.0, 0.25], 0.5, |_| [1.0; 3]);
        assert!(c.lit(10, 7), "hidden lines at half");
    }

    #[test]
    fn finish_drops_near_black() {
        let mut c = Canvas::new(4, 1);
        c.dot(0.0, 0.0, [0.001; 3]);
        c.dot(1.0, 0.0, [0.5; 3]);
        let p = c.finish(1.0);
        assert_eq!(p[0], None);
        assert_eq!(p[1], Some((127, 127, 127)));
        assert_eq!(c.finish(4.0)[1], Some((255, 255, 255)));
    }

    #[test]
    fn a_long_line_mostly_off_the_grid_still_draws_its_visible_part() {
        let mut c = Canvas::new(40, 20);
        // Thousands of px long, crossing the grid diagonally.
        c.line([-5000.0, -1245.0, 1.0], [5000.0, 1255.0, 1.0], 0.0, |_| {
            [1.0; 3]
        });
        let lit = (0..40).filter(|&x| (0..20).any(|y| c.lit(x, y))).count();
        assert!(lit >= 38, "{lit}");
        // Wholly off the grid: nothing, and no panic.
        c.reset(40, 20);
        c.line([-500.0, -5.0, 1.0], [-100.0, -50.0, 1.0], 0.0, |_| [1.0; 3]);
        assert!((0..40).all(|x| (0..20).all(|y| !c.lit(x, y))));
    }

    #[test]
    fn reset_clears_and_resizes() {
        let mut c = Canvas::new(8, 4);
        c.tri(
            [[0.0, 0.0, 0.5], [8.0, 0.0, 0.5], [0.0, 4.0, 0.5]],
            Some([1.0; 3]),
        );
        assert!(c.lit(1, 1));
        c.reset(6, 3);
        assert_eq!((c.w, c.h), (6, 3));
        assert!(c.finish(1.0).iter().all(|p| p.is_none()));
        // The depth buffer is clear too: a far line shows where the face was.
        c.line([0.0, 1.0, 0.1], [5.0, 1.0, 0.1], 0.0, |_| [1.0; 3]);
        assert!(c.lit(1, 1));
    }
}
