//! A note laid out for a width: its lines as Markdown cells, wrapped into rows at word
//! breaks, and the way between places in the text and places on screen.

use std::ops::Range;

use crate::buffer::Pos;
use crate::config::Markdown;
use crate::markdown::{self, Line, width};

/// One row on screen: some of a line's cells, `indent` columns in.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub line: usize,
    pub cells: Range<usize>,
    pub indent: u16,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub lines: Vec<Line>,
    pub rows: Vec<Row>,
    /// Each line's first row.
    first: Vec<usize>,
}

/// Wraps `line` to `width` columns: rows break after a space where there is one, and the
/// space a row breaks at may hang one column past the width. Rows after the first are
/// indented by the line's `hang`, unless that takes half the width.
fn wrap(line: &Line, width_: usize) -> Vec<(Range<usize>, u16)> {
    let cells = &line.cells;
    let width_ = width_.max(1);
    let hang = if line.hang * 2 > width_ { 0 } else { line.hang };
    let mut rows = Vec::new();
    let (mut start, mut indent) = (0, 0);
    loop {
        let room = width_ - indent;
        let (mut used, mut end, mut space) = (0, start, None);
        while end < cells.len() {
            let w = width(cells[end].ch);
            if used + w > room {
                break;
            }
            used += w;
            if cells[end].ch == ' ' {
                space = Some(end);
            }
            end += 1;
        }
        if end < cells.len() {
            end = match space {
                _ if cells[end].ch == ' ' => end + 1,
                Some(s) => s + 1,
                // One word wider than the row is cut; a character wider than it goes alone.
                None => end.max(start + 1),
            };
        }
        rows.push((start..end, indent as u16));
        if end >= cells.len() {
            return rows;
        }
        (start, indent) = (end, hang);
    }
}

impl Layout {
    /// `lines` at `width` columns. In `Markdown::Live` the marks are concealed on every
    /// line but `marks_on` (the one being edited).
    pub fn new(lines: &[String], mode: Markdown, marks_on: Option<usize>, width: u16) -> Layout {
        let mut state = markdown::State::default();
        let mut out = Layout::default();
        for (n, text) in lines.iter().enumerate() {
            let line = match mode {
                Markdown::Plain => markdown::plain(text),
                Markdown::Marks => markdown::line(text, &mut state, false),
                Markdown::Live => markdown::line(text, &mut state, marks_on != Some(n)),
            };
            out.first.push(out.rows.len());
            for (cells, indent) in wrap(&line, usize::from(width)) {
                out.rows.push(Row {
                    line: n,
                    cells,
                    indent,
                });
            }
            out.lines.push(line);
        }
        out
    }

    /// The rows of `line`, as indexes into `rows`.
    fn rows_of(&self, line: usize) -> Range<usize> {
        let end = self.first.get(line + 1).copied().unwrap_or(self.rows.len());
        self.first[line]..end
    }

    /// Where `pos` is on screen: its row, and the column in it.
    pub fn place(&self, pos: Pos) -> (usize, u16) {
        let line = pos.line.min(self.lines.len().saturating_sub(1));
        let Some(l) = self.lines.get(line) else {
            return (0, 0);
        };
        // The cell the cursor is before; past the last one at the line's end.
        let cell = (l.cells.iter().position(|c| c.src >= pos.col)).unwrap_or(l.cells.len());
        let rows = self.rows_of(line);
        let r = (rows.clone())
            .find(|r| cell < self.rows[*r].cells.end)
            .unwrap_or(rows.end - 1);
        let row = &self.rows[r];
        let before = row.cells.start..cell.clamp(row.cells.start, row.cells.end);
        let x: usize = l.cells[before].iter().map(|c| width(c.ch)).sum();
        (r, row.indent + x as u16)
    }

    /// The cell of `row` at column `x`, if one is there.
    fn cell_at(&self, row: usize, x: u16) -> Option<usize> {
        let r = self.rows.get(row)?;
        let mut at = usize::from(r.indent);
        for i in r.cells.clone() {
            let w = width(self.lines[r.line].cells[i].ch);
            if usize::from(x) < at + w {
                return (usize::from(x) >= at).then_some(i);
            }
            at += w;
        }
        None
    }

