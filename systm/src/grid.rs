//! Tiles in a box: `n` small panes (one per core, say) in an even grid: every tile the same
//! size, full rows where possible, and the grid centred with the spare cells as margins.

use rammi::colors::Resolved;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::graph::{self, Scale};
use crate::history::History;

/// Blank columns between neighbouring tiles. Rows have none: a tile's label row keeps
/// them apart.
pub const GAP: u16 = 1;
/// Smallest tile that still reads as a graph with a label; full rows are preferred down
/// to this size.
const MIN_TILE: (u16, u16) = (6, 3);

/// Columns and rows of tiles for `n` tiles in `w` × `h` cells; `None` when they can't
/// all get a cell.
pub fn layout(n: usize, w: u16, h: u16) -> Option<(u16, u16)> {
    if n == 0 {
        return None;
    }
    let mut best = None;
    for cols in 1..=n.min(w as usize) as u16 {
        let rows = n.div_ceil(cols as usize);
        if rows > h as usize {
            continue;
        }
        let rows = rows as u16;
        let Some(free) = w.checked_sub(GAP * (cols - 1)) else {
            break;
        };
        let (tw, th) = (free / cols, h / rows);
        if tw == 0 || th == 0 {
            continue;
        }
        // Full rows first (when the tiles stay legible), then the shorter side in half
        // cells (a cell is about twice as tall as it is wide), then fewest empty slots,
        // then the tile's area.
        let waste = (cols as usize * rows as usize - n) as i64;
        let even = waste == 0 && tw >= MIN_TILE.0 && th >= MIN_TILE.1;
        let score = (even, tw.min(2 * th), -waste, tw as u32 * th as u32);
        if best.is_none_or(|(b, _): ((bool, u16, i64, u32), _)| score > b) {
            best = Some((score, (cols, rows)));
        }
    }
    best.map(|(_, cr)| cr)
}

/// The tiles' areas, row by row: all the same size, the grid centred in `area` with the
/// spare cells split into margins around it (letterboxed), so the columns stay straight.
pub fn tiles(area: Rect, n: usize) -> Vec<Rect> {
    let Some((cols, rows)) = layout(n, area.width, area.height) else {
        return Vec::new();
    };
    let tw = (area.width - GAP * (cols - 1)) / cols;
    let th = area.height / rows;
    let used_w = tw * cols + GAP * (cols - 1);
    let x0 = area.x + (area.width - used_w) / 2;
    let y0 = area.y + (area.height - th * rows) / 2;
    (0..n as u16)
        .map(|k| {
            let (i, j) = (k % cols, k / cols);
            Rect {
                x: x0 + i * (tw + GAP),
                y: y0 + j * th,
                width: tw,
                height: th,
            }
        })
        .collect()
}

