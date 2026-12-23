//! Rasterizes the registration marks around the rectangle being placed.

/// Logical px around the rectangle reserved for the marks.
pub const MARGIN: f64 = 22.0;
pub const RING_RADIUS: f64 = 7.0;
const ARM: f64 = 14.0;
const STROKE: f64 = 1.5;
const HALO: f64 = 3.5;
const OUTLINE: f64 = 1.0;
const OUTLINE_ALPHA: f64 = 0.4;
const HALO_ALPHA: f64 = 0.55;

pub type Rgb = (u8, u8, u8);

pub fn parse_color(s: &str) -> Result<Rgb, String> {
    let h = s.trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("x"), 16);
    match (h.len(), byte(0), byte(2), byte(4)) {
        (6, Ok(r), Ok(g), Ok(b)) => Ok((r, g, b)),
        _ => Err(format!("expected a color like #e6500a, got {s:?}")),
    }
}

/// Logical size of the marks surface for a `w`×`h` rectangle.
pub fn surface_size(w: f64, h: f64) -> (f64, f64) {
    (w + 2.0 * MARGIN, h + 2.0 * MARGIN)
}

/// Fills `canvas` (premultiplied ARGB8888, `width`×`height` px, rendered at `scale`)
/// with four registration marks centered on the corners of a `w`×`h` rectangle, plus
/// a faint outline of the rectangle. Only the pixels near the marks and the outline
/// are computed, so redrawing while resizing stays cheap.
pub fn draw(canvas: &mut [u8], width: u32, height: u32, scale: f64, w: f64, h: f64, color: Rgb) {
    canvas.fill(0);
    let (x0, y0, x1, y1) = (MARGIN, MARGIN, MARGIN + w, MARGIN + h);
    let reach = ARM + HALO;
    let mut regions = Vec::with_capacity(8);
    for (cx, cy) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
        regions.push((cx - reach, cy - reach, cx + reach, cy + reach));
    }
    regions.extend([
        (x0, y0 - 1.0, x1, y0 + 1.0),
        (x0, y1 - 1.0, x1, y1 + 1.0),
        (x0 - 1.0, y0, x0 + 1.0, y1),
        (x1 - 1.0, y0, x1 + 1.0, y1),
    ]);
    let to_px = |v: f64, max: u32| ((v * scale).floor().max(0.0) as u32).min(max);
    for (ax, ay, bx, by) in regions {
        for py in to_px(ay, height)..to_px(by + 1.0, height) {
            for px in to_px(ax, width)..to_px(bx + 1.0, width) {
                let i = ((py * width + px) * 4) as usize;
                canvas[i..i + 4].copy_from_slice(&pixel(px, py, scale, w, h, color));
            }
        }
    }
}

fn pixel(px: u32, py: u32, scale: f64, w: f64, h: f64, color: Rgb) -> [u8; 4] {
    let (x0, y0, x1, y1) = (MARGIN, MARGIN, MARGIN + w, MARGIN + h);
    // Coverage of a stroke of half-width `hw` at distance `d`, antialiased over one device px.
    let cover = |d: f64, hw: f64| ((hw - d) * scale + 0.5).clamp(0.0, 1.0);
    let x = (px as f64 + 0.5) / scale;
    let y = (py as f64 + 0.5) / scale;

    // The quarter of each ring that lies over the window is drawn faint, like the outline.
    let inside = x > x0 && x < x1 && y > y0 && y < y1;
    let mut mark = f64::INFINITY;
    let mut faint_ring = f64::INFINITY;
    for (cx, cy) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
        let ring = ((x - cx).hypot(y - cy) - RING_RADIUS).abs();
        let horizontal = segment_distance(x, y, cx - ARM, cy, cx + ARM, cy);
        let vertical = segment_distance(x, y, cx, cy - ARM, cx, cy + ARM);
        mark = mark.min(horizontal).min(vertical);
        if inside {
            faint_ring = faint_ring.min(ring);
        } else {
            mark = mark.min(ring);
        }
    }
    let edge = [
        segment_distance(x, y, x0, y0, x1, y0),
        segment_distance(x, y, x0, y1, x1, y1),
        segment_distance(x, y, x0, y0, x0, y1),
        segment_distance(x, y, x1, y0, x1, y1),
    ]
    .into_iter()
    .fold(f64::INFINITY, f64::min)
    .min(faint_ring);

    let halo = cover(mark, HALO / 2.0) * HALO_ALPHA;
    let fg = cover(mark, STROKE / 2.0).max(cover(edge, OUTLINE / 2.0) * OUTLINE_ALPHA);
    // Color over a black halo, premultiplied.
    let a = fg + halo * (1.0 - fg);
    [
        (color.2 as f64 * fg).round() as u8,
        (color.1 as f64 * fg).round() as u8,
        (color.0 as f64 * fg).round() as u8,
        (a * 255.0).round() as u8,
    ]
}

fn segment_distance(x: f64, y: f64, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((x - ax) * dx + (y - ay) * dy) / len2).clamp(0.0, 1.0)
    };
    (x - (ax + t * dx)).hypot(y - (ay + t * dy))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colors() {
        assert_eq!(parse_color("#e6500a"), Ok((0xe6, 0x50, 0x0a)));
        assert_eq!(parse_color("ffffff"), Ok((255, 255, 255)));
        assert!(parse_color("#fff").is_err());
        assert!(parse_color("#gggggg").is_err());
    }

    #[test]
    fn marks_sit_on_the_corners() {
        let (w, h) = (100.0, 40.0);
        let (sw, sh) = surface_size(w, h);
        let (width, height) = (sw as u32, sh as u32);
        let mut canvas = vec![0; (width * height * 4) as usize];
        draw(&mut canvas, width, height, 1.0, w, h, (255, 255, 255));
        let alpha = |x: u32, y: u32| canvas[((y * width + x) * 4 + 3) as usize];
        let m = MARGIN as u32;
        assert!(alpha(m, m) > 128, "corner cross");
        assert!(alpha(m + 100, m + 40) > 128, "far corner cross");
        assert_eq!(alpha(m + 50, m + 20), 0, "center is clear");
        assert_eq!(alpha(0, 0), 0, "outside the marks is clear");
        let r = RING_RADIUS as u32;
        assert!(alpha(m - r, m) > 128, "ring outside the rect is solid");
        assert!(alpha(m + r, m + 1) < 128, "ring over the rect is faint");
    }
}
