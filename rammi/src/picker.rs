//! The color picker: a header with an editable hex field and ✔ ✖, over a scrolling
//! stripe of swatches, or a grid of them where there are rows for one (`GRID_ROWS`).
//!
//!   │ Border  #e6500a▏                        ✔  ✖  │
//!   │ ◀ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██ ██   ▶ │
//!   │          ▔▔                                   │
//!
//! The header and the mark under the current color are dropped when rows are short.
//! Picking previews at once; the app applies each color and restores `original()` on cancel.
//!
//! Where there is room for it (`place`), the picker is a dialog over the settings instead
//! (`draw_dialog`): the hex field, the theme's own colors, an even grid of hues (columns)
//! by lightness (rows) over a row of grays, and ok / cancel at its bottom right.

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Clear, Widget};
use unicode_width::UnicodeWidthStr;

use crate::color::{self, DIM, Rgb};
use crate::colors::palette;
use crate::frame::{
    ACCEPT, ACCEPT_COLOR, CANCEL, CANCEL_COLOR, Styles, accept_cancel, accept_cancel_big, cut,
};
use crate::hexfield::HexField;

/// From this many rows the swatches are a grid, not one stripe.
const GRID_ROWS: u16 = 5;

/// The dialog's size, its border included.
pub const DIALOG: (u16, u16) = (52, 16);
/// Hues across the dialog's grid, two cells each.
const HUES: usize = 24;
/// The grid's rows of hues, light to dark.
const LIGHTS: [f64; 7] = [0.86, 0.76, 0.66, 0.55, 0.44, 0.33, 0.22];
const SATURATION: f64 = 0.85;
/// The theme's own colors shown over the grid, at most.
const THEME_COLORS: usize = 16;

/// The dialog's grid: a row of `HUES` hues for each of `LIGHTS`, then a row of grays from
/// white to near black.
pub fn grid() -> Vec<Vec<Rgb>> {
    let mut rows: Vec<Vec<Rgb>> = LIGHTS
        .iter()
        .map(|&l| {
            (0..HUES)
                .map(|h| color::hsl(h as f64 * 360.0 / HUES as f64, SATURATION, l))
                .collect()
        })
        .collect();
    let grays = (0..HUES)
        .map(|i| {
            let v = (0xff - i * (0xff - 0x10) / (HUES - 1)) as u8;
            (v, v, v)
        })
        .collect();
    rows.push(grays);
    rows
}

/// Where the dialog goes inside `bounds`: beside `anchor` (the swatch that opened it) when
/// there is the width, else under or over it, else centered. `None`: `bounds` is too small
/// for a dialog.
pub fn place(bounds: Rect, anchor: Option<Rect>) -> Option<Rect> {
    let (w, h) = DIALOG;
    if bounds.width < w || bounds.height < h {
        return None;
    }
    let max_x = bounds.right() - w;
    let max_y = bounds.bottom() - h;
    let Some(a) = anchor else {
        return Some(Rect::new(
            bounds.x + (bounds.width - w) / 2,
            bounds.y + (bounds.height - h) / 2,
            w,
            h,
        ));
    };
    let beside_y = a.y.saturating_sub(2).clamp(bounds.y, max_y);
    let (x, y) = if a.right() + 1 + w <= bounds.right() {
        (a.right() + 1, beside_y)
    } else if a.x > bounds.x + w {
        (a.x - 1 - w, beside_y)
    } else {
        let x = a.x.saturating_sub(2).clamp(bounds.x, max_x);
        let y = if a.bottom() + h <= bounds.bottom() {
            a.bottom()
        } else if a.y >= bounds.y + h {
            a.y - h
        } else {
            max_y
        };
        (x, y)
    };
    Some(Rect::new(x, y, w, h))
}

