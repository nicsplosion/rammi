//! History graphs in braille dots: one sample per dot column, the newest at the right,
//! colored along the gradient by height (like btop's). `mirror` is btop's up/down cpu
//! graph: one series grows up from a centre line, another down from it.

use rammi::color::Rgb;
use rammi::colors::Resolved;
use rammi::dots::Dots;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    /// The area under the curve.
    #[default]
    Filled,
    /// Just the curve.
    Line,
}

impl Style {
    pub const ALL: &[Style] = &[Style::Filled, Style::Line];

    pub fn name(self) -> &'static str {
        match self {
            Style::Filled => "filled",
            Style::Line => "line",
        }
    }
}

/// What the top of the graph means.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale {
    /// A known maximum, e.g. 1.0 for a fraction.
    Fixed(f64),
    /// The largest value shown rounded up to 1, 2 or 5 × 10ⁿ, but at least `floor` (so a
    /// quiet link isn't drawn as busy).
    Auto { floor: f64 },
    /// Logarithmic from `bottom` to `top`, so a trickle and a burst both show their shape
    /// (anything above zero gets a dot).
    Log { bottom: f64, top: f64 },
}

impl Scale {
    pub fn top(self, values: &[f64]) -> f64 {
        match self {
            Scale::Fixed(m) => m,
            Scale::Log { top, .. } => top,
            Scale::Auto { floor } => {
                let max = values
                    .iter()
                    .copied()
                    .filter(|v| v.is_finite())
                    .fold(floor, f64::max);
                crate::units::nice_ceil(max)
            }
        }
    }
}

/// Dot heights (0..=`h`) for the newest `w` values, right-aligned; `None` left of the
/// oldest sample. Anything above zero shows at least one dot.
pub fn heights(values: &[f64], w: usize, h: usize, scale: Scale) -> Vec<Option<usize>> {
    let values = &values[values.len().saturating_sub(w)..];
    let top = scale.top(values);
    let mut out = vec![None; w - values.len()];
    out.extend(values.iter().map(|&v| {
        if v.is_nan() || v <= 0.0 || top <= 0.0 {
            return Some(0);
        }
        let frac = match scale {
            Scale::Log { bottom, .. } if top > bottom && bottom > 0.0 => {
                ((v / bottom).ln() / (top / bottom).ln()).max(0.0)
            }
            _ => v / top,
        };
        let lit = (frac.clamp(0.0, 1.0) * h as f64).round() as usize;
        Some(lit.max(1))
    }));
    out
}

/// The graph as dots for an area of `cols` × `rows` cells.
pub fn dots(
    values: &[f64],
    cols: u16,
    rows: u16,
    style: Style,
    scale: Scale,
    colors: &Resolved,
) -> Dots {
    let (w, h) = (cols as usize * 2, rows as usize * 4);
    let mut d = Dots::new(w, h);
    if w == 0 || h == 0 {
        return d;
    }
    let color = |k: usize| Some(colors.gradient_at(k as f64 / (h - 1).max(1) as f64));
    let hs = heights(values, w, h, scale);
    let mut prev: Option<usize> = None;
    for (x, lit) in hs.iter().enumerate() {
        let Some(lit) = *lit else { continue };
        match style {
            Style::Filled => {
                for k in 0..lit {
                    d.set(x, h - 1 - k, color(k));
                }
            }
            Style::Line => {
                let at = lit.saturating_sub(1);
                let from = prev.unwrap_or(at);
                for k in at.min(from)..=at.max(from) {
                    d.set(x, h - 1 - k, color(k));
                }
                prev = Some(at);
            }
        }
    }
    d
}

/// Two graphs back to back around a centre line, `cols` cells wide: `upper` grows up over
/// `up` dot rows, `lower` grows down over the `down` rows below them. Each dot is colored
/// by its distance from the centre line, the gradient's start next to it and its end at
/// the outer edges, so peaks are the hottest (btop's `cpu_invert_lower`). `scales`: the
/// upper's and the lower's.
pub fn mirror(
    upper: &[f64],
    lower: &[f64],
    cols: u16,
    halves: (usize, usize),
    scales: [Scale; 2],
    colors: &Resolved,
) -> Dots {
    let g = |f: f64| colors.gradient_at(f);
    mirror_in(upper, lower, cols, halves, scales, [&g, &g])
}

/// The colors of a half, from its centre line (0) to its outer edge (1).
pub type Palette<'a> = &'a dyn Fn(f64) -> Rgb;

