//! btop-style frames: a rounded box with text set into its edges between brackets,
//! `┐text┌` on top and `┘text└` below. `FrameMode::Off` leaves the edge text and blanks
//! the lines around it; `FrameMode::Corners` keeps the corners too, with short arms.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::border;
use ratatui::text::{Line, Span};
use ratatui::widgets::Block;
use serde::{Deserialize, Serialize};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::color::{self, DIM, FILL};
use crate::colors::Resolved;

/// The settings button, just inside the top left corner.
pub const MENU: &str = "≡";
/// The move button: moves and resizes the panel with draga. Kept for where a widget
/// names it; the shell draws `GRIP` instead.
pub const MOVE: &str = "✥";
/// The grab bar in the middle of a panel's top edge: drag or click it to move the panel.
/// `GRIP_W` cells with its padding.
pub const GRIP: &str = " ⠶⠶⠶⠶ ";
pub const GRIP_W: u16 = 6;
/// Its name, in its place where there is no room beside it.
pub const GRIP_NAME: &str = " move ";
/// The close button, just inside the top right corner of a panel's settings.
pub const CLOSE: &str = "✖";

pub struct Styles {
    pub border: Style,
    /// Bold text: titles, buttons, headings.
    pub text: Style,
    pub plain: Style,
    pub dim: Style,
    /// Secondary text: halfway between the text color and dim.
    pub soft: Style,
    /// Values in settings: bold in the border color.
    pub value: Style,
    /// The frame's inside; `color::FILL` unless set from the host.
    pub fill: Color,
}

impl Styles {
    pub fn new(c: &Resolved) -> Styles {
        let plain = Style::new().fg(color::color(c.text));
        let border = Style::new().fg(color::color(c.border));
        Styles {
            border,
            text: plain.add_modifier(Modifier::BOLD),
            plain,
            dim: Style::new().fg(color::color(DIM)),
            soft: Style::new().fg(color::color(color::gradient_at(&[c.text, DIM], 0.45))),
            value: border.add_modifier(Modifier::BOLD),
            fill: color::color(FILL),
        }
    }

    /// The same styles with the frame's inside from `host::Host::fill`.
    pub fn with_fill(self, fill: Color) -> Styles {
        Styles { fill, ..self }
    }

    pub fn top<'a>(&self, s: impl Into<String>, style: Style) -> [Span<'a>; 3] {
        [
            Span::styled("┐", self.border),
            Span::styled(s.into(), style),
            Span::styled("┌", self.border),
        ]
    }

    pub fn bottom<'a>(&self, s: impl Into<String>, style: Style) -> [Span<'a>; 3] {
        [
            Span::styled("┘", self.border),
            Span::styled(s.into(), style),
            Span::styled("└", self.border),
        ]
    }

    /// `─┐title┌`, for the left end of the top edge.
    pub fn title<'a>(&self, s: impl Into<String>) -> Line<'a> {
        Line::from_iter(
            [Span::styled("─", self.border)]
                .into_iter()
                .chain(self.top(s, self.text)),
        )
    }

    pub fn menu<'a>(&self) -> Line<'a> {
        Line::from_iter(self.top(MENU, self.text)).right_aligned()
    }

    pub fn frame<'a>(&self) -> Block<'a> {
        Block::bordered()
            .border_set(border::ROUNDED)
            .border_style(self.border)
            .style(Style::new().bg(self.fill))
    }
}

/// Whether the box is drawn: `frame` in each widget's config.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FrameMode {
    #[default]
    On,
    Off,
    /// Off inside tmux and zellij, whose panes have borders of their own.
    Auto,
    /// Only the corners, with short arms along the edges, and the edge text.
    Corners,
}

/// How much of the box a `FrameMode` draws in a given host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    Box,
    Corners,
    Nothing,
}

impl FrameMode {
    const ALL: [FrameMode; 4] = [
        FrameMode::On,
        FrameMode::Corners,
        FrameMode::Off,
        FrameMode::Auto,
    ];

    pub fn is_default(&self) -> bool {
        *self == FrameMode::default()
    }

