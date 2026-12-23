//! The color picker's hex field: six digits with a cursor.

use crate::color::{self as theme, Rgb};

const DIGITS: usize = 6;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HexField {
    /// Lowercase hex digits, without the `#`; at most six.
    digits: String,
    /// 0..=digits.len().
    cursor: usize,
}

impl HexField {
    /// The field showing `color`, cursor at the end.
    pub fn of(color: Option<Rgb>) -> HexField {
        let digits = color
            .map(|c| theme::to_hex(c)[1..].to_string())
            .unwrap_or_default();
        HexField {
            cursor: digits.len(),
            digits,
        }
    }

    pub fn digits(&self) -> &str {
        &self.digits
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The color, once all six digits are in.
    pub fn color(&self) -> Option<Rgb> {
        theme::hex(&format!("#{}", self.digits))
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.digits.len());
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.digits.len();
    }

    /// Overwrites the digit under the cursor, or appends at the end; then moves right.
    pub fn type_char(&mut self, c: char) {
        if !c.is_ascii_hexdigit() {
            return;
        }
        let c = c.to_ascii_lowercase();
        if self.cursor < self.digits.len() {
            self.digits
                .replace_range(self.cursor..self.cursor + 1, c.encode_utf8(&mut [0; 4]));
        } else if self.digits.len() < DIGITS {
            self.digits.push(c);
        } else {
            return;
        }
        self.cursor += 1;
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.digits.remove(self.cursor);
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.digits.len() {
            self.digits.remove(self.cursor);
        }
    }

    /// Raises (`by > 0`) or lowers the digit under the cursor, wrapping f→0.
    pub fn step_digit(&mut self, by: i8) {
        let Some(d) = self
            .digits
            .get(self.cursor..self.cursor + 1)
            .and_then(|d| u8::from_str_radix(d, 16).ok())
        else {
            return;
        };
        let d = (d as i16 + by as i16).rem_euclid(16) as u32;
        let c = char::from_digit(d, 16).expect("0..16 is a hex digit");
        self.digits
            .replace_range(self.cursor..self.cursor + 1, c.encode_utf8(&mut [0; 4]));
    }

    /// Pasted text: a whole color replaces the field; otherwise its hex digits are typed.
    pub fn paste(&mut self, text: &str) {
        match theme::parse_color_text(text) {
            Some(c) => *self = HexField::of(Some(c)),
            None => text.chars().for_each(|c| self.type_char(c)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(s: &str, cursor: usize) -> HexField {
        HexField {
            digits: s.into(),
            cursor,
        }
    }

    #[test]
    fn typing_overwrites_under_the_cursor() {
        let mut f = HexField::of(Some((0xee, 0xee, 0xee)));
        f.home();
        for c in "12AB".chars() {
            f.type_char(c);
        }
        assert_eq!(f, field("12abee", 4));
        f.end();
        f.type_char('0');
        assert_eq!(
            f.digits(),
            "12abee",
            "full field, cursor at the end: ignored"
        );
    }

    #[test]
    fn editing_at_the_cursor() {
        let mut f = field("e6500a", 3);
        f.backspace();
        assert_eq!(f, field("e600a", 2));
        assert_eq!(f.color(), None);
        f.delete();
        assert_eq!(f, field("e60a", 2));
        f.type_char('5');
        f.type_char('0');
        assert_eq!(f, field("e650", 4));
        f.end();
        f.type_char('0');
        f.type_char('a');
        assert_eq!(f.color(), Some((0xe6, 0x50, 0x0a)));
    }

    #[test]
    fn arrows_move_and_step_digits() {
        let mut f = field("e6500a", 6);
        f.left();
        f.left();
        f.step_digit(1);
        assert_eq!(f.digits(), "e6501a");
        f.right();
        f.step_digit(-1);
        assert_eq!(f.digits(), "e65019");
        f.home();
        f.step_digit(2);
        assert_eq!(f.digits(), "065019", "wraps past f");
        f.home();
        f.left();
        assert_eq!(f.cursor(), 0);
    }

    #[test]
    fn pasting() {
        let mut f = field("e6", 2);
        f.paste("color: #123abc;");
        assert_eq!(f, field("123abc", 6));
        let mut f = field("", 0);
        f.paste("12 34");
        assert_eq!(f.digits(), "1234");
    }
}
