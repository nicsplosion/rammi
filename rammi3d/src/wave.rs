//! Height-field ribbons: rows of values (one row per lane, e.g. per CPU core; oldest to
//! newest) as a 3D plane of ribbons or lines, for rendering with `render`.

use crate::mesh::{Mesh, V3};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Each core a ribbon: its top follows the load, a wall drops to the floor in front.
    Ribbons,
    /// Each core a thin raised line with a short wall: closest to a waveform.
    Lines,
}

impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Shape::Ribbons => "ribbons",
            Shape::Lines => "lines",
        }
    }
}

/// The plane: x -1..1 (oldest to newest), z -1..1 (first core at the back), height up to
/// `peak`. `fill`: share of each core's lane the ribbon takes (the rest is the gap).
pub fn mesh(hist: &[Vec<f32>], shape: Shape, fill: f32, peak: f32) -> Mesh {
    let mut verts: Vec<V3> = Vec::new();
    let mut vals = Vec::new();
    let mut tris = Vec::new();
    let n = hist.len().max(1);
    let lane = 2.0 / n as f32;
    let base = -0.35;
    for (c, h) in hist.iter().enumerate() {
        let t = h.len();
        if t < 2 {
            continue;
        }
        let zc = -1.0 + lane * (c as f32 + 0.5);
        let half = lane * fill / 2.0;
        let (zb, zf) = (zc - half, zc + half);
        let x = |i: usize| -1.0 + 2.0 * i as f32 / (t - 1) as f32;
        let y = |v: f32| base + v * peak;
        let floor = |v: f32| match shape {
            Shape::Ribbons => base,
            Shape::Lines => y(v) - 0.06,
        };
        let start = verts.len() as u32;
        // Per sample: top back, top front, bottom front.
        for (i, &v) in h.iter().enumerate() {
            verts.extend([[x(i), y(v), zb], [x(i), y(v), zf], [x(i), floor(v), zf]]);
            let bottom = if shape == Shape::Ribbons { 0.0 } else { v };
            vals.extend([v, v, bottom]);
        }
        for i in 0..t as u32 - 1 {
            let (a, b) = (start + 3 * i, start + 3 * (i + 1));
            tris.push([a, a + 1, b + 1]);
            tris.push([a, b + 1, b]);
            tris.push([a + 1, a + 2, b + 2]);
            tris.push([a + 1, b + 2, b + 1]);
        }
    }
    Mesh {
        verts,
        tris,
        vals: Some(vals),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_has_a_ribbon_per_core_inside_its_lane() {
        let hist = vec![vec![0.0, 0.5, 1.0]; 4];
        let m = mesh(&hist, Shape::Ribbons, 0.6, 0.8);
        assert_eq!(m.tris.len(), 4 * 2 * 4);
        assert_eq!(m.verts.len(), 4 * 3 * 3);
        // Core 0's ribbon stays in its lane (-1..-0.5) with gaps at both sides.
        let z: Vec<f32> = m.verts[..9].iter().map(|p| p[2]).collect();
        assert!(z.iter().all(|&z| z > -1.0 && z < -0.5));
        assert_eq!(m.vals.as_ref().unwrap().len(), m.verts.len());
    }
}
