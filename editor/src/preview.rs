//! The theme on mockups of the widgets' parts, drawn with rammi's own styles: a reading
//! with its unit, a braille graph and a meter over the gradient, a slider in the accent, a
//! list with a selected row, the gradient's stops, and the contrast warnings.

use rammi::color::{self, Rgb};
use rammi::colors::Resolved;
use rammi::dots::Dots;
use rammi::frame::{Styles, cut};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

/// The least room the mockups need.
pub const MIN: (u16, u16) = (16, 6);

fn fg(c: Rgb) -> Style {
    Style::new().fg(color::color(c))
}

/// Draws into `area`; `warnings` go at the bottom, as many as fit, and `note` on the last
/// line. Returns false when the area is too small.
pub fn draw(
    buf: &mut Buffer,
    area: Rect,
    c: &Resolved,
    s: &Styles,
    warnings: &[String],
    note: Option<&str>,
) -> bool {
    if area.width < MIN.0 || area.height < MIN.1 {
        return false;
    }
    let w = area.width;
    let mut bottom = area.bottom();
    if let Some(n) = note {
        bottom -= 1;
        buf.set_string(area.x, bottom, cut(n, w as usize), s.soft);
    }
    let shown = warnings
        .len()
        .min(area.height.saturating_sub(MIN.1) as usize / 2 + 1);
    let end = bottom - shown as u16;
    let mut y = area.y;

    reading(buf, area.x, y, w, c, s);
    y += 1;

    let rest = end.saturating_sub(y);
    let graph_h = rest.saturating_sub(5).max(1);
    graph(buf, Rect::new(area.x, y, w, graph_h), c);
    y += graph_h;

    type Line<'a> = &'a dyn Fn(&mut Buffer, u16);
    let lines: [Line; 5] = [
        &|buf, y| meter(buf, area.x, y, w, c, s),
        &|buf, y| slider(buf, area.x, y, w, c, s),
        &|buf, y| item(buf, area.x, y, w, "firefox", "12.4", true, c, s),
        &|buf, y| item(buf, area.x, y, w, "kitty", "3.1", false, c, s),
        &|buf, y| stops(buf, area.x, y, w, c, s),
    ];
    for line in lines {
        if y >= end {
            break;
        }
        line(buf, y);
        y += 1;
    }

    for (i, text) in warnings.iter().take(shown).enumerate() {
        let line = format!("! {text}");
        buf.set_string(area.x, end + i as u16, cut(&line, w as usize), fg(c.accent));
    }
    true
}

fn reading(buf: &mut Buffer, x: u16, y: u16, w: u16, c: &Resolved, s: &Styles) {
    buf.set_string(x, y, "cpu", s.soft);
    buf.set_string(x + 4, y, "42", s.text);
    buf.set_string(x + 6, y, "%", s.dim);
    let right = "3.4 GHz";
    if w as usize > 12 + right.len() {
        buf.set_string(x + w - right.len() as u16, y, right, s.soft);
    }
    let temp = "61°C";
    if w > 26 {
        buf.set_string(x + 10, y, temp, fg(c.gradient_at(0.6)));
    }
}

/// A wave over the gradient, bottom to top, as systm draws its history.
fn graph(buf: &mut Buffer, area: Rect, c: &Resolved) {
    let (dw, dh) = (area.width as usize * 2, area.height as usize * 4);
    let height = |x: usize| {
        let t = x as f64 / dw.max(1) as f64;
        let v = 0.5 + 0.3 * (t * 9.0).sin() + 0.15 * (t * 23.0 + 1.0).sin();
        (v.clamp(0.05, 1.0) * dh as f64).round() as usize
    };
    let dots = Dots::from_fn(dw, dh, |x, y| {
        let from_bottom = dh - y;
        (from_bottom <= height(x)).then(|| c.gradient_at(from_bottom as f64 / dh as f64))
    });
    dots.draw(buf, area);
}

