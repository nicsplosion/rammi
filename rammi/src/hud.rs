//! Frame details after film HUD screens, each off by default: the title as a filled chip, tick rulers along the bottom and left edges, a faint dotted grid
//! behind a graph, and a widget's live readout (a timecode, a count) in the bottom right
//! corner.
//!
//! `FrameStyle` is `[frame_style]` in a widget's config (shared through rammi.toml like
//! `frame`). The shell draws the readout and applies the ticks and chip after the
//! widget draws (`apply`); a widget draws the grid where its graph is (`Draw::grid`, or
//! `grid` / `grid_dots` here), lined up with the ticks.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use serde::{Deserialize, Serialize};

use crate::color::{self, Rgb};
use crate::frame::{self, Drawn, Styles};
use crate::list::{Kind, Row};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FrameStyle {
    #[serde(skip_serializing_if = "is_default")]
    pub title: Title,
    #[serde(skip_serializing_if = "is_default")]
    pub ticks: Ticks,
    #[serde(skip_serializing_if = "is_default")]
    pub grid: bool,
    /// The widget's live text in the bottom right corner (`Widget::readout`).
    #[serde(skip_serializing_if = "is_default")]
    pub readout: bool,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

impl FrameStyle {
    pub fn is_default(&self) -> bool {
        is_default(self)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Title {
    #[default]
    Text,
    /// A filled chip: dark text on the accent color.
    Chip,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ticks {
    #[default]
    Off,
    Bottom,
    Left,
    Both,
}

impl Ticks {
    fn bottom(self) -> bool {
        matches!(self, Ticks::Bottom | Ticks::Both)
    }

    fn left(self) -> bool {
        matches!(self, Ticks::Left | Ticks::Both)
    }
}

/// Where the ticks (and the grid's dots) fall: a minor tick every `step` cells, counted from
/// the bottom right corner (where a graph's newest sample and its zero usually are), and a
/// major one every `major` minor ones. A widget lines them up with its axes through
/// `Widget::ticks`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spacing {
    /// Columns along the bottom edge.
    pub across: Axis,
    /// Rows up the left edge.
    pub up: Axis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axis {
    pub step: u16,
    pub major: u16,
}

impl Default for Spacing {
    fn default() -> Spacing {
        Spacing {
            across: Axis { step: 5, major: 2 },
            // A cell is about twice as tall as it is wide.
            up: Axis { step: 2, major: 2 },
        }
    }
}

impl Axis {
    /// At `d` cells from the origin: `None`, a minor tick or a major one (true).
    fn at(self, d: u16) -> Option<bool> {
        let step = self.step.max(1);
        (d > 0 && d.is_multiple_of(step)).then(|| (d / step).is_multiple_of(self.major.max(1)))
    }
}

/// The settings rows under Frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleRow {
    Title,
    Ticks,
    Grid,
    /// Shown only for a widget with a readout.
    Readout,
}

pub const ROWS: [StyleRow; 4] = [
    StyleRow::Title,
    StyleRow::Ticks,
    StyleRow::Grid,
    StyleRow::Readout,
];

impl FrameStyle {
    pub fn row(&self, r: StyleRow) -> Row {
        let (label, value) = match r {
            StyleRow::Title => (
                "Title",
                match self.title {
                    Title::Text => "text",
                    Title::Chip => "chip",
                },
            ),
            StyleRow::Ticks => (
                "Ticks",
                match self.ticks {
                    Ticks::Off => "off",
                    Ticks::Bottom => "bottom",
                    Ticks::Left => "left",
                    Ticks::Both => "both",
                },
            ),
            StyleRow::Grid => ("Grid", if self.grid { "on" } else { "off" }),
            StyleRow::Readout => ("Readout", if self.readout { "on" } else { "off" }),
        };
        Row {
            label: label.into(),
            indent: true,
            child: false,
            kind: Kind::Value(value.into()),
        }
    }

    /// Steps row `r` forward (`dir` > 0) or back, wrapping.
    pub fn change(&mut self, r: StyleRow, dir: i8) {
        fn step<T: Copy + PartialEq>(all: &[T], v: T, dir: i8) -> T {
            let n = all.len() as i8;
            let i = all.iter().position(|&x| x == v).unwrap_or(0) as i8;
            all[(i + dir.signum()).rem_euclid(n) as usize]
        }
        match r {
            StyleRow::Title => self.title = step(&[Title::Text, Title::Chip], self.title, dir),
            StyleRow::Ticks => {
                let all = [Ticks::Off, Ticks::Bottom, Ticks::Left, Ticks::Both];
                self.ticks = step(&all, self.ticks, dir)
            }
            StyleRow::Grid => self.grid = !self.grid,
            StyleRow::Readout => self.readout = !self.readout,
        }
    }
}

/// The title chip's text: dark on the accent, or light where the accent is dark itself (ink
/// themes for light wallpapers).
fn chip_text(accent: Rgb) -> Rgb {
    let (r, g, b) = (accent.0 as u32, accent.1 as u32, accent.2 as u32);
    if 2126 * r + 7152 * g + 722 * b < 10_000 * 0x60 {
        (0xf4, 0xf4, 0xf4)
    } else {
        (0x10, 0x10, 0x10)
    }
}

/// Applies `st` to the frame on `area` after the widget drew it (before the Frame setting
/// blanks any of it, `drawn` saying how much will stay): ticks on the plain lines of the
/// bottom and left edges, the first `┐title┌` of the top edge as a chip, cut corners.
pub fn apply(
    buf: &mut Buffer,
    area: Rect,
    st: FrameStyle,
    spacing: Spacing,
    s: &Styles,
    accent: Rgb,
    drawn: Drawn,
) {
    if area.width < 4 || area.height < 3 {
        return;
    }
    if st.title == Title::Chip {
        chip_title(buf, area, s, accent);
    }
    if drawn == Drawn::Nothing {
        return;
    }
    let border = s.border.fg.unwrap_or(Color::Reset);
    let line = |buf: &Buffer, pos: (u16, u16), glyph: &str| {
        buf.cell(pos)
            .is_some_and(|c| c.fg == border && c.symbol() == glyph)
    };
    // Corners mode keeps only short arms: a tick elsewhere stands alone as a half line.
    let alone = drawn == Drawn::Corners;
    if st.ticks.bottom() {
        let y = area.bottom() - 1;
        for x in area.x + 1..area.right() - 1 {
            let d = area.right() - 2 - x;
            let Some(major) = spacing.across.at(d) else {
                continue;
            };
            let from_side = (x - area.x).min(d + 1);
            if !line(buf, (x, y), "─") || (alone && from_side < ARM_COLS) {
                continue;
            }
            let glyph = match (alone, major) {
                (false, false) => "┴",
                (false, true) => "┸",
                (true, false) => "╵",
                (true, true) => "╹",
            };
            buf[(x, y)].set_symbol(glyph);
        }
    }
    if st.ticks.left() {
        let x = area.x;
        for y in area.y + 1..area.bottom() - 1 {
            let d = area.bottom() - 2 - y;
            let Some(major) = spacing.up.at(d) else {
                continue;
            };
            let from_end = (y - area.y).min(d + 1);
            if !line(buf, (x, y), "│") || (alone && from_end < ARM_ROWS) {
                continue;
            }
            let glyph = match (alone, major) {
                (false, false) => "├",
                (false, true) => "┝",
                (true, false) => "╶",
                (true, true) => "╺",
            };
            buf[(x, y)].set_symbol(glyph);
        }
    }
}

/// `frame::corners_only`'s arms, which ticks stay off.
const ARM_COLS: u16 = 3;
const ARM_ROWS: u16 = 2;

/// The first `┐text┌` in the top edge as a chip: the brackets become its padding.
fn chip_title(buf: &mut Buffer, area: Rect, s: &Styles, accent: Rgb) {
    let border = s.border.fg.unwrap_or(Color::Reset);
    let y = area.y;
    let is = |buf: &Buffer, x: u16, glyph: &str| {
        buf.cell((x, y))
            .is_some_and(|c| c.fg == border && c.symbol() == glyph)
    };
    let Some(open) = (area.x..area.right()).find(|&x| is(buf, x, "┐")) else {
        return;
    };
    let Some(close) = (open + 1..area.right()).find(|&x| is(buf, x, "┌")) else {
        return;
    };
    let chip = Style::new()
        .fg(color::color(chip_text(accent)))
        .bg(color::color(accent))
        .add_modifier(Modifier::BOLD);
    for x in open..=close {
        let cell = &mut buf[(x, y)];
        if x == open || x == close {
            cell.set_symbol(" ");
        }
        cell.set_style(chip);
    }
}

/// The readout: `┘text└` at the right end of the bottom edge, in the soft text style, where
/// that stretch of the edge is plain line (nothing else drawn there).
pub fn readout(buf: &mut Buffer, area: Rect, text: &str, s: &Styles) {
    if area.width < 8 || area.height < 3 || text.is_empty() {
        return;
    }
    let y = area.bottom() - 1;
    let border = s.border.fg.unwrap_or(Color::Reset);
    // A cell clear of the corner, and a few of line left of it, at least.
    let text = frame::cut(text, area.width.saturating_sub(8) as usize);
    let w = unicode_width::UnicodeWidthStr::width(text.as_str()) as u16 + 2;
    let Some(x) = (area.right() - 2).checked_sub(w) else {
        return;
    };
    let plain = (x..area.right() - 1).all(|x| {
        buf.cell((x, y))
            .is_some_and(|c| c.fg == border && c.symbol() == "─")
    });
    if plain {
        frame::edge_parts(
            buf,
            Rect::new(area.x, y, area.width - 1, 1),
            y,
            &[(text, s.soft)],
            s,
        );
    }
}

/// The grid's dots, faint in the border color.
pub fn grid_color(border: Rgb) -> Rgb {
    color::gradient_at(&[color::FILL, border], 0.35)
}

/// A faint dot in each blank cell (a space or an empty braille cell) of `area` on the grid:
/// columns and rows a `spacing` step apart counted from `frame`'s bottom right corner, so
/// they line up with its ticks. Draw it after the graph, which then stays in front.
pub fn grid(buf: &mut Buffer, area: Rect, frame: Rect, spacing: Spacing, border: Rgb) {
    let style = Style::new().fg(color::color(grid_color(border)));
    let (right, bottom) = (
        frame.right().saturating_sub(2),
        frame.bottom().saturating_sub(2),
    );
    for y in area.y..area.bottom().min(bottom + 1) {
        let dy = bottom - y;
        if !dy.is_multiple_of(spacing.up.step.max(1)) {
            continue;
        }
        for x in area.x..area.right().min(right + 1) {
            if !(right - x).is_multiple_of(spacing.across.step.max(1)) {
                continue;
            }
            if let Some(cell) = buf.cell_mut((x, y))
                && matches!(cell.symbol(), " " | "\u{2800}")
            {
                cell.set_symbol("·").set_style(style);
            }
        }
    }
}

/// The grid for a picture's grid of colors (LED dots, pixels): unlit entries (`None`) on the
/// grid get `color`, every `every` (columns, rows) counted from the bottom right.
pub fn grid_dots(
    rgb: &mut [Option<Rgb>],
    cols: usize,
    rows: usize,
    every: (usize, usize),
    color: Rgb,
) {
    let (ex, ey) = (every.0.max(1), every.1.max(1));
    for y in 0..rows {
        if !(rows - 1 - y).is_multiple_of(ey) {
            continue;
        }
        for x in 0..cols {
            if (cols - 1 - x).is_multiple_of(ex)
                && let Some(c) = rgb.get_mut(y * cols + x)
                && c.is_none()
            {
                *c = Some(color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colors::Colors;
    use ratatui::widgets::Widget;

    fn boxed(w: u16, h: u16, title: &str) -> (Buffer, Styles, Rgb) {
        let colors = Colors::default().resolve();
        let s = Styles::new(&colors);
        let area = Rect::new(0, 0, w, h);
        let mut buf = Buffer::empty(area);
        s.frame().render(area, &mut buf);
        frame::edge_title(&mut buf, 0, 0, title, w - 2, &s);
        (buf, s, colors.accent)
    }

    fn row(buf: &Buffer, y: u16) -> String {
        (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()
    }

    #[test]
    fn off_by_default_and_saved_only_when_set() {
        let st = FrameStyle::default();
        assert!(st.is_default());
        let (mut buf, s, accent) = boxed(20, 6, "cpu");
        let area = buf.area;
        let before = buf.clone();
        apply(
            &mut buf,
            area,
            st,
            Spacing::default(),
            &s,
            accent,
            Drawn::Box,
        );
        assert_eq!(buf, before);
        let toml = toml::to_string(&FrameStyle { grid: true, ..st }).unwrap();
        assert_eq!(toml.trim(), "grid = true");
    }

    #[test]
    fn ticks_count_from_the_bottom_right_and_skip_edge_text() {
        let st = FrameStyle {
            ticks: Ticks::Both,
            ..Default::default()
        };
        let (mut buf, s, accent) = boxed(24, 8, "cpu");
        let area = buf.area;
        frame::edge_label(&mut buf, Rect::new(0, 7, 12, 1), 7, "x", &s);
        apply(
            &mut buf,
            area,
            st,
            Spacing::default(),
            &s,
            accent,
            Drawn::Box,
        );
        assert_eq!(row(&buf, 7), "╰─┸────┴┘x└─┸────┴─────╯");
        let left: String = (0..8).map(|y| buf[(0, y)].symbol()).collect();
        assert_eq!(left, "╭│┝│├││╰");
    }

    #[test]
    fn in_corners_mode_ticks_off_the_arms_stand_alone() {
        let st = FrameStyle {
            ticks: Ticks::Bottom,
            ..Default::default()
        };
        let (mut buf, s, accent) = boxed(14, 4, "a");
        let area = buf.area;
        apply(
            &mut buf,
            area,
            st,
            Spacing::default(),
            &s,
            accent,
            Drawn::Corners,
        );
        frame::corners_only(&mut buf, area, s.border);
        assert_eq!(row(&buf, 3), "╰──    ╵   ──╯");
    }

    #[test]
    fn the_title_chip_fills_the_title_and_its_brackets_with_the_accent() {
        let st = FrameStyle {
            title: Title::Chip,
            ..Default::default()
        };
        let (mut buf, s, accent) = boxed(16, 4, "cpu");
        let area = buf.area;
        apply(
            &mut buf,
            area,
            st,
            Spacing::default(),
            &s,
            accent,
            Drawn::Box,
        );
        assert_eq!(row(&buf, 0), "╭─ cpu ────────╮");
        for x in 2..7 {
            assert_eq!(buf[(x, 0)].bg, color::color(accent), "x {x}");
        }
        assert_eq!(buf[(3, 0)].fg, color::color(chip_text(accent)));
        assert_ne!(buf[(7, 0)].bg, color::color(accent));
    }

    #[test]
    fn the_chips_text_stands_out_from_any_accent() {
        for dark in [(0, 0, 0), (0x1a, 0x07, 0), (0, 0, 0xff)] {
            assert_eq!(chip_text(dark), (0xf4, 0xf4, 0xf4), "{dark:?}");
        }
        for light in [(0xff, 0xff, 0xff), (0xff, 0xb0, 0), (0x4a, 0xd0, 0xc0)] {
            assert_eq!(chip_text(light), (0x10, 0x10, 0x10), "{light:?}");
        }
    }

    #[test]
    fn the_readout_sits_in_the_bottom_right_unless_something_is_there() {
        let (mut buf, s, _) = boxed(20, 4, "a");
        let area = buf.area;
        readout(&mut buf, area, "00:12", &s);
        assert_eq!(row(&buf, 3), "╰──────────┘00:12└─╯");
        let (mut buf, s, _) = boxed(20, 4, "a");
        let area = buf.area;
        frame::edge_label(&mut buf, Rect::new(0, 3, 19, 1), 3, "ok", &s);
        let before = buf.clone();
        readout(&mut buf, area, "00:12", &s);
        assert_eq!(buf, before);
    }

    #[test]
    fn the_grid_dots_blank_cells_in_line_with_the_ticks() {
        let (mut buf, s, _) = boxed(13, 6, "a");
        let area = buf.area;
        let inside = Rect::new(1, 1, 11, 4);
        buf.set_string(6, 4, "█", s.plain);
        let border = (0x80, 0x80, 0x80);
        grid(&mut buf, inside, area, Spacing::default(), border);
        assert_eq!(row(&buf, 4), "│·    █    ·│");
        assert_eq!(row(&buf, 3), "│           │");
        assert_eq!(row(&buf, 2), "│·    ·    ·│");
    }

    #[test]
    fn grid_dots_light_unlit_entries_only() {
        let mut rgb = vec![None; 4 * 3];
        rgb[3] = Some((9, 9, 9));
        grid_dots(&mut rgb, 4, 3, (3, 2), (1, 2, 3));
        let lit: Vec<usize> = (0..12).filter(|&i| rgb[i] == Some((1, 2, 3))).collect();
        assert_eq!(lit, vec![0, 8, 11]);
        assert_eq!(rgb[3], Some((9, 9, 9)));
    }
}
