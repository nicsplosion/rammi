//! Solid buttons for the frame's corners (`≡`, `✥`, `✖`): a filled rounded chip with the icon cut
//! out of it, drawn as a picture placed over the text so it stays solid over anything,
//! pictures included. Where there are no pictures the shell draws the same colors as a cell
//! background instead.

use crate::color::Rgb;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// `≡`: three bars.
    Menu,
    /// `✥`: a cross with an arrowhead on each arm.
    Move,
    /// `✖`: two crossed diagonal bars.
    Close,
}

/// Samples per pixel along each axis, for smooth edges.
const SS: usize = 4;

/// RGBA pixels (`w`×`h`) of a chip filling the cell: `bg` with the icon in `fg`.
pub fn pixels(icon: Icon, w: usize, h: usize, bg: Rgb, fg: Rgb) -> Vec<u8> {
    let (wf, hf) = (w as f64, h as f64);
    // Squarer than the cell: a cell is about twice as tall as it is wide.
    let ch = hf.min(wf * 1.5);
    let top = (hf - ch) / 2.0;
    let radius = wf.min(ch) * 0.3;
    let side = wf.min(ch);
    let (cx, cy) = (wf / 2.0, hf / 2.0);
    let t = (side * 0.12).max(1.0);
    let in_chip = |x: f64, y: f64| rounded(x, y, (0.0, top, wf, top + ch), radius);
    let in_icon = |x: f64, y: f64| match icon {
        Icon::Menu => {
            let half = side * 0.32;
            let gap = side * 0.22;
            (x - cx).abs() <= half
                && [-gap, 0.0, gap]
                    .iter()
                    .any(|dy| (y - (cy + dy)).abs() <= t / 2.0)
        }
        Icon::Close => {
            let arm = side * 0.3;
            let (dx, dy) = (x - cx, y - cy);
            let along = dx.abs().max(dy.abs());
            // Distance from each diagonal through the middle.
            let off = ((dx - dy).abs()).min((dx + dy).abs()) / std::f64::consts::SQRT_2;
            along <= arm && off <= t * 0.6
        }
        Icon::Move => {
            let arm = side * 0.36;
            let head = t * 1.6;
            let bar = ((x - cx).abs() <= t / 2.0 && (y - cy).abs() <= arm)
                || ((y - cy).abs() <= t / 2.0 && (x - cx).abs() <= arm);
            // Each arrowhead: a triangle pointing out, its tip at the arm's end.
            let tip = |along: f64, across: f64| {
                let back = arm - along;
                (0.0..=head).contains(&back) && across.abs() <= back * 0.9
            };
            bar || tip(y - cy, x - cx)
                || tip(cy - y, x - cx)
                || tip(x - cx, y - cy)
                || tip(cx - x, y - cy)
        }
    };
    let mut out = Vec::with_capacity(w * h * 4);
    for py in 0..h {
        for px in 0..w {
            let (mut chip, mut ico) = (0usize, 0usize);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = px as f64 + (sx as f64 + 0.5) / SS as f64;
                    let y = py as f64 + (sy as f64 + 0.5) / SS as f64;
                    if in_chip(x, y) {
                        chip += 1;
                        if in_icon(x, y) {
                            ico += 1;
                        }
                    }
                }
            }
            let n = (SS * SS) as f64;
            let f = ico as f64 / chip.max(1) as f64;
            let mix = |a: u8, b: u8| (a as f64 * (1.0 - f) + b as f64 * f).round() as u8;
            out.extend([
                mix(bg.0, fg.0),
                mix(bg.1, fg.1),
                mix(bg.2, fg.2),
                (chip as f64 / n * 255.0).round() as u8,
            ]);
        }
    }
    out
}

/// Whether (`x`, `y`) is inside the rectangle `(left, top, right, bottom)` with corners
/// rounded by `r`.
fn rounded(x: f64, y: f64, (l, t, r_, b): (f64, f64, f64, f64), r: f64) -> bool {
    if x < l || x > r_ || y < t || y > b {
        return false;
    }
    let cx = x.clamp(l + r, r_ - r);
    let cy = y.clamp(t + r, b - r);
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(p: &[u8], w: usize, x: usize, y: usize) -> [u8; 4] {
        let i = (y * w + x) * 4;
        [p[i], p[i + 1], p[i + 2], p[i + 3]]
    }

    #[test]
    fn a_chip_is_solid_with_the_icon_in_its_middle_and_clear_corners() {
        let (w, h) = (20, 40);
        let (bg, fg) = ((200, 100, 50), (10, 10, 10));
        for icon in [Icon::Menu, Icon::Move, Icon::Close] {
            let p = pixels(icon, w, h, bg, fg);
            assert_eq!(p.len(), w * h * 4);
            assert_eq!(
                at(&p, w, w / 2, h / 2),
                [10, 10, 10, 255],
                "{icon:?} middle"
            );
            assert_eq!(at(&p, w, 0, 0)[3], 0, "{icon:?} corner is clear");
            // Between the icon and the edge: the chip's color, opaque.
            assert_eq!(at(&p, w, 1, h / 2), [200, 100, 50, 255], "{icon:?} edge");
        }
    }
}