    /// The value in the settings list.
    pub fn label(self) -> &'static str {
        match self {
            FrameMode::On => "on",
            FrameMode::Off => "off",
            FrameMode::Auto => "off in panes",
            FrameMode::Corners => "corners",
        }
    }

    /// The next (`dir` > 0) or previous mode, wrapping.
    pub fn step(self, dir: i8) -> FrameMode {
        let n = FrameMode::ALL.len() as i8;
        let i = FrameMode::ALL.iter().position(|&m| m == self).unwrap_or(0) as i8;
        FrameMode::ALL[(i + dir.signum()).rem_euclid(n) as usize]
    }

    /// Whether the box takes its ring of cells (all of it, or its corners); `in_mux`:
    /// inside tmux or zellij.
    pub fn shown(self, in_mux: bool) -> bool {
        self.drawn(in_mux) != Drawn::Nothing
    }

    /// How much of the box to draw; `in_mux`: inside tmux or zellij.
    pub fn drawn(self, in_mux: bool) -> Drawn {
        match self {
            FrameMode::On => Drawn::Box,
            FrameMode::Corners => Drawn::Corners,
            FrameMode::Off => Drawn::Nothing,
            FrameMode::Auto if in_mux => Drawn::Nothing,
            FrameMode::Auto => Drawn::Box,
        }
    }
}

/// Line glyphs of the box and of the brackets around edge text.
const FRAME_GLYPHS: &str = "─│╭╮╰╯┐┌┘└";

/// Blanks the frame on the outer ring of `area`: cells holding a line glyph in the border
/// style. Edge text, and lines in other colors (omr's track), stay where they are.
pub fn unframe(buf: &mut Buffer, area: Rect, border: Style) {
    blank_ring(buf, area, border, |_, _| false);
}

/// A corner's arms that `corners_only` keeps: cells along the top and bottom edges, and
/// rows down the sides. A cell is about twice as tall as it is wide, so 3 and 2 look even.
const ARM_COLS: u16 = 3;
const ARM_ROWS: u16 = 2;

/// Like `unframe`, but keeps each corner with short arms (like draga's marks). Edge text
/// stands on its own: its brackets go, and one that falls on an arm becomes a space, to keep
/// the text a cell clear of the arm.
pub fn corners_only(buf: &mut Buffer, area: Rect, border: Style) {
    if area.is_empty() {
        return;
    }
    let on_arm = |x: u16, y: u16| {
        let from_side = (x - area.x).min(area.right() - 1 - x);
        let from_end = (y - area.y).min(area.bottom() - 1 - y);
        (from_end == 0 && from_side < ARM_COLS) || (from_side == 0 && from_end < ARM_ROWS)
    };
    for y in [area.y, area.bottom() - 1] {
        for x in area.x..area.right() {
            if !on_arm(x, y) {
                continue;
            }
            if let Some(cell) = buf.cell_mut((x, y))
                && matches!(cell.symbol(), "┐" | "┘" | "┌" | "└")
            {
                cell.set_symbol(" ");
            }
        }
    }
    blank_ring(buf, area, border, on_arm);
}

/// The color a marked frame lights up in before fading back to the border's.
pub const MARK: crate::color::Rgb = (0xff, 0xff, 0xff);

/// Colors everything on `area`'s ring `lit`, in bold: the frame and what sits in it.
pub fn light_ring(buf: &mut Buffer, area: Rect, lit: crate::color::Rgb) {
    if area.is_empty() {
        return;
    }
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let edge =
                y == area.y || y == area.bottom() - 1 || x == area.x || x == area.right() - 1;
            if edge && let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_fg(color::color(lit));
                cell.modifier.insert(Modifier::BOLD);
            }
        }
    }
}

/// Blanks the frame glyphs on `area`'s ring except where `keep(x, y)`.
fn blank_ring(buf: &mut Buffer, area: Rect, border: Style, keep: impl Fn(u16, u16) -> bool) {
    if area.is_empty() {
        return;
    }
    let ring = (area.x..area.right())
        .flat_map(|x| [(x, area.y), (x, area.bottom() - 1)])
        .chain((area.y..area.bottom()).flat_map(|y| [(area.x, y), (area.right() - 1, y)]));
    for pos in ring {
        if keep(pos.0, pos.1) {
            continue;
        }
        if let Some(cell) = buf.cell_mut(pos)
            && cell.fg == border.fg.unwrap_or(Color::Reset)
            && FRAME_GLYPHS.contains(cell.symbol())
            && cell.symbol().chars().count() == 1
        {
            cell.set_symbol(" ");
        }
    }
}

