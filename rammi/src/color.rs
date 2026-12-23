//! RGB colors: parsing, hex, gradients.

use ratatui::style::Color;

pub type Rgb = (u8, u8, u8);

/// The inside of a widget's frame; the panel makes exactly this color translucent.
pub const FILL: Rgb = (0x01, 0x01, 0x01);
/// Unlit and secondary parts.
pub const DIM: Rgb = (0x40, 0x40, 0x40);

/// Color at `f` (0..1) along evenly spaced `stops`.
pub fn gradient_at(stops: &[Rgb], f: f64) -> Rgb {
    match stops {
        [] => (0, 0, 0),
        [c] => *c,
        _ => {
            let f = f.clamp(0.0, 1.0) * (stops.len() - 1) as f64;
            let i = (f as usize).min(stops.len() - 2);
            let (a, b, t) = (stops[i], stops[i + 1], f - i as f64);
            let lerp = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t).round() as u8;
            (lerp(a.0, b.0), lerp(a.1, b.1), lerp(a.2, b.2))
        }
    }
}

/// `n` stops sampled evenly from the gradient `stops` (one stop: its top color).
pub fn resample(stops: &[Rgb], n: usize) -> Vec<Rgb> {
    match n {
        0 => Vec::new(),
        1 => vec![gradient_at(stops, 1.0)],
        _ => (0..n)
            .map(|i| gradient_at(stops, i as f64 / (n - 1) as f64))
            .collect(),
    }
}

pub fn hsl(h: f64, s: f64, l: f64) -> Rgb {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to = |v: f64| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (to(r), to(g), to(b))
}

/// A color from typed or pasted text: `#rrggbb`, `rrggbb` or `#rgb`, possibly inside
/// other text (`color: #e6500a;`).
pub fn parse_color_text(text: &str) -> Option<Rgb> {
    let is_hex = |c: char| c.is_ascii_hexdigit();
    let t = text.trim();
    let bare = t.strip_prefix('#').unwrap_or(t);
    if bare.len() == 6 && bare.chars().all(is_hex) {
        return hex(&format!("#{bare}"));
    }
    for (i, _) in t.match_indices('#') {
        let run: String = t[i + 1..].chars().take_while(|c| is_hex(*c)).collect();
        match run.len() {
            6 => return hex(&format!("#{run}")),
            3 => {
                let long: String = run.chars().flat_map(|c| [c, c]).collect();
                return hex(&format!("#{long}"));
            }
            _ => {}
        }
    }
    None
}

pub fn to_hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

pub fn color(c: Rgb) -> Color {
    Color::Rgb(c.0, c.1, c.2)
}

/// `#rrggbb` → RGB.
pub fn hex(s: &str) -> Option<Rgb> {
    let s = s.strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(s.get(i..i + 2)?, 16).ok();
    Some((byte(0)?, byte(2)?, byte(4)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trips() {
        assert_eq!(hex("#e6500a"), Some((0xe6, 0x50, 0x0a)));
        assert_eq!(to_hex((0xe6, 0x50, 0x0a)), "#e6500a");
        assert_eq!(hex("e6500a"), None);
    }

    #[test]
    fn parses_typed_and_pasted_colors() {
        assert_eq!(parse_color_text("#e6500a"), Some((0xe6, 0x50, 0x0a)));
        assert_eq!(parse_color_text("  E6500A\n"), Some((0xe6, 0x50, 0x0a)));
        assert_eq!(parse_color_text("color: #f50;"), Some((0xff, 0x55, 0x00)));
        assert_eq!(
            parse_color_text("border #e6500a, text #eeeeee"),
            Some((0xe6, 0x50, 0x0a))
        );
        assert_eq!(parse_color_text("e650"), None);
        assert_eq!(parse_color_text("#zzzzzz"), None);
    }

    #[test]
    fn gradients_resample() {
        let g = [(0, 0, 0), (100, 100, 100), (200, 200, 200)];
        assert_eq!(
            resample(&g, 5),
            vec![
                (0, 0, 0),
                (50, 50, 50),
                (100, 100, 100),
                (150, 150, 150),
                (200, 200, 200)
            ]
        );
        assert_eq!(resample(&g, 1), vec![(200, 200, 200)]);
        assert_eq!(resample(&[(7, 8, 9)], 3), vec![(7, 8, 9); 3]);
    }
}
