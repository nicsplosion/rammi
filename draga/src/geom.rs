//! Rectangle math: moving, resizing from a corner, and snapping to guides.

/// Logical px relative to the output.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    pub fn corners(&self) -> [(Corner, f64, f64); 4] {
        [
            (Corner::TopLeft, self.x, self.y),
            (Corner::TopRight, self.right(), self.y),
            (Corner::BottomLeft, self.x, self.bottom()),
            (Corner::BottomRight, self.right(), self.bottom()),
        ]
    }

    fn rounded(self) -> Rect {
        Rect {
            x: self.x.round(),
            y: self.y.round(),
            w: self.w.round(),
            h: self.h.round(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub fn left(self) -> bool {
        matches!(self, Corner::TopLeft | Corner::BottomLeft)
    }

    pub fn top(self) -> bool {
        matches!(self, Corner::TopLeft | Corner::TopRight)
    }
}

/// Lines a rectangle's edges or center snap to, per axis.
#[derive(Clone, Debug, Default)]
pub struct Guides {
    edges: [Vec<f64>; 2],
    centers: [Vec<f64>; 2],
    output: (f64, f64),
    others: Vec<Rect>,
}

/// An alignment to show: a line at `at` across `axis` (0: a vertical line at an x, 1: a
/// horizontal one at a y), from `from` to `to` along the other axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub axis: usize,
    pub at: f64,
    pub from: f64,
    pub to: f64,
    /// On the rect's right or bottom edge: its last px is just before `at`.
    pub far: bool,
}

/// The most lines `Guides::aligned` gives: the low edge, center and high edge of each axis.
pub const MAX_LINES: usize = 6;

impl Guides {
    /// Output edges (inset by `gap`) and center, plus the edges of `others`, both flush
    /// and `gap` away.
    pub fn new(output: (f64, f64), others: &[Rect], gap: f64) -> Guides {
        let mut g = Guides {
            output,
            others: others.to_vec(),
            ..Guides::default()
        };
        for (axis, size) in [output.0, output.1].into_iter().enumerate() {
            g.edges[axis].extend([gap, size - gap]);
            g.centers[axis].push(size / 2.0);
        }
        for r in others {
            for (axis, (lo, hi)) in [(r.x, r.right()), (r.y, r.bottom())]
                .into_iter()
                .enumerate()
            {
                g.edges[axis].extend([lo, hi, lo - gap, hi + gap]);
                g.centers[axis].push((lo + hi) / 2.0);
            }
        }
        g
    }

    /// The lines `r` is on: an edge in line with another rect's edge, its center with
    /// another's or the output's. Each line runs through every rect it aligns, or across
    /// the whole output for the output's center. Rects `gap` apart get none: nothing lines up.
    pub fn aligned(&self, r: Rect) -> Vec<Line> {
        // Placed rects are whole px, so a center can be half a px off its target.
        const EDGE: f64 = 0.01;
        const CENTER: f64 = 0.51;
        let mut lines = Vec::new();
        for axis in 0..2 {
            let span = |r: &Rect, axis: usize| match axis {
                0 => (r.x, r.right()),
                _ => (r.y, r.bottom()),
            };
            let (lo, hi) = span(&r, axis);
            let own = span(&r, 1 - axis);
            let extend = |(from, to): (f64, f64), o: &Rect| {
                let (a, b) = span(o, 1 - axis);
                (from.min(a), to.max(b))
            };
            for (edge, far) in [(lo, false), (hi, true)] {
                let on: Vec<&Rect> = (self.others.iter())
                    .filter(|o| {
                        let (a, b) = span(o, axis);
                        (a - edge).abs() < EDGE || (b - edge).abs() < EDGE
                    })
                    .collect();
                if !on.is_empty() {
                    let (from, to) = on.into_iter().fold(own, extend);
                    lines.push(Line {
                        axis,
                        at: edge,
                        from,
                        to,
                        far,
                    });
                }
            }
            let mid = (lo + hi) / 2.0;
            let (size, length) = match axis {
                0 => self.output,
                _ => (self.output.1, self.output.0),
            };
            let on: Vec<&Rect> = (self.others.iter())
                .filter(|o| {
                    let (a, b) = span(o, axis);
                    ((a + b) / 2.0 - mid).abs() < CENTER
                })
                .collect();
            let across = (size / 2.0 - mid).abs() < CENTER;
            if across || !on.is_empty() {
                let (from, to) = if across {
                    (0.0, length)
                } else {
                    on.into_iter().fold(own, extend)
                };
                lines.push(Line {
                    axis,
                    at: mid,
                    from,
                    to,
                    far: false,
                });
            }
        }
        lines
    }

    /// The smallest shift along `axis` that lines up an edge with an edge guide or the
    /// center with a center guide; the edge wins a tie.
    fn shift_rect(&self, axis: usize, lo: f64, hi: f64, threshold: f64) -> Option<f64> {
        let edge = Guides::shift(&[lo, hi], &self.edges[axis], threshold);
        let center = Guides::shift(&[(lo + hi) / 2.0], &self.centers[axis], threshold);
        match (edge, center) {
            (Some(e), Some(c)) if c.abs() < e.abs() => Some(c),
            (e, c) => e.or(c),
        }
    }

    /// Smallest shift (within `threshold`) that puts one of `points` on one of `targets`.
    fn shift(points: &[f64], targets: &[f64], threshold: f64) -> Option<f64> {
        points
            .iter()
            .flat_map(|p| targets.iter().map(move |t| t - p))
            .filter(|d| d.abs() <= threshold)
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
    }
}

pub struct Limits {
    /// Output size; the rect stays inside it.
    pub output: (f64, f64),
    pub min: (f64, f64),
    /// Snap distance in logical px; `None` turns snapping off.
    pub snap: Option<f64>,
    /// Resize in whole steps (width, height): sizes are multiples of the step, rounded up
    /// to whole px, and don't snap to guides.
    pub step: Option<(f64, f64)>,
}

/// `r` shifted by `(dx, dy)`, snapped by its edges or center, kept on the output.
pub fn moved(r: Rect, dx: f64, dy: f64, guides: &Guides, lim: &Limits) -> Rect {
    let mut m = Rect {
        x: r.x + dx,
        y: r.y + dy,
        ..r
    };
    if let Some(t) = lim.snap {
        let x = guides.shift_rect(0, m.x, m.right(), t);
        let y = guides.shift_rect(1, m.y, m.bottom(), t);
        m.x += x.unwrap_or(0.0);
        m.y += y.unwrap_or(0.0);
    }
    m.x = m.x.clamp(0.0, (lim.output.0 - m.w).max(0.0));
    m.y = m.y.clamp(0.0, (lim.output.1 - m.h).max(0.0));
    m.rounded()
}

/// `r` with `corner` dragged by `(dx, dy)`; the opposite corner stays put.
pub fn resized(r: Rect, corner: Corner, dx: f64, dy: f64, guides: &Guides, lim: &Limits) -> Rect {
    let (x0, x1) = resize_axis(
        r.x,
        r.right(),
        dx,
        corner.left(),
        &guides.edges[0],
        lim.output.0,
        lim.min.0,
        lim.snap,
        lim.step.map(|s| s.0),
    );
    let (y0, y1) = resize_axis(
        r.y,
        r.bottom(),
        dy,
        corner.top(),
        &guides.edges[1],
        lim.output.1,
        lim.min.1,
        lim.snap,
        lim.step.map(|s| s.1),
    );
    Rect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    }
    .rounded()
}