/// Heavy forms: they fill more of the cell than ✓ and ✕.
pub const ACCEPT: &str = "✔";
pub const CANCEL: &str = "✖";
pub(crate) const ACCEPT_COLOR: color::Rgb = (0x3f, 0xb9, 0x50);
pub(crate) const CANCEL_COLOR: color::Rgb = (0xf0, 0x52, 0x4f);

/// " ✔  ✖ " ending at `right` (exclusive); returns their click areas, three cells each so
/// they're easy to hit.
pub fn accept_cancel(buf: &mut Buffer, right: u16, y: u16) -> (Rect, Rect) {
    let cx = right.saturating_sub(3);
    let ax = cx.saturating_sub(3);
    let icon = |c| {
        Style::new()
            .fg(color::color(c))
            .add_modifier(Modifier::BOLD)
    };
    buf.set_string(ax + 1, y, ACCEPT, icon(ACCEPT_COLOR));
    buf.set_string(cx + 1, y, CANCEL, icon(CANCEL_COLOR));
    (Rect::new(ax, y, 3, 1), Rect::new(cx, y, 3, 1))
}

/// ✔ ✖ at double size (kitty text sizing), over rows `y` and `y + 1`, ending at `right`
/// (exclusive). Returns their click areas and the escape codes to send after the draw;
/// the four cells under each glyph are marked skipped so Ratatui leaves them alone.
pub fn accept_cancel_big(buf: &mut Buffer, right: u16, y: u16) -> (Rect, Rect, String) {
    let cx = right.saturating_sub(3);
    let ax = cx.saturating_sub(3);
    let escapes =
        big_glyph(buf, ax, y, ACCEPT, ACCEPT_COLOR) + &big_glyph(buf, cx, y, CANCEL, CANCEL_COLOR);
    (
        Rect::new(ax.saturating_sub(1), y, 3, 2),
        Rect::new(cx.saturating_sub(1), y, 4, 2),
        escapes,
    )
}

/// A bold `glyph` at twice the size over the 2×2 cells at `x, y` (kitty's text-sizing
/// protocol, OSC 66). Marks those cells skipped and returns the escape codes to send after
/// the draw.
pub fn big_glyph(buf: &mut Buffer, x: u16, y: u16, glyph: &str, c: color::Rgb) -> String {
    for dy in 0..2 {
        for dx in 0..2 {
            if let Some(cell) = buf.cell_mut((x + dx, y + dy)) {
                cell.set_symbol(" ")
                    .set_diff_option(ratatui::buffer::CellDiffOption::Skip);
            }
        }
    }
    let (r, g, b) = c;
    format!(
        "\x1b[{};{}H\x1b[1;38;2;{r};{g};{b}m\x1b]66;s=2;{glyph}\x1b\\\x1b[0m",
        y + 1,
        x + 1
    )
}

/// Where the menu button sits in a frame covering `area`: inside the top left corner (where
/// a window's close button usually is), as far from the left edge as from the top one. A
/// cell is about twice as tall as it is wide, so one row down matches two columns in.
pub fn menu_area(area: Rect) -> Rect {
    Rect::new(area.x + 2, area.y + 1, 1, 1)
}

/// Where the grab bar sits inside the frame: a cell right of the menu button.
pub fn move_area(area: Rect) -> Rect {
    Rect::new(area.x + 4, area.y + 1, GRIP_W, 1)
}

/// The close button: as far in from the top right corner as `≡` is from the top left.
pub fn close_area(area: Rect) -> Rect {
    Rect::new(area.right().saturating_sub(3), area.y + 1, 1, 1)
}

/// Where the buttons sit on a drawn frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buttons {
    pub menu: Rect,
    pub mv: Rect,
    pub close: Rect,
}

impl Buttons {
    /// Inside the corners, as before anything is drawn (and where the edge is taken).
    pub fn inside(area: Rect) -> Buttons {
        Buttons {
            menu: menu_area(area),
            mv: move_area(area),
            close: close_area(area),
        }
    }