/// Black or white, whichever shows on `c`.
fn on(c: Rgb) -> Color {
    let luma = 0.299 * f64::from(c.0) + 0.587 * f64::from(c.1) + 0.114 * f64::from(c.2);
    if luma > 140.0 {
        Color::Black
    } else {
        Color::White
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    /// Preview this color; `true` also accepts it (when the picker is too short for ✔).
    Color(Rgb, bool),
    /// Scroll a page back (-1) or forward (+1).
    Page(i8),
    Accept,
    Cancel,
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Accept,
    Cancel,
    /// The field changed; its color, once complete.
    Edited(Option<Rgb>),
    Ignored,
}

#[derive(Clone, Debug)]
pub struct Picker {
    pub hex: HexField,
    original: Option<Rgb>,
    /// First swatch shown; `None`: scroll to the current color when drawing.
    scroll: Option<usize>,
    /// Swatches that fit, as last drawn.
    visible: usize,
    /// The terminal has keyboard focus (a panel only takes it while picking).
    pub focused: bool,
    /// Draw ✔ ✖ at double size over the header and stripe rows. The app must then send
    /// `take_escapes()` after each draw.
    pub big_icons: bool,
    escapes: String,
}

impl Picker {
    pub fn open(current: Option<Rgb>) -> Picker {
        Picker {
            hex: HexField::of(current),
            original: current,
            scroll: None,
            visible: 1,
            focused: false,
            big_icons: false,
            escapes: String::new(),
        }
    }

    /// Escape codes from the last draw (the double-size ✔ ✖); empty unless `big_icons`.
    pub fn take_escapes(&mut self) -> String {
        std::mem::take(&mut self.escapes)
    }

    /// The color when the picker opened.
    pub fn original(&self) -> Option<Rgb> {
        self.original
    }

    /// A swatch was picked: show it in the field.
    pub fn show(&mut self, c: Rgb) {
        self.hex = HexField::of(Some(c));
    }

    /// Scroll by `by` swatches; the upper bound is applied when drawing.
    pub fn scroll(&mut self, by: isize) {
        self.scroll = Some(self.scroll.unwrap_or(0).saturating_add_signed(by));
    }

    pub fn page(&mut self, dir: i8) {
        self.scroll(dir as isize * self.visible as isize);
    }

    pub fn key(&mut self, key: KeyEvent) -> Key {
        if key.kind != KeyEventKind::Press && key.kind != KeyEventKind::Repeat {
            return Key::Ignored;
        }
        let f = &mut self.hex;
        match key.code {
            KeyCode::Enter => return Key::Accept,
            KeyCode::Esc => return Key::Cancel,
            KeyCode::Left => f.left(),
            KeyCode::Right => f.right(),
            KeyCode::Home => f.home(),
            KeyCode::End => f.end(),
            KeyCode::Up => f.step_digit(1),
            KeyCode::Down => f.step_digit(-1),
            KeyCode::Backspace => f.backspace(),
            KeyCode::Delete => f.delete(),
            KeyCode::Char(c) => f.type_char(c),
            _ => return Key::Ignored,
        }
        self.edited()
    }

    pub fn paste(&mut self, text: &str) -> Key {
        self.hex.paste(text);
        self.edited()
    }

    fn edited(&mut self) -> Key {
        let c = self.hex.color();
        if c.is_some() {
            self.scroll = None;
        }
        Key::Edited(c)
    }

    /// Draws the picker for the color `label`, now `current`, into `inside`.
    pub fn draw(
        &mut self,
        buf: &mut Buffer,
        inside: Rect,
        label: &str,
        current: Option<Rgb>,
        s: &Styles,
    ) -> Vec<(Rect, Hit)> {
        let mut hits = Vec::new();
        if inside.height == 0 || inside.width < 6 {
            return hits;
        }
        let palette = palette();
        let rows = inside.height;
        let mut y = inside.y;
        let big = self.big_icons && rows >= 2;
        if rows >= 2 {
            self.draw_header(buf, inside, label, s, &mut hits);
            y += 1;
        }

        // "◀ " swatches "▶", each swatch "██ ".
        let left = inside.x + 1;
        let right = inside.right().saturating_sub(if big { 10 } else { 2 });
        let per_line = (right.saturating_sub(left + 2) / 3).max(1) as usize;
        // With the rows for it, a grid: a line of swatches every other row, the row
        // between for the mark under the current color.
        let lines = if rows >= GRID_ROWS {
            usize::from((rows - 1) / 2)
        } else {
            1
        };
        let visible = per_line * lines;
        self.visible = visible;
        let max_scroll = palette.len().saturating_sub(visible);
        let at = palette.iter().position(|c| Some(*c) == current);
        let scroll = self
            .scroll
            .unwrap_or_else(|| at.unwrap_or(0).saturating_sub(visible / 2))
            .min(max_scroll);
        // A grid pages by whole lines, so the colors keep their columns.
        let scroll = if lines > 1 {
            scroll.div_ceil(per_line) * per_line
        } else {
            scroll
        };
        self.scroll = Some(scroll);

        let lit = |on: bool| if on { s.text } else { s.dim };
        buf.set_string(left, y, "◀", lit(scroll > 0));
        buf.set_string(right, y, "▶", lit(scroll < max_scroll));
        hits.push((Rect::new(left, y, 2, 1), Hit::Page(-1)));
        hits.push((Rect::new(right.saturating_sub(1), y, 2, 1), Hit::Page(1)));
        for (k, &c) in palette.iter().enumerate().skip(scroll).take(visible) {
            let n = k - scroll;
            let sx = left + 2 + 3 * (n % per_line) as u16;
            let sy = y + 2 * (n / per_line) as u16;
            buf.set_string(sx, sy, "██", Style::new().fg(color::color(c)));
            hits.push((Rect::new(sx, sy, 2, 1), Hit::Color(c, rows < 2)));
            if Some(k) == at && rows >= 3 {
                buf.set_string(sx, sy + 1, "▔▔", s.text);
            }
        }
        hits
    }

    fn draw_header(
        &mut self,
        buf: &mut Buffer,
        inside: Rect,
        label: &str,
        s: &Styles,
        hits: &mut Vec<(Rect, Hit)>,
    ) {
        let y = inside.y;
        buf.set_string(inside.x + 1, y, label, s.plain);
        let fx = inside.x + 3 + label.width() as u16;
        self.draw_hex(buf, fx, y, s);
        let right = inside.right().saturating_sub(1);
        let after = fx + 8;
        if !self.focused {
            let icons = if self.big_icons { 8 } else { 6 };
            let room = right.saturating_sub(icons).saturating_sub(after + 2);
            let hint = cut("click, then type or paste", room as usize);
            buf.set_string(after + 1, y, hint, s.plain);
        }
        let (accept, cancel) = if self.big_icons {
            let (a, c, escapes) = accept_cancel_big(buf, right, y);
            self.escapes = escapes;
            (a, c)
        } else {
            accept_cancel(buf, right, y)
        };
        hits.push((accept, Hit::Accept));
        hits.push((cancel, Hit::Cancel));
    }

    /// "#e6500a" at `fx, y`, in its own color once it's a whole color. While the panel has
    /// the keyboard the cursor shows as a highlighted digit (or space).
    fn draw_hex(&self, buf: &mut Buffer, fx: u16, y: u16, s: &Styles) {
        let digits = self.hex.digits();
        let digit_style = match self.hex.color() {
            Some(c) => Style::new()
                .fg(color::color(c))
                .add_modifier(Modifier::BOLD),
            None => s.plain.fg(color::color(DIM)),
        };
        buf.set_string(fx, y, "#", digit_style);
        for (k, c) in digits.chars().chain([' ']).enumerate() {
            let cursor = self.focused && k == self.hex.cursor();
            if k < digits.len() || cursor {
                let style = if cursor {
                    digit_style.add_modifier(Modifier::REVERSED)
                } else {
                    digit_style
                };
                buf.set_string(fx + 1 + k as u16, y, c.to_string(), style);
            }
        }
    }

    /// Draws the picker as a dialog filling `area` (from `place`): a frame named `label`,
    /// the hex field with the color before and now, `theme`'s colors, the grid, and
    /// ok / cancel at the bottom right. Nothing scrolls.
    pub fn draw_dialog(
        &mut self,
        buf: &mut Buffer,
        area: Rect,
        label: &str,
        current: Option<Rgb>,
        theme: &[Rgb],
        s: &Styles,
    ) -> Vec<(Rect, Hit)> {
        let mut hits = Vec::new();
        self.escapes.clear();
        Clear.render(area, buf);
        let block = s.frame().title(format!(" {label} ")).title_style(s.text);
        let inner = block.inner(area);
        block.render(area, buf);
        let x = inner.x + 1;
        let right = inner.right().saturating_sub(1);
        let swatch = |c: Rgb| Style::new().fg(color::color(c));

        let mut y = inner.y;
        buf.set_string(x, y, "Hex", s.plain);
        self.draw_hex(buf, x + 5, y, s);
        if !self.focused {
            buf.set_string(x + 15, y, "click, then type or paste", s.soft);
        }
        // The color it had, then the color it has.
        if let Some(c) = self.original {
            buf.set_string(right.saturating_sub(7), y, "██", swatch(c));
        }
        buf.set_string(right.saturating_sub(4), y, "▶", s.dim);
        if let Some(c) = current {
            buf.set_string(right.saturating_sub(2), y, "██", swatch(c));
        }

        y += 2;
        buf.set_string(x, y, "Theme", s.plain);
        let mut shown: Vec<Rgb> = Vec::new();
        for &c in theme {
            if !shown.contains(&c) && shown.len() < THEME_COLORS {
                shown.push(c);
            }
        }
        for (k, &c) in shown.iter().enumerate() {
            let sx = x + 7 + 3 * k as u16;
            if sx + 2 > right {
                break;
            }
            buf.set_string(sx, y, "██", swatch(c));
            hits.push((Rect::new(sx, y, 2, 1), Hit::Color(c, false)));
        }

        y += 2;
        for (row, colors) in grid().iter().enumerate() {
            for (col, &c) in colors.iter().enumerate() {
                let (sx, sy) = (x + 2 * col as u16, y + row as u16);
                let mark = if Some(c) == current { "[]" } else { "  " };
                let style = Style::new()
                    .bg(color::color(c))
                    .fg(on(c))
                    .add_modifier(Modifier::BOLD);
                buf.set_string(sx, sy, mark, style);
                hits.push((Rect::new(sx, sy, 2, 1), Hit::Color(c, false)));
            }
        }

        let y = inner.bottom().saturating_sub(1);
        let button = |c: Rgb| {
            Style::new()
                .bg(color::color(c))
                .fg(Color::Black)
                .add_modifier(Modifier::BOLD)
        };
        let cancel = format!(" {CANCEL} cancel ");
        let ok = format!(" {ACCEPT} ok ");
        let cx = right.saturating_sub(cancel.width() as u16);
        let ax = cx.saturating_sub(ok.width() as u16 + 2);
        buf.set_string(ax, y, &ok, button(ACCEPT_COLOR));
        buf.set_string(cx, y, &cancel, button(CANCEL_COLOR));
        hits.push((Rect::new(ax, y, ok.width() as u16, 1), Hit::Accept));
        hits.push((Rect::new(cx, y, cancel.width() as u16, 1), Hit::Cancel));
        hits
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::KeyModifiers;

    use super::*;
    use crate::colors::Colors;

    fn render(p: &mut Picker, current: Option<Rgb>) -> (String, Vec<(Rect, Hit)>) {
        let area = Rect::new(0, 0, 54, 4);
        let mut buf = Buffer::empty(area);
        let s = Styles::new(&Colors::default().resolve());
        let hits = p.draw(&mut buf, area, "Text", current, &s);
        let text = (0..4)
            .map(|y| (0..54).map(|x| buf[(x, y)].symbol()).collect::<String>() + "\n")
            .collect();
        (text, hits)
    }

    #[test]
    fn shows_a_stripe_and_marks_the_current_color() {
        let c = Some((0xee, 0xee, 0xee));
        let mut p = Picker::open(c);
        let (screen, _) = render(&mut p, c);
        assert!(screen.contains("✔  ✖"));
        assert!(screen.contains("click, then type or paste"));
        p.focused = true;
        let (screen, hits) = render(&mut p, c);
        assert!(!screen.contains("click, then"));
        assert!(screen.contains("#eeeeee"));
        assert!(screen.contains("▔▔"));
        let swatches = hits
            .iter()
            .filter(|(_, h)| matches!(h, Hit::Color(..)))
            .count();
        assert!(swatches >= 10);
    }

    #[test]
    fn with_rows_to_spare_the_swatches_are_a_grid() {
        let mut p = Picker::open(None);
        let area = Rect::new(0, 0, 40, 9);
        let mut buf = Buffer::empty(area);
        let s = Styles::new(&crate::colors::Colors::default().resolve());
        let hits = p.draw(&mut buf, area, "Border", None, &s);
        let colors: Vec<Rect> = hits
            .iter()
            .filter(|(_, h)| matches!(h, Hit::Color(..)))
            .map(|(r, _)| *r)
            .collect();
        let per_line = colors.iter().filter(|r| r.y == 1).count();
        assert!(per_line > 1);
        // Four lines of swatches on rows 1, 3, 5, 7, each color under the one above.
        assert_eq!(colors.len(), 4 * per_line);
        assert_eq!(colors[per_line], Rect::new(colors[0].x, 3, 2, 1));
        assert_eq!(colors.last().unwrap().y, 7);
        // A page on is a whole grid on.
        p.page(1);
        p.draw(&mut buf, area, "Border", None, &s);
        assert_eq!(p.scroll, Some(4 * per_line));
    }

    #[test]
    fn the_dialog_is_an_even_ordered_grid_with_buttons_at_the_bottom() {
        let area = place(Rect::new(0, 0, 80, 30), None).unwrap();
        assert_eq!((area.width, area.height), DIALOG);
        let g = grid();
        let current = Some(g[3][5]);
        let mut p = Picker::open(current);
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 30));
        let s = Styles::new(&Colors::default().resolve());
        let theme = [(1, 2, 3), (1, 2, 3), (4, 5, 6)];
        let hits = p.draw_dialog(&mut buf, area, "Accent", current, &theme, &s);
        let cells: Vec<Rect> = hits
            .iter()
            .filter(|(_, h)| matches!(h, Hit::Color(..)))
            .map(|(r, _)| *r)
            .collect();
        // Two theme colors (one was a repeat), then eight full rows of 24.
        assert_eq!(cells.len(), 2 + 8 * HUES);
        let first = cells[2];
        for (k, r) in cells[2..].iter().enumerate() {
            let (row, col) = ((k / HUES) as u16, (k % HUES) as u16);
            assert_eq!(*r, Rect::new(first.x + 2 * col, first.y + row, 2, 1));
        }
        let marked = cells[2 + 3 * HUES + 5];
        assert_eq!(buf[(marked.x, marked.y)].symbol(), "[");
        let accept = hits.iter().find(|(_, h)| *h == Hit::Accept).unwrap().0;
        let cancel = hits.iter().find(|(_, h)| *h == Hit::Cancel).unwrap().0;
        assert_eq!(accept.y, area.bottom() - 2);
        assert!(accept.right() < cancel.x && cancel.right() <= area.right() - 2);
        let title: String = (area.x..area.right())
            .map(|x| buf[(x, area.y)].symbol())
            .collect();
        assert!(title.contains(" Accent "));
    }

    #[test]
    fn the_dialog_opens_beside_its_swatch_or_under_it() {
        let bounds = Rect::new(1, 1, 120, 30);
        let (w, h) = DIALOG;
        assert_eq!(place(Rect::new(0, 0, w - 1, h), None), None);
        // Room to the right.
        let a = Rect::new(20, 10, 2, 1);
        assert_eq!(place(bounds, Some(a)), Some(Rect::new(23, 8, w, h)));
        // Only to the left.
        let a = Rect::new(100, 10, 2, 1);
        assert_eq!(place(bounds, Some(a)), Some(Rect::new(99 - w, 8, w, h)));
        // Neither: under the swatch, kept inside.
        let narrow = Rect::new(1, 1, 74, 30);
        let a = Rect::new(40, 5, 2, 1);
        let d = place(narrow, Some(a)).unwrap();
        assert_eq!(d.y, 6);
        assert!(d.right() <= narrow.right() && !d.intersects(a));
        // Low in the window: over it.
        let a = Rect::new(40, 28, 2, 1);
        assert_eq!(place(narrow, Some(a)).unwrap().bottom(), 28);
    }

    #[test]
    fn big_icons_span_two_rows_and_come_with_escapes() {
        let c = Some((0xee, 0xee, 0xee));
        let mut p = Picker::open(c);
        p.big_icons = true;
        let (screen, hits) = render(&mut p, c);
        assert!(!screen.contains('✔'));
        let escapes = p.take_escapes();
        assert!(escapes.contains("\x1b]66;s=2;✔") && escapes.contains("\x1b]66;s=2;✖"));
        assert!(p.take_escapes().is_empty());
        let accept = hits.iter().find(|(_, h)| *h == Hit::Accept).unwrap().0;
        assert_eq!(accept.height, 2);
        let last_page = hits.iter().find(|(_, h)| *h == Hit::Page(1)).unwrap().0;
        assert!(
            last_page.right() <= accept.x,
            "the stripe stops before the icons"
        );
    }

    #[test]
    fn keys_edit_the_field() {
        let mut p = Picker::open(Some((0x12, 0x3a, 0xbc)));
        let press = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(p.key(press(KeyCode::Backspace)), Key::Edited(None));
        assert_eq!(
            p.key(press(KeyCode::Char('d'))),
            Key::Edited(Some((0x12, 0x3a, 0xbd)))
        );
        assert_eq!(p.key(press(KeyCode::Esc)), Key::Cancel);
        assert_eq!(p.original(), Some((0x12, 0x3a, 0xbc)));
        assert_eq!(p.paste("#ffffff"), Key::Edited(Some((0xff, 0xff, 0xff))));
    }
}
