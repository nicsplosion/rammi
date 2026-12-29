//! A note's text while it is edited: lines, a cursor, a selection and undo. Columns count
//! characters. Moving up and down is the panel's, since it depends on how lines wrap.

/// A place between characters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

impl Pos {
    pub fn new(line: usize, col: usize) -> Pos {
        Pos { line, col }
    }
}

/// Edits of one kind in a row are undone together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edit {
    Typing,
    Erasing,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
struct Snap {
    lines: Vec<String>,
    cursor: Pos,
}

const UNDO_STEPS: usize = 200;
/// What Tab puts in, and Shift+Tab takes out.
const INDENT: &str = "  ";

#[derive(Clone, Debug)]
pub struct Buffer {
    /// Never empty.
    lines: Vec<String>,
    pub cursor: Pos,
    /// The selection's other end.
    pub anchor: Option<Pos>,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    last: Option<Edit>,
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// The byte offset of character `col` (the end if there are fewer).
fn byte(s: &str, col: usize) -> usize {
    s.char_indices().nth(col).map_or(s.len(), |(i, _)| i)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A list line's start: its indent, marker and the space after (`  - `, `1. `, `- [ ] `,
/// `> `), and the same for the line after it (the next number, an unticked box).
fn list_prefix(line: &str) -> Option<(usize, String)> {
    let indent: String = line
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let rest = &line[indent.len()..];
    let (marker, next) = if rest.starts_with("> ") {
        ("> ".to_string(), "> ".to_string())
    } else if ["- ", "* ", "+ "].iter().any(|m| rest.starts_with(m)) {
        let bullet = &rest[..2];
        let after = &rest[2..];
        let boxed = ["[ ] ", "[x] ", "[X] "]
            .iter()
            .any(|b| after.starts_with(b));
        if boxed {
            (rest[..6].to_string(), format!("{bullet}[ ] "))
        } else {
            (bullet.to_string(), bullet.to_string())
        }
    } else {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let after = &rest[digits.len()..];
        let n: u64 = digits.parse().ok()?;
        let sep = after.chars().next().filter(|c| *c == '.' || *c == ')')?;
        if !after[1..].starts_with(' ') {
            return None;
        }
        (format!("{digits}{sep} "), format!("{}{sep} ", n + 1))
    };
    Some((chars(&indent) + chars(&marker), format!("{indent}{next}")))
}

impl Buffer {
    /// `text` as lines; a final line break ends the last line rather than starting an
    /// empty one, and `\r` goes.
    pub fn of(text: &str) -> Buffer {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let body = text.strip_suffix('\n').unwrap_or(&text);
        Buffer {
            lines: body.split('\n').map(String::from).collect(),
            cursor: Pos::default(),
            anchor: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last: None,
        }
    }

    /// The text as a file holds it: every line ended, nothing at all for an empty note.
    pub fn text(&self) -> String {
        if self.is_empty() {
            return String::new();
        }
        let mut text = self.lines.join("\n");
        text.push('\n');
        text
    }

    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].is_empty()
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// Words, not counting Markdown's marks standing alone (`#`, `-`, `[x]`).
    pub fn words(&self) -> usize {
        let word = |w: &&str| w.chars().any(char::is_alphanumeric) && !matches!(*w, "[x]" | "[X]");
        (self.lines.iter())
            .map(|l| l.split_whitespace().filter(word).count())
            .sum()
    }

    fn len(&self, line: usize) -> usize {
        chars(&self.lines[line])
    }

    fn end(&self) -> Pos {
        let line = self.lines.len() - 1;
        Pos::new(line, self.len(line))
    }

    /// `p` moved onto the text.
    pub fn clamp(&self, p: Pos) -> Pos {
        let line = p.line.min(self.lines.len() - 1);
        Pos::new(line, p.col.min(self.len(line)))
    }

    /// The selection, first end first; `None` when nothing is selected.
    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let a = self.anchor.filter(|a| *a != self.cursor)?;
        Some((a.min(self.cursor), a.max(self.cursor)))
    }