    /// Where the pointer shows the menu button: a few cells round it.
    pub fn hot_area(&self, area: Rect) -> Rect {
        let x = self.menu.x.saturating_sub(2).max(area.x);
        let y = self.menu.y.saturating_sub(1).max(area.y);
        Rect::new(x, y, 6, 3).intersection(area)
    }
}

/// The buttons in the top edge of the frame drawn on `area`: `≡` just right of a title at
/// the left (`─┐title┌─≡`) and of any parts that follow it directly (`─┐proc┌─┐/filter┌─≡`),
/// else two cells in from the corner; the grab bar in the middle,
/// or the nearest plain stretch to it; `✖` a cell in from the top right corner. Each takes
/// the edge only where it is plain line (and a cell either side of it is too); otherwise it
/// sits inside the corner as `Buttons::inside`.
pub fn buttons(buf: &Buffer, area: Rect, border: Style) -> Buttons {
    buttons_after(buf, area, border, 0)
}

/// `buttons`, keeping `after` cells of plain line clear right of `≡` (for a title drawn
/// there, as the settings screen's).
pub fn buttons_after(buf: &Buffer, area: Rect, border: Style, room: u16) -> Buttons {
    let mut at = Buttons::inside(area);
    if area.width < 10 || area.height < 3 {
        return at;
    }
    let y = area.y;
    let fg = border.fg.unwrap_or(Color::Reset);
    let is = |x: u16, glyph: &str| {
        buf.cell((x, y))
            .is_some_and(|c| c.fg == fg && c.symbol() == glyph)
    };
    let line = |from: u16, to: u16| (from..=to).all(|x| is(x, "─"));
    let title = (area.x + 1..area.x + 5).find(|&x| is(x, "┐"));
    let close_of = |open: u16| (open + 1..area.right() - 1).find(|&x| is(x, "┌"));
    let mut after = title.and_then(close_of);
    // A second part straight after the title (`─┐title┌─┐field┌`) is passed too.
    while let Some(close) = after
        && is(close + 1, "─")
        && is(close + 2, "┐")
        && let Some(next) = close_of(close + 2)
    {
        after = Some(next);
    }
    let start = after.map_or(area.x + 2, |close| close + 2);
    if start + room + 1 < area.right() - 1 && line(start - 1, start + room + 1) {
        at.menu = Rect::new(start, y, 1, 1);
    }
    let x = area.right() - 2;
    if line(x - 1, x) && x > at.menu.x + room + 2 {
        at.close = Rect::new(x, y, 1, 1);
    }
    // Clear of `≡` (and what follows it) and `✖`, on the edge or not, by a cell of line.
    let lo = at.menu.x + room + 2;
    let hi = at.close.x.min(area.right() - 1).saturating_sub(GRIP_W + 1);
    let mid = area.x + (area.width - GRIP_W) / 2;
    let fits = |x: u16| x >= lo && x <= hi && line(x - 1, x + GRIP_W);
    let mut near = (0..area.width / 2).flat_map(|d| [mid.checked_sub(d), Some(mid + d)]);
    if let Some(x) = near.find_map(|x| x.filter(|&x| fits(x))) {
        at.mv = Rect::new(x, y, GRIP_W, 1);
    }
    at
}

/// The cells of a `─┐title┌` at the left of the top edge drawn on `area` (from the corner's
/// right to the closing `┌`), as `(x, cell)`; empty without one.
pub fn left_title(buf: &Buffer, area: Rect, border: Style) -> Vec<(u16, ratatui::buffer::Cell)> {
    let y = area.y;
    let fg = border.fg.unwrap_or(Color::Reset);
    let is = |x: u16, glyph: &str| {
        buf.cell((x, y))
            .is_some_and(|c| c.fg == fg && c.symbol() == glyph)
    };
    let end = area.right().saturating_sub(1);
    let open = (area.x + 1..(area.x + 5).min(end)).find(|&x| is(x, "┐"));
    let close = open.and_then(|o| (o + 1..end).find(|&x| is(x, "┌")));
    match close {
        Some(c) => (area.x + 1..=c)
            .filter_map(|x| buf.cell((x, y)).map(|cell| (x, cell.clone())))
            .collect(),
        None => Vec::new(),
    }
}