/// One axis of a resize: moves the low or high edge, snaps it, then applies the minimum
/// size and the output bounds.
#[allow(clippy::too_many_arguments)]
fn resize_axis(
    lo: f64,
    hi: f64,
    d: f64,
    low_edge: bool,
    targets: &[f64],
    size: f64,
    min: f64,
    snap: Option<f64>,
    step: Option<f64>,
) -> (f64, f64) {
    if let Some(step) = step.filter(|s| *s > 0.0) {
        let len = if low_edge { hi - (lo + d) } else { hi + d - lo };
        let room = if low_edge { hi } else { size - lo };
        // A tiny tolerance keeps n × step from rounding up past a whole step.
        let px = |n: f64| (n * step - 1e-6).ceil();
        let fewest = (min / step - 1e-9).ceil().max(1.0);
        let most = (1..)
            .map(f64::from)
            .take_while(|&n| px(n) <= room)
            .last()
            .unwrap_or(fewest);
        let n = (len / step).round().clamp(fewest, most.max(fewest));
        let len = px(n);
        return if low_edge {
            (hi - len, hi)
        } else {
            (lo, lo + len)
        };
    }
    let mut edge = if low_edge { lo + d } else { hi + d };
    if let Some(t) = snap {
        edge += Guides::shift(&[edge], targets, t).unwrap_or(0.0);
    }
    if low_edge {
        (edge.clamp(0.0, (hi - min).max(0.0)), hi)
    } else {
        (lo, edge.clamp((lo + min).min(size), size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUT: (f64, f64) = (1000.0, 600.0);

    fn lim(snap: Option<f64>) -> Limits {
        Limits {
            output: OUT,
            min: (100.0, 50.0),
            snap,
            step: None,
        }
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn moves_and_stays_on_the_output() {
        let g = Guides::new(OUT, &[], 0.0);
        assert_eq!(
            moved(rect(100.0, 100.0, 200.0, 80.0), 30.0, -20.0, &g, &lim(None)),
            rect(130.0, 80.0, 200.0, 80.0)
        );
        assert_eq!(
            moved(
                rect(100.0, 100.0, 200.0, 80.0),
                -500.0,
                900.0,
                &g,
                &lim(None)
            ),
            rect(0.0, 520.0, 200.0, 80.0)
        );
    }

    #[test]
    fn snaps_edges_to_the_output_and_others() {
        let g = Guides::new(OUT, &[rect(500.0, 300.0, 100.0, 100.0)], 10.0);
        // Left edge 6 px from the output's inset edge (10).
        let r = moved(
            rect(100.0, 200.0, 200.0, 80.0),
            -84.0,
            0.0,
            &g,
            &lim(Some(8.0)),
        );
        assert_eq!(r.x, 10.0);
        // Right edge lands 10 px left of the other rect.
        let r = moved(
            rect(100.0, 100.0, 200.0, 80.0),
            185.0,
            0.0,
            &g,
            &lim(Some(8.0)),
        );
        assert_eq!(r.right(), 490.0);
        // Snapping off: no pull.
        let r = moved(rect(100.0, 200.0, 200.0, 80.0), -84.0, 0.0, &g, &lim(None));
        assert_eq!(r.x, 16.0);
    }

    #[test]
    fn lines_run_through_the_rects_they_align() {
        let rect = |x, y, w, h| Rect { x, y, w, h };
        let others = [
            rect(100.0, 100.0, 200.0, 50.0),
            rect(700.0, 400.0, 60.0, 80.0),
        ];
        let g = Guides::new((1000.0, 800.0), &others, 0.0);
        // The left edges line up, nothing else.
        assert_eq!(
            g.aligned(rect(100.0, 300.0, 90.0, 40.0)),
            [Line {
                axis: 0,
                at: 100.0,
                from: 100.0,
                to: 340.0,
                far: false
            }]
        );
        // Centers, one above the other; an odd width leaves half a px.
        assert_eq!(
            g.aligned(rect(150.0, 300.0, 101.0, 40.0)),
            [Line {
                axis: 0,
                at: 200.5,
                from: 100.0,
                to: 340.0,
                far: false
            }]
        );
        // The output's center goes all the way across.
        assert_eq!(
            g.aligned(rect(450.0, 600.0, 100.0, 40.0)),
            [Line {
                axis: 0,
                at: 500.0,
                from: 0.0,
                to: 800.0,
                far: false
            }]
        );
        assert_eq!(g.aligned(rect(333.0, 600.0, 100.0, 41.0)), []);
        // The right edges.
        let l = g.aligned(rect(210.0, 300.0, 90.0, 40.0));
        assert!(l.len() == 1 && l[0].at == 300.0 && l[0].far);
        // The same rect: every line of both axes, and never more than there are surfaces.
        assert_eq!(g.aligned(others[0]).len(), MAX_LINES);
    }

    #[test]
    fn the_nearest_of_edge_and_center_wins() {
        let other = Rect {
            x: 400.0,
            y: 0.0,
            w: 200.0,
            h: 50.0,
        };
        let g = Guides::new((2000.0, 800.0), &[other], 0.0);
        let r = Rect {
            x: 0.0,
            y: 200.0,
            w: 190.0,
            h: 40.0,
        };
        // Center 2 px off, the left edge 7 px off.
        let m = moved(r, 407.0, 0.0, &g, &lim(Some(12.0)));
        assert_eq!(m.x + m.w / 2.0, 500.0);
    }

    #[test]
    fn snaps_the_center() {
        let g = Guides::new(OUT, &[], 0.0);
        let r = moved(
            rect(100.0, 100.0, 200.0, 80.0),
            295.0,
            0.0,
            &g,
            &lim(Some(8.0)),
        );
        assert_eq!(r.x + r.w / 2.0, 500.0);
    }

    #[test]
    fn resizes_from_each_corner() {
        let g = Guides::new(OUT, &[], 0.0);
        let r = rect(200.0, 200.0, 300.0, 100.0);
        assert_eq!(
            resized(r, Corner::BottomRight, 50.0, 20.0, &g, &lim(None)),
            rect(200.0, 200.0, 350.0, 120.0)
        );
        assert_eq!(
            resized(r, Corner::TopLeft, -50.0, -20.0, &g, &lim(None)),
            rect(150.0, 180.0, 350.0, 120.0)
        );
        assert_eq!(
            resized(r, Corner::TopRight, -10.0, 10.0, &g, &lim(None)),
            rect(200.0, 210.0, 290.0, 90.0)
        );
        assert_eq!(
            resized(r, Corner::BottomLeft, 10.0, -10.0, &g, &lim(None)),
            rect(210.0, 200.0, 290.0, 90.0)
        );
    }

    #[test]
    fn resize_keeps_the_minimum_and_the_far_corner() {
        let g = Guides::new(OUT, &[], 0.0);
        let r = rect(200.0, 200.0, 300.0, 100.0);
        assert_eq!(
            resized(r, Corner::TopLeft, 900.0, 900.0, &g, &lim(None)),
            rect(400.0, 250.0, 100.0, 50.0)
        );
        assert_eq!(
            resized(r, Corner::BottomRight, 2000.0, 2000.0, &g, &lim(None)),
            rect(200.0, 200.0, 800.0, 400.0)
        );
    }

    #[test]
    fn resize_snaps_the_moving_edge() {
        let g = Guides::new(OUT, &[], 20.0);
        let r = resized(
            rect(200.0, 200.0, 300.0, 100.0),
            Corner::BottomRight,
            475.0,
            0.0,
            &g,
            &lim(Some(8.0)),
        );
        assert_eq!(r.right(), 980.0);
        assert_eq!(r.x, 200.0);
    }

    #[test]
    fn resize_in_steps_gives_whole_steps_rounded_up() {
        let g = Guides::new(OUT, &[], 20.0);
        let lim = Limits {
            step: Some((25.0 / 3.0, 55.0 / 3.0)),
            ..lim(Some(8.0))
        };
        let r = rect(100.0, 100.0, 542.0, 92.0);
        // +30 px is 3.6 steps: rounds to 4 more columns, 69 × 8.33 = 575 → 575.
        let w = resized(r, Corner::BottomRight, 30.0, 0.0, &g, &lim);
        assert_eq!((w.x, w.w, w.h), (100.0, 575.0, 92.0));
        // From the left, the right edge stays.
        let l = resized(r, Corner::TopLeft, -9.0, 19.0, &g, &lim);
        assert_eq!(l.right(), 642.0);
        assert_eq!((l.w, l.h), (550.0, 74.0));
        // Never below the minimum (100 → 12 steps), never past the output.
        let tiny = resized(r, Corner::BottomRight, -900.0, -900.0, &g, &lim);
        assert_eq!((tiny.w, tiny.h), (100.0, 55.0));
        let huge = resized(r, Corner::BottomRight, 5000.0, 5000.0, &g, &lim);
        assert!(huge.right() <= OUT.0 && huge.bottom() <= OUT.1);
        assert_eq!(huge.w, 900.0, "108 whole steps fill the 900 px to the edge");
    }
}
