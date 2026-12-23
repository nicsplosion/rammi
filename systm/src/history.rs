//! A fixed-size ring of samples, oldest first.

use std::collections::VecDeque;

#[derive(Clone, Debug, PartialEq)]
pub struct History {
    values: VecDeque<f64>,
    cap: usize,
}

impl History {
    pub fn new(cap: usize) -> History {
        History {
            values: VecDeque::with_capacity(cap),
            cap: cap.max(1),
        }
    }

    pub fn push(&mut self, v: f64) {
        if self.values.len() == self.cap {
            self.values.pop_front();
        }
        self.values.push_back(v);
    }

    pub fn last(&self) -> Option<f64> {
        self.values.back().copied()
    }

    /// The newest `n` values (fewer while filling), oldest first.
    pub fn recent(&self, n: usize) -> Vec<f64> {
        let skip = self.values.len().saturating_sub(n);
        self.values.iter().skip(skip).copied().collect()
    }
}

/// Points in a sample history: enough to fill the widest graph.
pub const SAMPLES: usize = 512;

/// A repeatable 0-1 curve for sample histories: a slow swell, ripples and now and then a
/// burst. `seed` sets one series apart from another.
pub fn wave(i: usize, seed: f64) -> f64 {
    let t = i as f64;
    let swell = 0.5 + 0.5 * (t * 0.11 + seed).sin();
    let ripple = (t * 0.47 + seed * 2.3).sin() + 0.6 * (t * 0.93 + seed * 5.1).sin();
    let burst = (t * 0.043 + seed * 1.7).sin().powi(12);
    (0.12 + 0.3 * swell + 0.06 * ripple + 0.5 * burst).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_the_oldest_when_full() {
        let mut h = History::new(3);
        assert!(h.last().is_none());
        for v in 1..=5 {
            h.push(v as f64);
        }
        assert_eq!(h.last(), Some(5.0));
        assert_eq!(h.recent(10), [3.0, 4.0, 5.0]);
        assert_eq!(h.recent(2), [4.0, 5.0]);
    }

    #[test]
    fn wave_is_varied_and_in_range() {
        let v: Vec<f64> = (0..SAMPLES).map(|i| wave(i, 0.0)).collect();
        assert!(v.iter().all(|x| (0.0..=1.0).contains(x)));
        let (lo, hi) = v
            .iter()
            .fold((1.0f64, 0.0f64), |(l, h), &x| (l.min(x), h.max(x)));
        assert!(lo < 0.2 && hi > 0.7, "{lo} {hi}");
        assert_ne!(wave(40, 0.0), wave(40, 1.0));
    }

    #[test]
    fn zero_capacity_keeps_one() {
        let mut h = History::new(0);
        h.push(1.0);
        h.push(2.0);
        assert_eq!(h.recent(5), [2.0]);
    }
}
