//! What the boxes share for showing more than their simple view: the detail level, the
//! space rule between the graph and the detail, and rows of `label  spark or meter  value`.
//!
//! Space: the box keeps its size and the detail takes room from the graph, but the graph
//! keeps at least half the box. Room beyond the box's reference size (its graph in the
//! simple view at the medium preset) goes to the graph first, until the graph is back to
//! that size; only then does the detail grow, up to its full size, and any more goes to
//! the graph again.

use rammi::colors::Resolved;
use rammi::frame::cut;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthStr;

use crate::graph::{self, Scale};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Detail {
    /// The graph, with its readings in the frame's edges.
    #[default]
    Simple,
    /// The numbers beside the graph.
    More,
    /// More about each, and a list under the graph.
    Full,
}

impl Detail {
    pub const ALL: &[Detail] = &[Detail::Simple, Detail::More, Detail::Full];

    pub fn name(self) -> &'static str {
        match self {
            Detail::Simple => "simple",
            Detail::More => "more",
            Detail::Full => "full",
        }
    }
}

/// How much room a detail part wants along one direction (columns or rows).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    /// Less than this and the part is left out.
    pub min: u16,
    pub full: u16,
    /// The graph's size in the simple view at the medium preset.
    pub reference: u16,
}

/// The detail part's size out of `room`, by the space rule; 0 when it doesn't fit.
pub fn share(room: u16, want: Want) -> u16 {
    let graph_floor = room.div_ceil(2);
    let spare = room.saturating_sub(want.reference);
    let size = spare.clamp(want.min, want.full.max(want.min));
    let size = size.min(room - graph_floor);
    if size < want.min { 0 } else { size }
}

/// The graph's area and a column at the right, if it fits.
pub fn side(area: Rect, want: Want) -> (Rect, Option<Rect>) {
    let w = share(area.width, want);
    if w == 0 {
        return (area, None);
    }
    let graph = Rect {
        width: area.width - w,
        ..area
    };
    let column = Rect {
        x: area.x + graph.width,
        width: w,
        ..area
    };
    (graph, Some(column))
}

/// The graph's area and a band at the bottom, if it fits.
pub fn band(area: Rect, want: Want) -> (Rect, Option<Rect>) {
    let h = share(area.height, want);
    if h == 0 {
        return (area, None);
    }
    let graph = Rect {
        height: area.height - h,
        ..area
    };
    let band = Rect {
        y: area.y + graph.height,
        height: h,
        ..area
    };
    (graph, Some(band))
}

/// What a row shows between its label and its value.
#[derive(Clone, Debug, PartialEq)]
pub enum Bar {
    None,
    /// A one-row graph of a history, 0-1, the newest at the right.
    Spark(Vec<f64>),
    /// A meter filled to a fraction.
    Meter(f64),
    /// A cell per value, 0-1, its height and color by the value (`▁` to `█`); `None` is a
    /// gap.
    Columns(Vec<Option<f64>>),
}

/// `label  bar  value`.
#[derive(Clone, Debug)]
pub struct Line {
    pub label: String,
    pub label_style: Style,
    pub bar: Bar,
    pub value: String,
    pub value_style: Style,
}

/// The bar keeps at least this many columns, or goes.
const BAR_MIN: u16 = 4;

/// Rows of `lines` from the top of `area` (as many as fit), a column of space before each.
/// Labels take the widest label (cut to a third of the row), values sit at the right; the
/// bars fill between and line up, and narrow rows drop them before the values.
pub fn draw_lines(buf: &mut Buffer, area: Rect, lines: &[Line], colors: &Resolved, floor: Style) {
    if area.width < 3 {
        return;
    }
    let row_w = area.width - 1;
    let label_w = (lines.iter().map(|l| l.label.width()).max().unwrap_or(0) as u16).min(row_w / 3);
    // The bars line up, so they end at the widest value of a row with a bar; a row without
    // one can take that room for a longer value.
    let barred_value_w = lines
        .iter()
        .filter(|l| l.bar != Bar::None)
        .map(|l| l.value.width())
        .max()
        .unwrap_or(0) as u16;
    let room = row_w.saturating_sub(label_w + 1);
    let bar_w = row_w.saturating_sub(label_w + 1 + barred_value_w + 1);
    for (i, line) in lines.iter().take(area.height as usize).enumerate() {
        let y = area.y + i as u16;
        let x = area.x + 1;
        let label = cut(&line.label, label_w as usize);
        buf.set_string(x, y, &label, line.label_style);
        let value_w = match (&line.bar, bar_w >= BAR_MIN) {
            (Bar::None, _) | (_, false) => room,
            _ => barred_value_w.min(room),
        };
        let value = cut(&line.value, value_w as usize);
        let vx = x + row_w - value.width() as u16;
        buf.set_string(vx, y, &value, line.value_style);
        // Columns have no value beside them, so they take the whole row.
        let bar_w = match &line.bar {
            Bar::Columns(_) if line.value.is_empty() => room,
            _ => bar_w,
        };
        if bar_w < BAR_MIN {
            continue;
        }
        let bar = Rect::new(x + label_w + 1, y, bar_w, 1);
        match &line.bar {
            Bar::None => {}
            Bar::Spark(values) => graph::draw(
                buf,
                bar,
                values,
                graph::Style::Filled,
                Scale::Fixed(1.0),
                colors,
            ),
            Bar::Meter(frac) => meter(buf, bar.x, y, bar.width, *frac, colors, floor),
            Bar::Columns(values) => columns(buf, bar, values, colors, floor),
        }
    }
}