/// Cuts the title at the left of the top edge short (or, with no room for any of it, off)
/// so that `≡`, the grab bar and `✖` fit after it.
pub fn shorten_title(buf: &mut Buffer, area: Rect, border: Style) {
    let title = left_title(buf, area, border);
    let (Some(&(first, _)), Some(&(close, _))) = (title.first(), title.last()) else {
        return;
    };
    // After `┌`: ─≡─, the bar, ─✖ and the corner.
    let end = area.right().saturating_sub(GRIP_W + 7);
    if close <= end {
        return;
    }
    let y = area.y;
    let open = (title.iter()).find_map(|(x, c)| (c.symbol() == "┐").then_some(*x));
    let from = match open {
        Some(open) if end >= open + 4 => {
            // A wide character cut in half goes whole.
            let half = buf[(end - 2, y)].symbol().width() > 1;
            let dots = end - 1 - u16::from(half);
            buf[(end - 1, y)].set_symbol(" ");
            buf[(dots, y)].set_symbol("…");
            buf[(end, y)].set_symbol("┌").set_style(border);
            end + 1
        }
        _ => first,
    };
    for x in from..=close {
        buf[(x, y)].reset();
        buf[(x, y)].set_symbol("─").set_style(border);
    }
}

/// The corner the pointer shows the menu button in: the top left, a few cells each way.
pub fn menu_hot_area(area: Rect) -> Rect {
    let w = area.width.min(6);
    let h = area.height.min(3);
    Rect::new(area.x, area.y, w, h)
}

/// `─┐text┌` in the top edge from `x`, within `room` columns; nothing under 5.
pub fn edge_title(buf: &mut Buffer, x: u16, y: u16, text: &str, room: u16, s: &Styles) {
    if room < 5 {
        return;
    }
    let text = cut(text, room as usize - 3);
    buf.set_string(x + 1, y, "─┐", s.border);
    buf.set_string(x + 3, y, &text, s.text);
    buf.set_string(x + 3 + text.width() as u16, y, "┌", s.border);
}

/// `┘text└` at the right end of `region` in the bottom edge, cut to fit.
pub fn edge_label(buf: &mut Buffer, region: Rect, y: u16, text: &str, s: &Styles) {
    let text = cut(text, region.width.saturating_sub(4) as usize);
    edge_parts(buf, region, y, &[(text, s.plain)], s);
}

/// `┘parts└` at the right end of `region` in the bottom edge, each part in its own style;
/// nothing if they don't fit.
pub fn edge_parts(buf: &mut Buffer, region: Rect, y: u16, parts: &[(String, Style)], s: &Styles) {
    let w = parts.iter().map(|(t, _)| t.width() as u16).sum::<u16>() + 2;
    let Some(mut x) = region.right().checked_sub(w + 1) else {
        return;
    };
    buf.set_string(x, y, "┘", s.border);
    x += 1;
    for (t, style) in parts {
        buf.set_string(x, y, t, *style);
        x += t.width() as u16;
    }
    buf.set_string(x, y, "└", s.border);
}