fn meter(buf: &mut Buffer, x: u16, y: u16, w: u16, c: &Resolved, s: &Styles) {
    buf.set_string(x, y, "mem", s.soft);
    let bar = w.saturating_sub(10);
    let full = (bar as f64 * 0.7).round() as u16;
    for i in 0..bar {
        let at = x + 4 + i;
        if i < full {
            let f = i as f64 / bar.max(1) as f64;
            buf.set_string(at, y, "■", fg(c.gradient_at(f)));
        } else {
            buf.set_string(at, y, "■", s.dim);
        }
    }
    buf.set_string(x + w - 5, y, "70%", s.plain);
}

fn slider(buf: &mut Buffer, x: u16, y: u16, w: u16, c: &Resolved, s: &Styles) {
    buf.set_string(x, y, "vol", s.soft);
    let bar = w.saturating_sub(4);
    let knob = (bar as f64 * 0.6) as u16;
    for i in 0..bar {
        let (ch, st) = match i.cmp(&knob) {
            std::cmp::Ordering::Less => ("━", fg(c.accent)),
            std::cmp::Ordering::Equal => ("●", fg(c.accent).add_modifier(Modifier::BOLD)),
            std::cmp::Ordering::Greater => ("─", s.dim),
        };
        buf.set_string(x + 4 + i, y, ch, st);
    }
}

#[allow(clippy::too_many_arguments)]
fn item(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    w: u16,
    name: &str,
    value: &str,
    selected: bool,
    c: &Resolved,
    s: &Styles,
) {
    let (mark, style) = if selected {
        ("›", fg(c.accent).add_modifier(Modifier::BOLD))
    } else {
        (" ", s.plain)
    };
    buf.set_string(x, y, mark, style);
    buf.set_string(x + 2, y, cut(name, w as usize / 2), style);
    let right = x + w - value.len() as u16;
    buf.set_string(right, y, value, if selected { style } else { s.soft });
}

fn stops(buf: &mut Buffer, x: u16, y: u16, w: u16, c: &Resolved, s: &Styles) {
    buf.set_string(x, y, "border", s.border);
    let mut at = x + 7;
    for &g in &c.gradient {
        if at + 2 > x + w {
            break;
        }
        buf.set_string(at, y, "██", fg(g));
        at += 3;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved() -> Resolved {
        Resolved {
            border: (1, 2, 3),
            text: (200, 200, 200),
            accent: (250, 100, 0),
            alarm: (255, 0, 0),
            gradient: vec![(0, 0, 200), (0, 200, 0), (200, 0, 0)],
        }
    }

    fn text(buf: &Buffer) -> String {
        let a = buf.area;
        (a.y..a.bottom())
            .map(|y| {
                (a.x..a.right())
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn every_part_is_drawn_with_the_themes_colors() {
        let c = resolved();
        let s = Styles::new(&c);
        let area = Rect::new(0, 0, 40, 13);
        let mut buf = Buffer::empty(area);
        assert!(draw(
            &mut buf,
            area,
            &c,
            &s,
            &["text too dim".into()],
            Some("saved")
        ));
        let t = text(&buf);
        for part in [
            "cpu",
            "42",
            "mem",
            "vol",
            "› firefox",
            "kitty",
            "border",
            "! text too dim",
            "saved",
        ] {
            assert!(t.contains(part), "{part} in\n{t}");
        }
        let find = |sym: &str| {
            (0..13)
                .flat_map(|y| (0..40).map(move |x| (x, y)))
                .find(|&p| buf[p].symbol() == sym)
                .unwrap_or_else(|| panic!("{sym} in\n{t}"))
        };
        assert_eq!(buf[find("●")].fg, color::color(c.accent));
        let (_, y) = find("b");
        assert_eq!(
            buf[(7, y)].fg,
            color::color(c.gradient[0]),
            "the first stop\n{t}"
        );
        assert_eq!(buf[(0, y)].fg, color::color(c.border));
    }

    #[test]
    fn too_small_draws_nothing() {
        let c = resolved();
        let s = Styles::new(&c);
        let area = Rect::new(0, 0, 10, 4);
        let mut buf = Buffer::empty(area);
        assert!(!draw(&mut buf, area, &c, &s, &[], None));
        assert_eq!(buf, Buffer::empty(area));
    }
}