/// One tile per series: `label  45%` over the series' own graph (just the % when the tile
/// is narrow, just the graph when it's one row). Fractions, 0-1; `value_style` colors the
/// % by the newest value. False when the tiles don't fit.
pub fn draw(
    buf: &mut Buffer,
    area: Rect,
    series: &[(String, &History)],
    style: graph::Style,
    colors: &Resolved,
    label_style: Style,
    value_style: impl Fn(f64) -> Style,
) -> bool {
    let rects = tiles(area, series.len());
    if rects.is_empty() {
        return false;
    }
    for (tile, (label, hist)) in rects.iter().zip(series) {
        let mut g = *tile;
        if tile.height >= 2 {
            let v = hist.last().unwrap_or(0.0);
            let pct = format!("{:.0}%", v * 100.0);
            let w = tile.width as usize;
            if label.len() + 1 + pct.len() <= w {
                buf.set_string(tile.x, tile.y, label, label_style);
            }
            if pct.len() <= w {
                let x = tile.right() - pct.len() as u16;
                buf.set_string(x, tile.y, &pct, value_style(v));
            }
            g.y += 1;
            g.height -= 1;
        }
        let values = hist.recent(g.width as usize * 2);
        graph::draw(buf, g, &values, style, Scale::Fixed(1.0), colors);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(n: usize, w: u16, h: u16) -> Vec<Rect> {
        let area = Rect::new(3, 2, w, h);
        let t = tiles(area, n);
        assert_eq!(t.len(), n, "{n} tiles in {w}x{h}");
        for (a, r) in t.iter().enumerate() {
            assert!(r.width > 0 && r.height > 0, "{n} in {w}x{h}: {r:?}");
            assert_eq!(r.intersection(area), *r, "inside the box");
            for b in &t[a + 1..] {
                assert!(!r.intersects(*b), "{n} in {w}x{h}: {r:?} {b:?}");
            }
        }
        t
    }

    #[test]
    fn every_core_count_fits_the_usual_boxes() {
        // The cpu box's insides: medium, large, wide, and small tmux panes.
        for (w, h) in [(44, 10), (58, 16), (78, 10), (30, 6), (20, 4), (9, 2)] {
            // Most 1-cell tiles that fit: every other column.
            let room = (w as usize).div_ceil(2) * h as usize;
            for n in [1, 2, 4, 6, 8, 12, 16, 24, 64] {
                if n <= room {
                    check(n, w, h);
                } else {
                    assert_eq!(layout(n, w, h), None, "{n} in {w}x{h}");
                }
            }
        }
    }

    #[test]
    fn tiles_come_out_squarish() {
        assert_eq!(layout(1, 44, 10), Some((1, 1)));
        assert_eq!(layout(2, 44, 10), Some((2, 1)), "side by side, not stacked");
        assert_eq!(layout(4, 44, 10), Some((2, 2)));
        assert_eq!(
            layout(16, 44, 10),
            Some((6, 3)),
            "full rows would make tiles too narrow"
        );
        assert_eq!(layout(12, 44, 10), Some((4, 3)), "full rows when they fit");
        assert_eq!(layout(16, 58, 16), Some((4, 4)));
        assert_eq!(layout(16, 78, 10), Some((8, 2)));
        assert_eq!(layout(6, 44, 10), Some((3, 2)));
        assert_eq!(
            layout(64, 44, 10),
            Some((8, 8)),
            "too small for full rows: best fit"
        );
    }

    #[test]
    fn tiles_are_even_and_letterboxed() {
        for (n, w, h) in [
            (16, 44, 10),
            (16, 58, 16),
            (16, 78, 10),
            (12, 44, 10),
            (6, 30, 6),
            (5, 44, 10),
        ] {
            let area = Rect::new(3, 2, w, h);
            let t = check(n, w, h);
            let (tw, th) = (t[0].width, t[0].height);
            assert!(
                t.iter().all(|r| r.width == tw && r.height == th),
                "{n} in {w}x{h}: one size"
            );
            let (cols, rows) = layout(n, w, h).unwrap();
            let used = (tw * cols + GAP * (cols - 1), th * rows);
            let left = t[0].x - area.x;
            assert!(left == (w - used.0) / 2, "{n} in {w}x{h}: centred across");
            assert_eq!(
                t[0].y - area.y,
                (h - used.1) / 2,
                "{n} in {w}x{h}: centred down"
            );
            for r in &t {
                assert_eq!(
                    (r.x - t[0].x) % (tw + GAP),
                    0,
                    "{n} in {w}x{h}: straight columns"
                );
            }
        }
    }

    #[test]
    fn too_many_for_the_box_is_none() {
        assert_eq!(layout(0, 44, 10), None);
        assert_eq!(layout(64, 10, 3), None);
        assert!(tiles(Rect::new(0, 0, 10, 3), 64).is_empty());
        assert_eq!(layout(3, 5, 1), Some((3, 1)), "1-cell tiles with gaps");
        assert_eq!(layout(4, 5, 1), None);
    }
}
