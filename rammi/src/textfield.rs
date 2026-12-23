//! A one-line text field: typing, paste, cursor keys, and a view that scrolls to keep the
//! cursor visible. Settings lists draw it in place of a row's value (`list::Kind::Editing`).

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextField {
    chars: Vec<char>,
    /// 0..=chars.len().
    cursor: usize,
    /// The panel has keyboard focus, so typing reaches the field.
    pub focused: bool,
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    /// Enter: keep the text.
    Submit,
    /// Esc: drop the edit.
    Cancel,
    Edited,
    Ignored,
}

impl TextField {
    /// The field showing `text`, cursor at the end.
    pub fn of(text: &str) -> TextField {
        let chars: Vec<char> = text.chars().collect();
        TextField {
            cursor: chars.len(),
            chars,
            focused: false,
        }
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn insert(&mut self, c: char) {
        if c.is_control() {
            return;
        }
        self.chars.insert(self.cursor, c);
        self.cursor += 1;
    }

    /// Inserts `text` at the cursor; line breaks become spaces.
    pub fn paste(&mut self, text: &str) {
        let text = text.trim_end_matches(['\n', '\r']);
        for c in text.chars() {
            self.insert(if c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            });
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Key {
        if key.kind != KeyEventKind::Press && key.kind != KeyEventKind::Repeat {
            return Key::Ignored;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Enter => return Key::Submit,
            KeyCode::Esc => return Key::Cancel,
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.chars.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.chars.len(),
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.chars.remove(self.cursor);
            }
            KeyCode::Delete if self.cursor < self.chars.len() => {
                self.chars.remove(self.cursor);
            }
            KeyCode::Char('u') if ctrl => {
                self.chars.drain(..self.cursor);
                self.cursor = 0;
            }
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.chars.len(),
            KeyCode::Char(c) if !ctrl => self.insert(c),
            _ => return Key::Ignored,
        }
        Key::Edited
    }

    /// Draws the field into one row at `area`, scrolled so the cursor shows. Unfocused,
    /// with `hint` and the field empty, shows the hint instead.
    pub fn draw(&self, buf: &mut Buffer, area: Rect, style: Style, hint: Option<(&str, Style)>) {
        let w = area.width as usize;
        if w == 0 {
            return;
        }
        if self.chars.is_empty() && !self.focused {
            if let Some((hint, hint_style)) = hint {
                buf.set_stringn(area.x, area.y, hint, w, hint_style);
            }
            return;
        }
        // First char shown: the cursor (and a cell for it at the end) must fit.
        let width_between = |a: usize, b: usize| -> usize {
            self.chars[a..b]
                .iter()
                .map(|c| c.width().unwrap_or(0))
                .sum()
        };
        let mut start = 0;
        while start < self.cursor && width_between(start, self.cursor) + 1 > w {
            start += 1;
        }
        let mut x = area.x;
        let end = area.x + area.width;
        for (i, &c) in self.chars.iter().enumerate().skip(start) {
            let cw = c.width().unwrap_or(0) as u16;
            if x + cw > end {
                break;
            }
            let st = if self.focused && i == self.cursor {
                style.add_modifier(Modifier::REVERSED)
            } else {
                style
            };
            buf.set_string(x, area.y, c.to_string(), st);
            x += cw;
        }
        if self.focused && self.cursor == self.chars.len() && x < end {
            buf.set_string(x, area.y, " ", style.add_modifier(Modifier::REVERSED));
        }
    }

    /// Width of the text in columns.
    pub fn width(&self) -> usize {
        self.text().width()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn edits_at_the_cursor() {
        let mut f = TextField::of("Los Angele");
        f.key(press(KeyCode::Char('s')));
        assert_eq!(f.text(), "Los Angeles");
        f.key(press(KeyCode::Home));
        f.key(press(KeyCode::Delete));
        f.key(press(KeyCode::Char('l')));
        assert_eq!(f.text(), "los Angeles");
        f.key(press(KeyCode::End));
        f.paste(", CA\n");
        assert_eq!(f.text(), "los Angeles, CA");
        f.key(press(KeyCode::Backspace));
        assert_eq!((f.text().as_str(), f.cursor()), ("los Angeles, C", 14));
        f.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert_eq!(f.text(), "");
        assert_eq!(f.key(press(KeyCode::Enter)), Key::Submit);
        assert_eq!(f.key(press(KeyCode::Esc)), Key::Cancel);
    }

    #[test]
    fn scrolls_to_keep_the_cursor_in_view() {
        let area = Rect::new(0, 0, 6, 1);
        let mut buf = Buffer::empty(area);
        let mut f = TextField::of("abcdefghij");
        f.focused = true;
        f.draw(&mut buf, area, Style::new(), None);
        let shown: String = (0..6).map(|x| buf[(x, 0)].symbol().to_string()).collect();
        assert_eq!(shown, "fghij ");
        assert!(buf[(5, 0)].modifier.contains(Modifier::REVERSED));

        let mut buf = Buffer::empty(area);
        let empty = TextField::of("");
        empty.draw(&mut buf, area, Style::new(), Some(("type…", Style::new())));
        assert_eq!(buf[(0, 0)].symbol(), "t");
    }
}
