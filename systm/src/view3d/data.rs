//! What the 3D views draw from: each lane's load easing toward its latest sample, the
//! samples kept for the shapes that recede, and falling peaks.

use std::collections::VecDeque;

/// The latest load per lane (a core, for the cpu box), and what's drawn: eased toward it so
/// a frame between samples moves smoothly.
#[derive(Debug, Default)]
pub struct Lanes {
    pub target: Vec<f32>,
    pub shown: Vec<f32>,
}

impl Lanes {
    pub fn set(&mut self, target: Vec<f32>) {
        if self.shown.len() != target.len() {
            self.shown = target.clone();
        }
        self.target = target;
    }

    /// Moves the drawn loads toward the latest by `dt` seconds.
    pub fn ease(&mut self, dt: f32) {
        let k = 1.0 - (-dt * 8.0).exp();
        for (s, t) in self.shown.iter_mut().zip(&self.target) {
            *s += (t - *s) * k;
        }
    }
}

/// Samples, newest first, a value per lane.
#[derive(Debug, Default)]
pub struct Snaps {
    pub rows: VecDeque<Vec<f32>>,
}

impl Snaps {
    pub fn new() -> Snaps {
        Snaps::default()
    }

    /// Keeps `keep` rows and one more (the row leaving at the back while the newest fades
    /// in). A change in the number of lanes starts over.
    pub fn push(&mut self, lanes: Vec<f32>, keep: usize) {
        if self.rows.front().is_some_and(|r| r.len() != lanes.len()) {
            self.rows.clear();
        }
        self.rows.push_front(lanes);
        self.rows.truncate(keep.max(1) + 1);
    }

    /// Row `k` back (0 newest), lane `l`; 0 past the history.
    pub fn at(&self, k: usize, l: usize) -> f32 {
        self.rows
            .get(k)
            .and_then(|r| r.get(l))
            .copied()
            .unwrap_or(0.0)
    }

    pub fn lanes(&self) -> usize {
        self.rows.front().map_or(0, Vec::len)
    }

    /// Peak caps for the first `rows` rows: each lane's cap holds the highest load and
    /// falls `fall` a row toward the front, over older rows.
    pub fn caps(&self, rows: usize, fall: f32) -> Vec<Vec<f32>> {
        let n = rows.min(self.rows.len());
        let lanes = self.lanes();
        let mut out = vec![vec![0.0; lanes]; n];
        for k in (0..n).rev() {
            for l in 0..lanes {
                let older = if k + 1 < n { out[k + 1][l] - fall } else { 0.0 };
                out[k][l] = self.at(k, l).max(older);
            }
        }
        out
    }
}

/// Peaks that hold the highest load and fall `FALL` a second.
#[derive(Debug, Default)]
pub struct Peaks {
    pub v: Vec<f32>,
}

/// How fast a peak falls, load per second.
pub const FALL: f32 = 0.35;

impl Peaks {
    pub fn update(&mut self, loads: &[f32], dt: f32) {
        if self.v.len() != loads.len() {
            self.v = loads.to_vec();
        }
        for (p, &l) in self.v.iter_mut().zip(loads) {
            *p = (*p - FALL * dt).max(l);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_keep_the_newest_first() {
        let mut s = Snaps::new();
        for v in [0.1, 0.2, 0.3, 0.4] {
            s.push(vec![v, v], 2);
        }
        assert_eq!(s.rows.len(), 3);
        assert_eq!(s.at(0, 1), 0.4);
        assert_eq!(s.at(5, 0), 0.0);
        s.push(vec![0.5], 2);
        assert_eq!(s.rows.len(), 1, "a new lane count starts over");
    }

    #[test]
    fn caps_hang_above_and_fall_over_older_rows() {
        let mut s = Snaps::new();
        for v in [0.9, 0.1, 0.1] {
            s.push(vec![v], 8);
        }
        let caps = s.caps(3, 0.2);
        assert_eq!(caps[2][0], 0.9);
        assert!((caps[1][0] - 0.7).abs() < 1e-6);
        assert!((caps[0][0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn lanes_ease_and_peaks_fall() {
        let mut l = Lanes::default();
        l.set(vec![0.0]);
        l.set(vec![1.0]);
        l.ease(0.1);
        assert!(l.shown[0] > 0.3 && l.shown[0] < 1.0);
        let mut p = Peaks::default();
        p.update(&[1.0], 0.0);
        p.update(&[0.0], 1.0);
        assert!((p.v[0] - (1.0 - FALL)).abs() < 1e-6);
    }
}