    /// The place in the text nearest column `x` of `row` (a row past the last is the end).
    pub fn pos_at(&self, row: usize, x: u16) -> Pos {
        let Some(r) = self.rows.get(row) else {
            let line = self.lines.len().saturating_sub(1);
            return Pos::new(line, self.lines.get(line).map_or(0, |l| l.len));
        };
        let l = &self.lines[r.line];
        let col = match self.cell_at(row, x) {
            Some(i) => l.cells[i].src,
            None if x < r.indent => r.cells.clone().next().map_or(0, |i| l.cells[i].src),
            // Past the row's end: the line's end, or before the space a wrapped row
            // breaks at.
            None if r.cells.end >= l.cells.len() => l.len,
            None => l.cells[r.cells.end - 1].src,
        };
        Pos::new(r.line, col)
    }

    /// The line whose task box is at column `x` of `row`.
    pub fn task_at(&self, row: usize, x: u16) -> Option<usize> {
        let r = self.rows.get(row)?;
        let cell = self.cell_at(row, x)?;
        let (cells, _) = self.lines[r.line].task.as_ref()?;
        cells.contains(&cell).then_some(r.line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(text: &str, width: u16) -> Layout {
        let lines: Vec<String> = text.split('\n').map(String::from).collect();
        Layout::new(&lines, Markdown::Live, None, width)
    }

    fn row_text(l: &Layout, row: usize) -> String {
        let r = &l.rows[row];
        let cells = &l.lines[r.line].cells[r.cells.clone()];
        " ".repeat(usize::from(r.indent)) + &cells.iter().map(|c| c.ch).collect::<String>()
    }

    fn rows(l: &Layout) -> Vec<String> {
        (0..l.rows.len()).map(|r| row_text(l, r)).collect()
    }

    #[test]
    fn wraps_at_words_and_hangs_list_items() {
        let l = layout("one two three four\n\n- a list item that wraps", 10);
        assert_eq!(
            rows(&l),
            [
                "one two ",
                "three four",
                "",
                "• a list ",
                "  item ",
                "  that ",
                "  wraps"
            ]
        );
        let l = layout("abcdefghijkl", 5);
        assert_eq!(rows(&l), ["abcde", "fghij", "kl"], "a long word is cut");
        let l = layout("exactly 10 next", 10);
        assert_eq!(rows(&l), ["exactly 10 ", "next"], "the break's space hangs");
        let l = layout("字字字", 3);
        assert_eq!(rows(&l), ["字", "字", "字"]);
        assert_eq!(rows(&layout("字", 1)), ["字"], "never an endless loop");
    }

    #[test]
    fn places_map_to_the_screen_and_back() {
        let l = layout("one two three four\n- a list item that wraps", 10);
        assert_eq!(l.place(Pos::new(0, 0)), (0, 0));
        assert_eq!(l.place(Pos::new(0, 7)), (0, 7));
        assert_eq!(
            l.place(Pos::new(0, 8)),
            (1, 0),
            "a row's end is the next row's start"
        );
        assert_eq!(l.place(Pos::new(0, 18)), (1, 10), "the line's end");
        assert_eq!(l.place(Pos::new(1, 9)), (3, 2), "under the item's text");
        assert_eq!(l.place(Pos::new(1, 99)), (5, 7), "past the end: the end");
        for (row, x, pos) in [
            (0, 4, Pos::new(0, 4)),
            (0, 40, Pos::new(0, 7)),
            (1, 40, Pos::new(0, 18)),
            (3, 0, Pos::new(1, 9)),
            (3, 3, Pos::new(1, 10)),
            (99, 0, Pos::new(1, 24)),
        ] {
            assert_eq!(l.pos_at(row, x), pos, "row {row} x {x}");
        }
    }

    #[test]
    fn concealed_marks_keep_the_way_back_to_the_text() {
        let lines = vec!["# Title".to_string(), "- [ ] **do** it".to_string()];
        let l = Layout::new(&lines, Markdown::Live, None, 20);
        assert_eq!(rows(&l), ["Title", "☐ do it"]);
        assert_eq!(l.pos_at(0, 0), Pos::new(0, 2));
        assert_eq!(l.pos_at(1, 2), Pos::new(1, 8), "the d, after the marks");
        assert_eq!(l.task_at(1, 0), Some(1));
        assert_eq!(l.task_at(1, 1), None);
        assert_eq!(l.task_at(0, 0), None);
        let l = Layout::new(&lines, Markdown::Live, Some(1), 20);
        assert_eq!(
            rows(&l),
            ["Title", "- [ ] **do** it"],
            "the edited line shows them"
        );
        assert_eq!(l.task_at(1, 3), Some(1));
        let l = Layout::new(&lines, Markdown::Plain, None, 20);
        assert_eq!(rows(&l)[0], "# Title");
        assert_eq!(l.task_at(1, 3), None);
        let l = Layout::new(&lines, Markdown::Marks, None, 20);
        assert_eq!(rows(&l)[1], "- [ ] **do** it");
    }
}