const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// `Bar::Columns`, from the left of `area`, as many as fit.
fn columns(buf: &mut Buffer, area: Rect, values: &[Option<f64>], colors: &Resolved, floor: Style) {
    for (i, v) in values.iter().take(area.width as usize).enumerate() {
        let Some(v) = v else { continue };
        let Some(cell) = buf.cell_mut((area.x + i as u16, area.y)) else {
            continue;
        };
        let v = v.clamp(0.0, 1.0);
        let level = ((v * LEVELS.len() as f64).ceil() as usize).clamp(1, LEVELS.len());
        cell.set_char(LEVELS[level - 1]);
        if v < 0.05 {
            cell.set_style(floor);
        } else {
            cell.set_fg(rammi::color::color(colors.gradient_at(v)));
        }
    }
}

/// A row of `w` cells filled to `frac` in half cells: lit `⣿` (a half `⡇`) along the
/// gradient, the rest a dim floor `⣀`.
pub fn meter(buf: &mut Buffer, x: u16, y: u16, w: u16, frac: f64, colors: &Resolved, floor: Style) {
    let halves = w as usize * 2;
    let mut lit = (frac.clamp(0.0, 1.0) * halves as f64).round() as usize;
    if frac > 0.0 {
        lit = lit.max(1);
    }
    for i in 0..w as usize {
        let Some(cell) = buf.cell_mut((x + i as u16, y)) else {
            continue;
        };
        let color = rammi::color::color(colors.gradient_at(i as f64 / w.max(2) as f64));
        if 2 * i + 2 <= lit {
            cell.set_char('⣿').set_fg(color);
        } else if 2 * i < lit {
            cell.set_char('⡇').set_fg(color);
        } else {
            cell.set_char('⣀').set_style(floor);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WANT: Want = Want {
        min: 20,
        full: 30,
        reference: 29,
    };

    #[test]
    fn the_detail_takes_from_the_graph_down_to_half_and_extra_room_goes_to_the_graph_first() {
        assert_eq!(share(44, WANT), 20, "medium: the detail's least");
        assert_eq!(share(36, WANT), 0, "the graph keeps half: left out");
        assert_eq!(
            share(49, WANT),
            20,
            "the graph gets the first extra columns"
        );
        assert_eq!(share(55, WANT), 26);
        assert_eq!(share(78, WANT), 30, "then the detail, up to its full size");
        assert_eq!(share(120, WANT), 30, "past that, the graph again");
        let tall = Want {
            min: 3,
            full: 5,
            reference: 6,
        };
        assert_eq!(share(6, tall), 3);
        assert_eq!(share(12, tall), 5);
        assert_eq!(share(4, tall), 0, "the graph keeps half");
    }

    #[test]
    fn rows_drop_the_bar_before_the_value() {
        let line = |label: &str, value: &str, bar| Line {
            label: label.into(),
            label_style: Style::new(),
            bar,
            value: value.into(),
            value_style: Style::new(),
        };
        let lines = [
            line("used", "18.9 GB", Bar::Meter(0.6)),
            line("swap", "1.2 GB", Bar::Spark(vec![0.1, 0.5])),
        ];
        let text = |w: u16| {
            let area = Rect::new(0, 0, w, 2);
            let mut buf = Buffer::empty(area);
            let colors = rammi::colors::Colors::default().resolve();
            draw_lines(&mut buf, area, &lines, &colors, Style::new());
            (0..2)
                .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
                .collect::<Vec<_>>()
        };
        let wide = text(26);
        assert!(wide[0].starts_with(" used ⣿"), "{wide:?}");
        assert!(wide[0].ends_with("18.9 GB"));
        assert!(wide[1].ends_with(" 1.2 GB"));
        let narrow = text(16);
        assert_eq!(narrow[0], " used    18.9 GB");
    }
}