/// `s` cut to `w` columns with a trailing "…" if it doesn't fit.
pub fn cut(s: &str, w: usize) -> String {
    if s.width() <= w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if used + cw > w.saturating_sub(1) {
            break;
        }
        used += cw;
        out.push(ch);
    }
    out + "…"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lit_ring_colors_the_edge_and_leaves_the_inside() {
        let area = Rect::new(0, 0, 6, 4);
        let mut buf = Buffer::empty(area);
        light_ring(&mut buf, area, MARK);
        assert_eq!(buf[(0, 0)].fg, color::color(MARK));
        assert_eq!(buf[(5, 3)].fg, color::color(MARK));
        assert_ne!(buf[(2, 1)].fg, color::color(MARK));
    }

    #[test]
    fn unframe_keeps_edge_text_and_other_colors() {
        let s = Styles::new(&crate::colors::Colors::default().resolve());
        let area = Rect::new(0, 0, 12, 3);
        let mut buf = Buffer::empty(area);
        ratatui::widgets::Widget::render(s.frame().title_top(s.title("abc")), area, &mut buf);
        buf.set_string(8, 2, "──", Style::new().fg(color::color(DIM)));
        unframe(&mut buf, area, s.border);
        let row = |y| (0..12).map(|x| buf[(x, y)].symbol()).collect::<String>();
        assert_eq!(row(0), "   abc      ");
        assert_eq!(row(1), "            ");
        assert_eq!(row(2), "        ──  ");
    }

    #[test]
    fn the_grab_bar_sits_mid_edge_or_beside_text_there() {
        let s = Styles::new(&crate::colors::Colors::default().resolve());
        let area = Rect::new(0, 0, 40, 4);
        let mut buf = Buffer::empty(area);
        ratatui::widgets::Widget::render(s.frame().title_top(s.title("cpu")), area, &mut buf);
        let at = buttons(&buf, area, s.border);
        assert_eq!((at.menu.x, at.menu.y), (8, 0), "after the title");
        assert_eq!(at.mv, Rect::new(17, 0, GRIP_W, 1), "mid-edge");
        assert_eq!((at.close.x, at.close.y), (38, 0));
        // A field straight after the title: `≡` goes after both.
        let mut two = buf.clone();
        two.set_string(7, 0, "─┐", s.border);
        two.set_string(9, 0, "/f", s.text);
        two.set_string(11, 0, "┌", s.border);
        assert_eq!(buttons(&two, area, s.border).menu, Rect::new(13, 0, 1, 1));
        buf.set_string(16, 0, "text", s.text);
        let at = buttons(&buf, area, s.border);
        assert!(
            at.mv.y == 0 && !at.mv.intersects(Rect::new(15, 0, 6, 1)),
            "{at:?}"
        );
        assert!(at.mv.x.abs_diff(17) <= 8, "still near the middle: {at:?}");
    }

    #[test]
    fn frame_mode_steps_and_auto_hides_in_panes() {
        assert_eq!(FrameMode::On.step(1), FrameMode::Corners);
        assert_eq!(FrameMode::Corners.step(1), FrameMode::Off);
        assert_eq!(FrameMode::On.step(-1), FrameMode::Auto);
        assert_eq!(FrameMode::Auto.step(1), FrameMode::On);
        assert!(FrameMode::Auto.shown(false));
        assert!(!FrameMode::Auto.shown(true));
        assert!(FrameMode::On.shown(true));
        assert_eq!(FrameMode::Corners.drawn(true), Drawn::Corners);
        assert!(FrameMode::Corners.shown(true), "keeps the ring's cells");
        assert_eq!(FrameMode::Off.drawn(false), Drawn::Nothing);
        let c: FrameMode = toml::from_str::<toml::Table>("f = \"corners\"").unwrap()["f"]
            .clone()
            .try_into()
            .unwrap();
        assert_eq!((c, c.label()), (FrameMode::Corners, "corners"));
    }

    #[test]
    fn corners_keep_short_arms_and_edge_text_without_brackets() {
        let s = Styles::new(&crate::colors::Colors::default().resolve());
        let area = Rect::new(0, 0, 16, 6);
        let mut buf = Buffer::empty(area);
        let block = s
            .frame()
            .title_top(s.title("abc"))
            .title_top(s.menu())
            .title_bottom(Line::from_iter(s.bottom("ok", s.plain)).right_aligned());
        ratatui::widgets::Widget::render(block, area, &mut buf);
        buf.set_string(8, 5, "──", Style::new().fg(color::color(DIM)));
        corners_only(&mut buf, area, s.border);
        let row = |y| (0..16).map(|x| buf[(x, y)].symbol()).collect::<String>();
        assert_eq!(row(0), "╭─ abc       ≡ ╮");
        assert_eq!(row(1), "│              │");
        assert_eq!(row(2), "                ");
        assert_eq!(row(3), "                ");
        assert_eq!(row(4), "│              │");
        assert_eq!(row(5), "╰──     ──  ok ╯");
    }

    #[test]
    fn cut_adds_an_ellipsis_only_when_needed() {
        assert_eq!(cut("abc", 3), "abc");
        assert_eq!(cut("abcdef", 4), "abc…");
        assert_eq!(cut("日本語", 4), "日…");
    }
}
