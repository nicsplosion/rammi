//! Text in the frame's edges: `─┐title┌` at the left of the top edge, `┐value┌` before
//! the corner at its right, `┘label└` at the right of the bottom edge.

use rammi::frame::{Styles, cut};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use unicode_width::UnicodeWidthStr;

/// Columns kept clear at the right of the top edge, before the corner.
pub const MENU_W: u16 = 4;

/// `─┐text┌` from the box's left; returns the first column after it.
pub fn title(buf: &mut Buffer, area: Rect, text: &str, s: &Styles) -> u16 {
    let room = area.width.saturating_sub(MENU_W + 2);
    if room < 5 {
        return area.x;
    }
    let text = cut(text, room as usize - 3);
    let x = area.x + 1;
    buf.set_string(x, area.y, "─┐", s.border);
    buf.set_string(x + 2, area.y, &text, s.text);
    let end = x + 2 + text.width() as u16;
    buf.set_string(end, area.y, "┌", s.border);
    end + 1
}

/// `┐parts┌` ending a few columns before the corner, not reaching left of `from`. Parts that don't
/// fit are dropped from the end.
pub fn right(buf: &mut Buffer, area: Rect, from: u16, parts: &[(String, Style)], s: &Styles) {
    let end = area.right().saturating_sub(MENU_W + 1);
    let room = end.saturating_sub(from + 1) as usize;
    let mut n = parts.len();
    let width = |n: usize| parts[..n].iter().map(|(t, _)| t.width()).sum::<usize>() + 2;
    while n > 0 && width(n) > room {
        n -= 1;
    }
    if n == 0 {
        return;
    }
    let mut x = end - width(n) as u16;
    buf.set_string(x, area.y, "┐", s.border);
    x += 1;
    for (text, style) in &parts[..n] {
        buf.set_string(x, area.y, text, *style);
        x += text.width() as u16;
    }
    buf.set_string(x, area.y, "┌", s.border);
}

/// `┘text└` at the right of the bottom edge; returns the column of its `┘` (the box's
/// right edge when nothing fits).
pub fn bottom(buf: &mut Buffer, area: Rect, text: &str, style: Style, s: &Styles) -> u16 {
    let inside = area.width.saturating_sub(2);
    if inside < 6 {
        return area.right().saturating_sub(1);
    }
    let text = cut(text, inside as usize - 4);
    let w = text.width() as u16 + 2;
    let x = area.right() - 2 - w;
    let y = area.bottom() - 1;
    buf.set_string(x, y, "┘", s.border);
    buf.set_string(x + 1, y, &text, style);
    buf.set_string(x + w - 1, y, "└", s.border);
    x
}

/// `─┘text└` at the left of the bottom edge, ending at least one column before `until`;
/// cut to fit, left out when fewer than 3 columns of it would.
pub fn bottom_left(buf: &mut Buffer, area: Rect, text: &str, style: Style, s: &Styles, until: u16) {
    let x = area.x + 2;
    let room = until
        .min(area.right().saturating_sub(1))
        .saturating_sub(x + 3) as usize;
    if room < 3 || area.height < 2 {
        return;
    }
    let text = cut(text, room);
    let y = area.bottom() - 1;
    buf.set_string(x, y, "┘", s.border);
    buf.set_string(x + 1, y, &text, style);
    buf.set_string(x + 1 + text.width() as u16, y, "└", s.border);
}