/// `mirror` with each half its own palette (upper, lower).
pub fn mirror_in(
    upper: &[f64],
    lower: &[f64],
    cols: u16,
    (up, down): (usize, usize),
    scales: [Scale; 2],
    palettes: [Palette<'_>; 2],
) -> Dots {
    let w = cols as usize * 2;
    let mut d = Dots::new(w, up + down);
    if w == 0 {
        return d;
    }
    for (values, half, below, scale, palette) in [
        (upper, up, false, scales[0], palettes[0]),
        (lower, down, true, scales[1], palettes[1]),
    ] {
        let shade = |k: usize| Some(palette(k as f64 / (half - 1).max(1) as f64));
        if half == 0 {
            continue;
        }
        for (x, lit) in heights(values, w, half, scale).iter().enumerate() {
            for k in 0..lit.unwrap_or(0) {
                let y = if below { up + k } else { up - 1 - k };
                d.set(x, y, shade(k));
            }
        }
    }
    d
}

/// `mirror` over `area` (`upper` and `lower` hold the newest two samples per column). With
/// a `label` and at least 3 rows, the middle row names the halves (btop's `user ▲▼ iowait`)
/// in `label_style` and each half gets the rows on its side.
#[allow(clippy::too_many_arguments)]
pub fn draw_mirror(
    buf: &mut Buffer,
    area: Rect,
    upper: &[f64],
    lower: &[f64],
    scales: [Scale; 2],
    label: Option<&str>,
    colors: &Resolved,
    label_style: ratatui::style::Style,
) {
    let label = label.filter(|_| area.height >= 3);
    let Some(label) = label else {
        let h = area.height as usize * 4;
        mirror(upper, lower, area.width, (h / 2, h - h / 2), scales, colors).draw(buf, area);
        return;
    };
    let up = area.height / 2;
    let down = area.height - 1 - up;
    let mid = area.y + up;
    mirror(upper, &[], area.width, (up as usize * 4, 0), scales, colors)
        .draw(buf, Rect { height: up, ..area });
    let below = Rect {
        y: mid + 1,
        height: down,
        ..area
    };
    mirror(
        &[],
        lower,
        area.width,
        (0, down as usize * 4),
        scales,
        colors,
    )
    .draw(buf, below);
    let label = rammi::frame::cut(label, area.width as usize);
    let w = unicode_width::UnicodeWidthStr::width(label.as_str()) as u16;
    buf.set_string(area.x + (area.width - w) / 2, mid, &label, label_style);
}

pub fn draw(
    buf: &mut Buffer,
    area: Rect,
    values: &[f64],
    style: Style,
    scale: Scale,
    colors: &Resolved,
) {
    dots(values, area.width, area.height, style, scale, colors).draw(buf, area);
}

/// `c` with its hue turned half way round (lightness and saturation kept): a second
/// series' colors that still sit with the scheme.
pub fn complement(c: Rgb) -> Rgb {
    let (r, g, b) = (c.0 as f64 / 255.0, c.1 as f64 / 255.0, c.2 as f64 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    // In HSL, turning the hue by 180° is reflecting each channel through max + min.
    let f = |v: f64| ((max + min - v).clamp(0.0, 1.0) * 255.0).round() as u8;
    (f(r), f(g), f(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXED: [Scale; 2] = [Scale::Fixed(1.0); 2];

    fn colors() -> Resolved {
        Resolved {
            border: (1, 1, 1),
            text: (2, 2, 2),
            accent: (3, 3, 3),
            alarm: (4, 4, 4),
            gradient: vec![(0, 0, 0), (255, 255, 255)],
        }
    }

    #[test]
    fn log_scale_shows_a_trickle_and_a_burst() {
        // 1K..1M over 6 dots: 10K is a third of the way, 1M the top, 100 B still a dot.
        let s = Scale::Log {
            bottom: 1e3,
            top: 1e6,
        };
        let hs = heights(&[100.0, 1e4, 1e5, 1e6], 4, 6, s);
        assert_eq!(hs, [Some(1), Some(2), Some(4), Some(6)]);
    }

    #[test]
    fn complement_turns_the_hue() {
        assert_eq!(complement((255, 128, 0)), (0, 127, 255), "orange to azure");
        assert_eq!(complement((40, 40, 40)), (40, 40, 40), "greys stay");
    }

    #[test]
    fn heights_scale_and_right_align() {
        let hs = heights(&[0.0, 0.01, 0.5, 1.0, 2.0], 6, 8, Scale::Fixed(1.0));
        assert_eq!(hs, [None, Some(0), Some(1), Some(4), Some(8), Some(8)]);
        let hs = heights(&[1.0, 2.0, 3.0, 4.0], 2, 4, Scale::Fixed(4.0));
        assert_eq!(hs, [Some(3), Some(4)], "only the newest that fit");
    }

    #[test]
    fn auto_scale_uses_the_largest_shown_or_the_floor() {
        assert_eq!(Scale::Auto { floor: 10.0 }.top(&[1.0, 4.0]), 10.0);
        assert_eq!(
            Scale::Auto { floor: 10.0 }.top(&[1.0, 40.0]),
            50.0,
            "a round top"
        );
        assert_eq!(Scale::Auto { floor: 10.0 }.top(&[f64::NAN]), 10.0);
        let hs = heights(&[25.0, 50.0], 2, 4, Scale::Auto { floor: 1.0 });
        assert_eq!(hs, [Some(2), Some(4)]);
        assert_eq!(heights(&[f64::NAN], 1, 4, Scale::Fixed(1.0)), [Some(0)]);
    }

    #[test]
    fn filled_lights_the_column_and_colors_by_height() {
        let d = dots(
            &[1.0, 0.5],
            1,
            1,
            Style::Filled,
            Scale::Fixed(1.0),
            &colors(),
        );
        assert_eq!((d.w, d.h), (2, 4));
        assert!((0..4).all(|y| d.get(0, y).is_some()));
        assert_eq!(d.get(1, 1), None);
        assert_eq!(d.get(1, 3), Some((0, 0, 0)), "bottom: the gradient's start");
        assert_eq!(d.get(0, 0), Some((255, 255, 255)), "top: its end");
    }

    #[test]
    fn line_joins_neighbouring_samples() {
        let d = dots(
            &[0.25, 1.0],
            1,
            1,
            Style::Line,
            Scale::Fixed(1.0),
            &colors(),
        );
        let lit = |x| (0..4).filter(|&y| d.get(x, y).is_some()).count();
        assert_eq!(
            (lit(0), lit(1)),
            (1, 4),
            "the jump is drawn as a vertical run"
        );
        assert!(d.get(0, 3).is_some());
    }

    #[test]
    fn mirror_grows_out_from_the_centre() {
        // 1 cell wide (2 samples), 2 cells tall: 4 dot rows up, 4 down.
        let d = mirror(&[0.0, 1.0], &[0.5, 0.25], 1, (4, 4), FIXED, &colors());
        assert_eq!((d.w, d.h), (2, 8));
        let lit = |x| {
            (0..8)
                .filter(|&y| d.get(x, y).is_some())
                .collect::<Vec<_>>()
        };
        assert_eq!(lit(0), [4, 5], "0% up, 50% down: two dots below the line");
        assert_eq!(lit(1), [0, 1, 2, 3, 4], "100% up, 25% down");
        let d = mirror(&[0.01], &[0.01], 1, (4, 4), FIXED, &colors());
        assert_eq!(
            (0..8)
                .filter(|&y| d.get(1, y).is_some())
                .collect::<Vec<_>>(),
            [3, 4],
            "any load shows a dot on each side of the line"
        );
    }

    #[test]
    fn mirror_colors_by_distance_from_the_centre() {
        let d = mirror(&[1.0], &[1.0], 1, (4, 4), FIXED, &colors());
        let start = (0, 0, 0);
        let end = (255, 255, 255);
        assert_eq!((d.get(1, 3), d.get(1, 4)), (Some(start), Some(start)));
        assert_eq!((d.get(1, 0), d.get(1, 7)), (Some(end), Some(end)));
        assert_eq!(d.get(1, 1), d.get(1, 6), "symmetric");
        assert_eq!(d.get(0, 0), None, "no sample there yet");
        let d = mirror(&[1.0], &[1.0], 1, (1, 3), FIXED, &colors());
        assert_eq!(d.get(1, 0), Some(start), "a one-dot half is all start");
        assert_eq!(d.get(1, 3), Some(end));
        let d = mirror(&[1.0], &[1.0], 1, (4, 0), FIXED, &colors());
        assert_eq!(d.h, 4, "just the upper half");
        let d = mirror(
            &[5.0],
            &[1.0],
            1,
            (4, 4),
            [Scale::Fixed(10.0), Scale::Fixed(1.0)],
            &colors(),
        );
        let lit: Vec<_> = (0..8).filter(|&y| d.get(1, y).is_some()).collect();
        assert_eq!(lit, [2, 3, 4, 5, 6, 7], "each half on its own scale");
    }

    #[test]
    fn empty_areas_draw_nothing() {
        let d = dots(&[1.0], 0, 3, Style::Filled, Scale::Fixed(1.0), &colors());
        assert_eq!(d.cells(), (0, 3));
    }
}