    pub fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection()?;
        Some(self.slice(a, b))
    }

    fn slice(&self, a: Pos, b: Pos) -> String {
        if a.line == b.line {
            let l = &self.lines[a.line];
            return l[byte(l, a.col)..byte(l, b.col)].to_string();
        }
        let first = &self.lines[a.line];
        let mut out = first[byte(first, a.col)..].to_string();
        for l in &self.lines[a.line + 1..b.line] {
            out.push('\n');
            out.push_str(l);
        }
        let last = &self.lines[b.line];
        out.push('\n');
        out.push_str(&last[..byte(last, b.col)]);
        out
    }

    /// Before a change: keeps the state to come back to, unless this edit carries on the
    /// last one.
    fn mark(&mut self, edit: Edit) {
        if edit == Edit::Other || self.last != Some(edit) {
            self.undo.push(Snap {
                lines: self.lines.clone(),
                cursor: self.cursor,
            });
            if self.undo.len() > UNDO_STEPS {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last = Some(edit);
    }

    /// The next edit starts an undo step of its own (the cursor moved in between).
    fn settle(&mut self) {
        self.last = None;
    }

    pub fn undo(&mut self) -> bool {
        self.swap(true)
    }

    pub fn redo(&mut self) -> bool {
        self.swap(false)
    }

    fn swap(&mut self, back: bool) -> bool {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(snap) = from.pop() else {
            return false;
        };
        to.push(Snap {
            lines: std::mem::replace(&mut self.lines, snap.lines),
            cursor: self.cursor,
        });
        self.cursor = snap.cursor;
        self.anchor = None;
        self.last = None;
        true
    }

    fn remove(&mut self, a: Pos, b: Pos) {
        let tail = {
            let l = &self.lines[b.line];
            l[byte(l, b.col)..].to_string()
        };
        let at = byte(&self.lines[a.line], a.col);
        self.lines[a.line].truncate(at);
        self.lines[a.line].push_str(&tail);
        self.lines.drain(a.line + 1..=b.line);
        self.cursor = a;
        self.anchor = None;
    }

    fn put(&mut self, text: &str) {
        let Pos { line, col } = self.cursor;
        let at = byte(&self.lines[line], col);
        let tail = self.lines[line].split_off(at);
        let mut parts = text.split('\n');
        self.lines[line].push_str(parts.next().unwrap_or(""));
        let mut last = line;
        for part in parts {
            last += 1;
            self.lines.insert(last, part.to_string());
        }
        self.cursor = Pos::new(last, self.len(last));
        self.lines[last].push_str(&tail);
    }

    /// Removes the selection as part of a larger edit. True if there was one.
    fn drop_selection(&mut self) -> bool {
        match self.selection() {
            Some((a, b)) => {
                self.remove(a, b);
                true
            }
            None => {
                self.anchor = None;
                false
            }
        }
    }

    /// Types `c` over the selection.
    pub fn insert(&mut self, c: char) {
        if c.is_control() && c != '\t' {
            return;
        }
        let edit = match (self.selection(), c.is_whitespace()) {
            (None, false) => Edit::Typing,
            _ => Edit::Other,
        };
        self.mark(edit);
        self.drop_selection();
        self.put(c.encode_utf8(&mut [0; 4]));
    }

    /// Puts `text` (pasted, so of any length and with line breaks) over the selection.
    pub fn insert_text(&mut self, text: &str) {
        let text: String = text
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .chars()
            .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
            .collect();
        if text.is_empty() {
            return;
        }
        self.mark(Edit::Other);
        self.drop_selection();
        self.put(&text);
    }

    /// Enter: a new line. After a list item the list goes on (the next number, an empty
    /// box); on an item with nothing in it yet, the list ends instead.
    pub fn newline(&mut self) {
        self.mark(Edit::Other);
        if self.drop_selection() {
            self.put("\n");
            return;
        }
        let Pos { line, col } = self.cursor;
        match list_prefix(&self.lines[line]) {
            Some((len, _)) if self.len(line) == len && col == len => {
                self.lines[line].clear();
                self.cursor.col = 0;
            }
            Some((len, next)) if col >= len => self.put(&format!("\n{next}")),
            _ => self.put("\n"),
        }
    }

    pub fn backspace(&mut self) {
        if self.selection().is_some() {
            self.mark(Edit::Other);
            self.drop_selection();
            return;
        }
        let to = self.cursor;
        let from = self.left_of(to);
        if from != to {
            self.mark(if from.line == to.line {
                Edit::Erasing
            } else {
                Edit::Other
            });
            self.remove(from, to);
        }
    }

    pub fn delete(&mut self) {
        if self.selection().is_some() {
            self.mark(Edit::Other);
            self.drop_selection();
            return;
        }
        let from = self.cursor;
        let to = self.right_of(from);
        if from != to {
            self.mark(if from.line == to.line {
                Edit::Erasing
            } else {
                Edit::Other
            });
            self.remove(from, to);
        }
    }

    /// Removes the word before the cursor (or the selection).
    pub fn backspace_word(&mut self) {
        self.mark(Edit::Other);
        if !self.drop_selection() {
            let to = self.cursor;
            self.remove(self.word_left_of(to), to);
        }
    }

    /// Removes the selection and returns its text.
    pub fn cut(&mut self) -> Option<String> {
        let text = self.selected_text()?;
        self.mark(Edit::Other);
        self.drop_selection();
        Some(text)
    }

    fn left_of(&self, p: Pos) -> Pos {
        match p {
            Pos { line: 0, col: 0 } => p,
            Pos { line, col: 0 } => Pos::new(line - 1, self.len(line - 1)),
            Pos { line, col } => Pos::new(line, col - 1),
        }
    }

    fn right_of(&self, p: Pos) -> Pos {
        if p.col < self.len(p.line) {
            Pos::new(p.line, p.col + 1)
        } else if p.line + 1 < self.lines.len() {
            Pos::new(p.line + 1, 0)
        } else {
            p
        }
    }

    fn word_left_of(&self, p: Pos) -> Pos {
        if p.col == 0 {
            return self.left_of(p);
        }
        let cs: Vec<char> = self.lines[p.line].chars().collect();
        let mut col = p.col;
        while col > 0 && !is_word(cs[col - 1]) {
            col -= 1;
        }
        while col > 0 && is_word(cs[col - 1]) {
            col -= 1;
        }
        Pos::new(p.line, col)
    }

    fn word_right_of(&self, p: Pos) -> Pos {
        let cs: Vec<char> = self.lines[p.line].chars().collect();
        if p.col >= cs.len() {
            return self.right_of(p);
        }
        let mut col = p.col;
        while col < cs.len() && !is_word(cs[col]) {
            col += 1;
        }
        while col < cs.len() && is_word(cs[col]) {
            col += 1;
        }
        Pos::new(p.line, col)
    }

    /// Moves the cursor to `to`; `select` keeps (or starts) a selection from where it was.
    pub fn go(&mut self, to: Pos, select: bool) {
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = self.clamp(to);
        self.settle();
    }

    pub fn left(&mut self, select: bool) {
        let to = match self.selection() {
            Some((a, _)) if !select => a,
            _ => self.left_of(self.cursor),
        };
        self.go(to, select);
    }

    pub fn right(&mut self, select: bool) {
        let to = match self.selection() {
            Some((_, b)) if !select => b,
            _ => self.right_of(self.cursor),
        };
        self.go(to, select);
    }

    pub fn word_left(&mut self, select: bool) {
        self.go(self.word_left_of(self.cursor), select);
    }

    pub fn word_right(&mut self, select: bool) {
        self.go(self.word_right_of(self.cursor), select);
    }

    pub fn top(&mut self, select: bool) {
        self.go(Pos::default(), select);
    }

    pub fn bottom(&mut self, select: bool) {
        self.go(self.end(), select);
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(Pos::default());
        self.cursor = self.end();
        self.settle();
    }

    /// Selects the word at `p` (a double click).
    pub fn select_word(&mut self, p: Pos) {
        let p = self.clamp(p);
        let cs: Vec<char> = self.lines[p.line].chars().collect();
        let on = |i: usize| cs.get(i).copied().is_some_and(is_word);
        let (mut a, mut b) = (p.col, p.col);
        while a > 0 && on(a - 1) {
            a -= 1;
        }
        while on(b) {
            b += 1;
        }
        self.anchor = Some(Pos::new(p.line, a));
        self.cursor = Pos::new(p.line, b);
        self.settle();
    }

    /// The lines the selection touches (the cursor's alone without one).
    fn touched(&self) -> std::ops::RangeInclusive<usize> {
        match self.selection() {
            // A selection ending at a line's start doesn't take that line in.
            Some((a, b)) if b.col == 0 && b.line > a.line => a.line..=b.line - 1,
            Some((a, b)) => a.line..=b.line,
            None => self.cursor.line..=self.cursor.line,
        }
    }

    /// Tab: indents the selected lines, or the cursor's when it is a list item; otherwise
    /// types the indent.
    pub fn indent(&mut self) {
        let listed = list_prefix(&self.lines[self.cursor.line]).is_some();
        if self.selection().is_none() && !listed {
            self.mark(Edit::Other);
            self.put(INDENT);
            return;
        }
        self.mark(Edit::Other);
        let by = chars(INDENT);
        for line in self.touched() {
            self.lines[line].insert_str(0, INDENT);
            for p in [Some(&mut self.cursor), self.anchor.as_mut()]
                .into_iter()
                .flatten()
            {
                // An end at the line's start stays there, before the indent.
                if p.line == line && p.col > 0 {
                    p.col += by;
                }
            }
        }
    }

    /// Shift+Tab: takes an indent off the selected lines, or the cursor's.
    pub fn outdent(&mut self) {
        let lines = self.touched();
        if !lines.clone().any(|l| self.lines[l].starts_with(' ')) {
            return;
        }
        self.mark(Edit::Other);
        for line in lines {
            let n = (self.lines[line].chars().take(chars(INDENT)))
                .take_while(|c| *c == ' ')
                .count();
            self.lines[line].drain(..n);
            for p in [Some(&mut self.cursor), self.anchor.as_mut()]
                .into_iter()
                .flatten()
            {
                if p.line == line {
                    p.col = p.col.saturating_sub(n);
                }
            }
        }
    }

    /// Ticks or unticks the task on `line` (`- [ ]`). False if there is none.
    pub fn toggle_task(&mut self, line: usize) -> bool {
        let Some(text) = self.lines.get(line) else {
            return false;
        };
        let Some(at) = ["- [", "* [", "+ ["]
            .iter()
            .find_map(|m| text.trim_start().starts_with(m).then(|| text.find(m)))
            .flatten()
        else {
            return false;
        };
        let inside = at + 3;
        let to = match text.get(inside..inside + 2) {
            Some(" ]") => "x",
            Some("x]" | "X]") => " ",
            _ => return false,
        };
        self.mark(Edit::Other);
        self.lines[line].replace_range(inside..inside + 1, to);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(b: &mut Buffer, text: &str) {
        for c in text.chars() {
            if c == '\n' {
                b.newline();
            } else {
                b.insert(c);
            }
        }
    }

    #[test]
    fn text_round_trips_with_one_final_line_break() {
        for (file, text) in [
            ("", ""),
            ("a", "a\n"),
            ("a\n", "a\n"),
            ("a\r\nb\r\n", "a\nb\n"),
            ("a\n\n", "a\n\n"),
        ] {
            assert_eq!(Buffer::of(file).text(), text, "{file:?}");
        }
        assert_eq!(Buffer::of("# one two\n- [x] three\n---\n").words(), 3);
    }

    #[test]
    fn typing_and_erasing_across_lines() {
        let mut b = Buffer::of("");
        typed(&mut b, "héllo\nworld");
        assert_eq!(b.text(), "héllo\nworld\n");
        assert_eq!(b.cursor, Pos::new(1, 5));
        b.go(Pos::new(1, 0), false);
        b.backspace();
        assert_eq!(
            (b.text().as_str(), b.cursor),
            ("hélloworld\n", Pos::new(0, 5))
        );
        b.delete();
        assert_eq!(b.text(), "hélloorld\n");
        b.go(Pos::new(0, 99), false);
        b.delete();
        assert_eq!(b.text(), "hélloorld\n", "nothing after the end");
        b.backspace_word();
        assert_eq!(b.text(), "");
    }

    #[test]
    fn a_selection_is_replaced_cut_and_read() {
        let mut b = Buffer::of("one two\nthree four\n");
        b.go(Pos::new(0, 4), false);
        b.go(Pos::new(1, 5), true);
        assert_eq!(b.selected_text().as_deref(), Some("two\nthree"));
        b.insert('X');
        assert_eq!(
            (b.text().as_str(), b.cursor),
            ("one X four\n", Pos::new(0, 5))
        );
        b.select_word(Pos::new(0, 1));
        assert_eq!(b.cut().as_deref(), Some("one"));
        b.insert_text("a\r\nb");
        assert_eq!(
            (b.text().as_str(), b.cursor),
            ("a\nb X four\n", Pos::new(1, 1))
        );
        b.select_all();
        b.backspace();
        assert!(b.is_empty());
        assert_eq!(b.cut(), None);
    }

    #[test]
    fn arrows_step_and_collapse_a_selection() {
        let mut b = Buffer::of("ab\ncd\n");
        b.right(false);
        b.right(false);
        b.right(false);
        assert_eq!(b.cursor, Pos::new(1, 0));
        b.left(false);
        assert_eq!(b.cursor, Pos::new(0, 2));
        b.left(true);
        b.left(true);
        assert_eq!(b.selection(), Some((Pos::new(0, 0), Pos::new(0, 2))));
        b.right(false);
        assert_eq!((b.cursor, b.selection()), (Pos::new(0, 2), None));
        let mut b = Buffer::of("one, two_three  four\n");
        b.word_right(false);
        assert_eq!(b.cursor.col, 3);
        b.word_right(false);
        assert_eq!(b.cursor.col, 14);
        b.bottom(false);
        b.word_left(false);
        assert_eq!(b.cursor.col, 16);
    }

    #[test]
    fn undo_takes_back_a_run_of_typing_at_a_time() {
        let mut b = Buffer::of("");
        typed(&mut b, "one two");
        assert!(b.undo());
        assert_eq!(b.text(), "one \n");
        assert!(b.undo());
        assert_eq!(b.text(), "one\n");
        assert!(b.undo());
        assert_eq!(b.text(), "");
        assert!(!b.undo());
        assert!(b.redo() && b.redo());
        assert_eq!((b.text().as_str(), b.cursor), ("one \n", Pos::new(0, 4)));
        b.insert('!');
        assert!(!b.redo(), "a new edit drops what was undone");
    }

    #[test]
    fn enter_carries_a_list_on_and_ends_it_on_an_empty_item() {
        let mut b = Buffer::of("");
        typed(&mut b, "- milk\neggs\n");
        assert_eq!(b.text(), "- milk\n- eggs\n- \n");
        b.newline();
        assert_eq!(
            b.text(),
            "- milk\n- eggs\n\n",
            "an empty item ends the list"
        );
        let mut b = Buffer::of("");
        typed(&mut b, "  9. nine\nten\n");
        assert_eq!(b.text(), "  9. nine\n  10. ten\n  11. \n");
        let mut b = Buffer::of("");
        typed(&mut b, "- [x] done\nnext");
        assert_eq!(b.text(), "- [x] done\n- [ ] next\n");
        let mut b = Buffer::of("> quote");
        b.bottom(false);
        b.newline();
        assert_eq!(b.text(), "> quote\n> \n");
        let mut b = Buffer::of("- item");
        b.go(Pos::new(0, 0), false);
        b.newline();
        assert_eq!(
            b.text(),
            "\n- item\n",
            "before the marker it is a plain break"
        );
        assert_eq!(list_prefix("1.5 is a number"), None);
        assert_eq!(list_prefix("-not a list"), None);
    }

    #[test]
    fn tab_indents_list_items_and_selected_lines() {
        let mut b = Buffer::of("- a\n- b\ntext\n");
        b.go(Pos::new(0, 3), false);
        b.indent();
        assert_eq!((b.lines()[0].as_str(), b.cursor.col), ("  - a", 5));
        b.outdent();
        assert_eq!((b.lines()[0].as_str(), b.cursor.col), ("- a", 3));
        b.go(Pos::new(2, 4), false);
        b.indent();
        assert_eq!(b.lines()[2], "text  ", "plain text gets the indent typed");
        b.go(Pos::new(0, 0), false);
        b.go(Pos::new(2, 0), true);
        b.indent();
        assert_eq!(b.text(), "  - a\n  - b\ntext  \n");
        b.outdent();
        b.outdent();
        assert_eq!(b.text(), "- a\n- b\ntext  \n");
    }

    #[test]
    fn toggles_a_task() {
        let mut b = Buffer::of("  - [ ] call\ntext\n");
        assert!(b.toggle_task(0));
        assert_eq!(b.lines()[0], "  - [x] call");
        assert!(b.toggle_task(0));
        assert_eq!(b.lines()[0], "  - [ ] call");
        assert!(!b.toggle_task(1) && !b.toggle_task(9));
        assert!(b.undo());
        assert_eq!(b.lines()[0], "  - [x] call");
    }
}
