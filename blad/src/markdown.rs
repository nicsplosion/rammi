//! Markdown, a line at a time: each character of a line becomes a cell with a look
//! (heading, bold, code…). With `conceal`, the marks themselves (`#`, `**`, a link's
//! address) are left out and list bullets, task boxes, quote bars and rules become the
//! glyphs they stand for; every cell still knows which character of the line it came from.
//!
//! Covers what notes use: headings, bold, italic, strike, code spans and fenced code,
//! links, lists, tasks, quotes and rules. No tables, no HTML, no multi-line constructs
//! other than the fence.

use std::ops::Range;

use unicode_width::UnicodeWidthChar;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// 1 to 6; 0 outside a heading.
    pub heading: u8,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
    /// Markdown's own punctuation.
    pub mark: bool,
    /// A list's bullet or number, a task's box, a quote's bar.
    pub bullet: bool,
    pub quote: bool,
    /// The text of a ticked task.
    pub done: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub look: Look,
    /// The character of the line this stands for.
    pub src: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub cells: Vec<Cell>,
    /// The line's length in characters.
    pub len: usize,
    /// How far rows wrapped from this line are indented: under a list item's text.
    pub hang: usize,
    /// A rule across the whole width (its marks are concealed).
    pub rule: bool,
    /// The cells of a task's box, and whether it is ticked.
    pub task: Option<(Range<usize>, bool)>,
}

/// What carries over from line to line.
#[derive(Clone, Copy, Debug, Default)]
pub struct State {
    /// Inside a fenced code block opened with this character.
    fence: Option<char>,
}

/// Columns `ch` takes. A tab is drawn as four spaces.
pub fn width(ch: char) -> usize {
    match ch {
        '\t' => 4,
        ch => ch.width().unwrap_or(0),
    }
}

/// The line as it is, a cell a character.
pub fn plain(text: &str) -> Line {
    let cells: Vec<Cell> = text
        .chars()
        .enumerate()
        .map(|(src, ch)| Cell {
            ch,
            look: Look::default(),
            src,
        })
        .collect();
    Line {
        len: cells.len(),
        cells,
        ..Line::default()
    }
}

struct Out<'a> {
    cs: &'a [char],
    conceal: bool,
    cells: Vec<Cell>,
}

impl Out<'_> {
    fn push(&mut self, i: usize, look: Look) {
        self.put(i, self.cs[i], look);
    }

    /// A cell standing for character `i`, drawn as `ch`.
    fn put(&mut self, i: usize, ch: char, look: Look) {
        self.cells.push(Cell { ch, look, src: i });
    }

    /// One of Markdown's marks: left out when concealed.
    fn mark(&mut self, i: usize) {
        if !self.conceal {
            let look = Look {
                mark: true,
                ..Look::default()
            };
            self.push(i, look);
        }
    }

    fn columns(&self) -> usize {
        self.cells.iter().map(|c| width(c.ch)).sum()
    }
}

/// `text` as cells, by the Markdown in it and the lines before (`state`).
pub fn line(text: &str, state: &mut State, conceal: bool) -> Line {
    let cs: Vec<char> = text.chars().collect();
    let n = cs.len();
    let mut out = Out {
        cs: &cs,
        conceal,
        cells: Vec::new(),
    };
    let mut line = Line {
        len: n,
        ..Line::default()
    };
    let indent = cs.iter().take_while(|c| **c == ' ' || **c == '\t').count();
    let run = |from: usize, c: char| cs[from..].iter().take_while(|x| **x == c).count();
    let code = Look {
        code: true,
        ..Look::default()
    };

    // Fenced code: the fence lines are marks, what is between them is code, untouched.
    let fence = cs.get(indent).copied().filter(|c| {
        (*c == '`' || *c == '~') && run(indent, *c) >= 3 && state.fence.is_none_or(|f| f == *c)
    });
    if let Some(f) = fence {
        // A closing fence has nothing after it.
        let closes =
            state.fence.is_some() && cs[indent + run(indent, f)..].iter().all(|c| *c == ' ');
        if state.fence.is_none() || closes {
            state.fence = if closes { None } else { Some(f) };
            (0..n).for_each(|i| out.mark(i));
            line.cells = out.cells;
            return line;
        }
    }
    if state.fence.is_some() {
        (0..n).for_each(|i| out.push(i, code));
        line.cells = out.cells;
        return line;
    }

    let mut i = indent;
    (0..indent).for_each(|k| out.push(k, Look::default()));
    let mut base = Look::default();
    let bullet = Look {
        bullet: true,
        ..Look::default()
    };

    // Quotes, any number deep.
    while i < n && cs[i] == '>' {
        out.put(
            i,
            if conceal { '▌' } else { '>' },
            Look {
                quote: true,
                ..bullet
            },
        );
        i += 1;
        if i < n && cs[i] == ' ' {
            out.push(i, Look::default());
            i += 1;
        }
        base.quote = true;
        line.hang = out.columns();
    }

    let rest = &cs[i..];
    let hashes = run(i, '#');
    let ruled =
        rest.len() >= 3 && matches!(rest[0], '-' | '*' | '_') && rest.iter().all(|c| *c == rest[0]);
    let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
    if ruled {
        line.rule = conceal;
        (i..n).for_each(|k| out.mark(k));
        i = n;
    } else if (1..=6).contains(&hashes) && cs.get(i + hashes).is_none_or(|c| *c == ' ') {
        let end = (i + hashes + 1).min(n);
        (i..end).for_each(|k| out.mark(k));
        i = end;
        base.heading = hashes as u8;
    } else if rest.len() >= 2 && matches!(rest[0], '-' | '*' | '+') && rest[1] == ' ' {
        let ticked = match cs.get(i + 2..i + 5) {
            Some(['[', ' ', ']']) => Some(false),
            Some(['[', 'x' | 'X', ']']) => Some(true),
            _ => None,
        };
        let ticked = ticked.filter(|_| cs.get(i + 5).is_none_or(|c| *c == ' '));
        // A task's box stands in for its bullet.
        if !conceal || ticked.is_none() {
            out.put(i, if conceal { '•' } else { cs[i] }, bullet);
            out.push(i + 1, Look::default());
        }
        i += 2;
        if let Some(ticked) = ticked {
            let from = out.cells.len();
            if conceal {
                out.put(i, if ticked { '☑' } else { '☐' }, bullet);
            } else {
                (i..i + 3).for_each(|k| out.push(k, bullet));
            }
            line.task = Some((from..out.cells.len(), ticked));
            i += 3;
            if i < n {
                out.push(i, Look::default());
                i += 1;
            }
            base.done = ticked;
        }
        line.hang = out.columns();
    } else if digits > 0
        && digits <= 9
        && matches!(rest.get(digits), Some('.' | ')'))
        && rest.get(digits + 1) == Some(&' ')
    {
        (i..i + digits + 1).for_each(|k| out.push(k, bullet));
        out.push(i + digits + 1, Look::default());
        i += digits + 2;
        line.hang = out.columns();
    }

    inline(&mut out, i, base);
    line.cells = out.cells;
    line
}

/// The text from `i` on: emphasis, code spans, links.
fn inline(out: &mut Out<'_>, mut i: usize, base: Look) {
    let cs = out.cs;
    let n = cs.len();
    let run = |from: usize, c: char| cs[from..].iter().take_while(|x| **x == c).count();
    let space = |i: usize| cs.get(i).is_none_or(|c| c.is_whitespace());
    let alnum = |i: usize| cs.get(i).is_some_and(|c| c.is_alphanumeric());
    // Whether a delimiter of `len` `c`s at `i` can start or end emphasis: it hugs the text
    // it marks, and `_` inside a word (snake_case) is a letter.
    let opens =
        |i: usize, c: char, len: usize| !space(i + len) && (c != '_' || i == 0 || !alnum(i - 1));
    let closes =
        |i: usize, c: char, len: usize| i > 0 && !space(i - 1) && (c != '_' || !alnum(i + len));
    // A closing delimiter somewhere after `from`.
    let closer = |from: usize, c: char, len: usize| {
        let mut j = from;
        while j < n {
            if cs[j] == '`' {
                // Past a code span.
                match (j + 1..n).find(|k| cs[*k] == '`') {
                    Some(k) => j = k + 1,
                    None => j += 1,
                }
            } else if cs[j] == c {
                let r = run(j, c);
                // Two close bold, one or three close italic.
                let fits = if len == 2 { r >= 2 } else { r != 2 };
                if fits && j > from && closes(j, c, len) {
                    return true;
                }
                j += r;
            } else {
                j += 1;
            }
        }
        false
    };
    let (mut bold, mut italic, mut strike) = (None::<char>, None::<char>, false);
    while i < n {
        let c = cs[i];
        let look = Look {
            bold: bold.is_some(),
            italic: italic.is_some(),
            strike,
            ..base
        };
        match c {
            '\\' if cs.get(i + 1).is_some_and(char::is_ascii_punctuation) => {
                out.mark(i);
                out.push(i + 1, look);
                i += 2;
            }
            '`' => match (i + 1..n).find(|k| cs[*k] == '`') {
                Some(end) => {
                    out.mark(i);
                    let code = Look { code: true, ..look };
                    (i + 1..end).for_each(|k| out.push(k, code));
                    out.mark(end);
                    i = end + 1;
                }
                None => {
                    out.push(i, look);
                    i += 1;
                }
            },
            '*' | '_' if run(i, c) >= 2 => {
                if bold == Some(c) && closes(i, c, 2) {
                    bold = None;
                } else if bold.is_none() && opens(i, c, 2) && closer(i + 2, c, 2) {
                    bold = Some(c);
                } else {
                    out.push(i, look);
                    out.push(i + 1, look);
                    i += 2;
                    continue;
                }
                out.mark(i);
                out.mark(i + 1);
                i += 2;
            }
            '*' | '_' => {
                if italic == Some(c) && closes(i, c, 1) {
                    italic = None;
                } else if italic.is_none() && opens(i, c, 1) && closer(i + 1, c, 1) {
                    italic = Some(c);
                } else {
                    out.push(i, look);
                    i += 1;
                    continue;
                }
                out.mark(i);
                i += 1;
            }
            '~' if run(i, '~') == 2 && (strike || (opens(i, '~', 2) && closer(i + 2, '~', 2))) => {
                strike = !strike;
                out.mark(i);
                out.mark(i + 1);
                i += 2;
            }
            '[' => {
                // `[text](address)`, on one line and not nested.
                let close = (i + 1..n).find(|k| cs[*k] == ']' || cs[*k] == '[');
                let end = close
                    .filter(|k| cs[*k] == ']' && *k > i + 1 && cs.get(k + 1) == Some(&'('))
                    .and_then(|k| (k + 2..n).find(|e| cs[*e] == ')').map(|e| (k, e)));
                match end {
                    Some((close, end)) => {
                        out.mark(i);
                        let link = Look { link: true, ..look };
                        (i + 1..close).for_each(|k| out.push(k, link));
                        (close..=end).for_each(|k| out.mark(k));
                        i = end + 1;
                    }
                    None => {
                        out.push(i, look);
                        i += 1;
                    }
                }
            }
            'h' if (i == 0 || !alnum(i - 1)) && address(&cs[i..]) > 0 => {
                let link = Look { link: true, ..look };
                let end = i + address(&cs[i..]);
                (i..end).for_each(|k| out.push(k, link));
                i = end;
            }
            _ => {
                out.push(i, look);
                i += 1;
            }
        }
    }
}

/// The length of the web address `cs` starts with (0: none), without the punctuation that
/// ends a sentence after it.
fn address(cs: &[char]) -> usize {
    let starts = |p: &str| cs.len() > p.len() && p.chars().zip(cs).all(|(a, b)| a == *b);
    if !starts("http://") && !starts("https://") {
        return 0;
    }
    let mut end = cs.iter().take_while(|c| !c.is_whitespace()).count();
    while end > 0
        && matches!(
            cs[end - 1],
            '.' | ',' | ';' | ':' | '!' | '?' | ')' | '"' | '\''
        )
    {
        end -= 1;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn concealed(text: &str) -> Line {
        line(text, &mut State::default(), true)
    }

    fn shown(l: &Line) -> String {
        l.cells.iter().map(|c| c.ch).collect()
    }

    /// The characters whose look passes `f`.
    fn with(l: &Line, f: impl Fn(Look) -> bool) -> String {
        l.cells.iter().filter(|c| f(c.look)).map(|c| c.ch).collect()
    }

    #[test]
    fn marks_stay_as_cells_unless_concealed() {
        let text = "## A **bold** and *slanted* `code` ~~gone~~";
        let l = line(text, &mut State::default(), false);
        assert_eq!(shown(&l), text);
        assert_eq!(with(&l, |k| k.mark), "## ******``~~~~");
        assert!(l.cells.iter().enumerate().all(|(i, c)| c.src == i));
        let l = concealed(text);
        assert_eq!(shown(&l), "A bold and slanted code gone");
        assert_eq!(with(&l, |k| k.bold), "bold");
        assert_eq!(with(&l, |k| k.italic), "slanted");
        assert_eq!(with(&l, |k| k.code), "code");
        assert_eq!(with(&l, |k| k.strike), "gone");
        assert!(l.cells.iter().all(|c| c.look.heading == 2));
        assert_eq!(l.cells[0].src, 3, "cells remember where they came from");
        assert_eq!(l.len, text.chars().count());
    }

    #[test]
    fn emphasis_needs_a_partner_and_leaves_words_alone() {
        for text in [
            "2 * 3 * 4",
            "snake_case_name",
            "a lone * star",
            "**open",
            "5 ~ 6",
            "#hashtag",
            "1.5 litres",
            "-dash",
        ] {
            let l = concealed(text);
            assert_eq!(shown(&l), text);
            assert_eq!(with(&l, |k| k != Look::default()), "", "{text}");
        }
        let l = concealed("***both*** _it_ __bo__ \\*not\\* `a*b*c`");
        assert_eq!(shown(&l), "both it bo *not* a*b*c");
        assert_eq!(with(&l, |k| k.bold && k.italic), "both");
        assert_eq!(with(&l, |k| k.italic && !k.bold), "it");
        assert_eq!(with(&l, |k| k.code), "a*b*c");
    }

    #[test]
    fn links_show_their_text() {
        let l = concealed("see [the docs](https://example.com/a_b) or https://example.com.");
        assert_eq!(shown(&l), "see the docs or https://example.com.");
        assert_eq!(with(&l, |k| k.link), "the docshttps://example.com");
        let l = concealed("[ ] not a link, [nor this] (see)");
        assert_eq!(with(&l, |k| k.link), "");
    }

    #[test]
    fn lists_tasks_quotes_and_rules() {
        let l = concealed("  - milk");
        assert_eq!((shown(&l).as_str(), l.hang), ("  • milk", 4));
        let l = concealed("12. twelve");
        assert_eq!((with(&l, |k| k.bullet).as_str(), l.hang), ("12.", 4));
        let l = concealed("- [ ] call *her*");
        assert_eq!((shown(&l).as_str(), l.hang), ("☐ call her", 2));
        assert_eq!(l.task, Some((0..1, false)));
        let l = concealed("* [x] done");
        assert_eq!(shown(&l), "☑ done");
        assert_eq!(with(&l, |k| k.done), "done");
        assert_eq!(l.task, Some((0..1, true)));
        let l = line("- [X] done", &mut State::default(), false);
        assert_eq!(l.task, Some((2..5, true)));
        let l = concealed("> quoted **text**");
        assert_eq!((shown(&l).as_str(), l.hang), ("▌ quoted text", 2));
        assert_eq!(with(&l, |k| k.quote && !k.bullet), "quoted text");
        let l = concealed("---");
        assert!(l.rule && l.cells.is_empty());
        let l = line("***", &mut State::default(), false);
        assert!(!l.rule);
        assert_eq!(with(&l, |k| k.mark), "***");
        assert!(!concealed("--").rule);
    }

    #[test]
    fn a_fence_makes_code_of_the_lines_inside() {
        let mut state = State::default();
        let lines: Vec<Line> = ["```sh", "# not a *heading*", "~~~", "```", "# heading"]
            .iter()
            .map(|t| line(t, &mut state, true))
            .collect();
        assert_eq!(shown(&lines[0]), "");
        assert_eq!(shown(&lines[1]), "# not a *heading*");
        assert!(lines[1].cells.iter().all(|c| c.look.code));
        assert!(
            lines[2].cells.iter().all(|c| c.look.code),
            "the other fence is text"
        );
        assert_eq!(shown(&lines[3]), "");
        assert_eq!(lines[4].cells[0].look.heading, 1);
    }

    #[test]
    fn plain_is_the_text() {
        let l = plain("# **x**");
        assert_eq!(shown(&l), "# **x**");
        assert!(l.cells.iter().all(|c| c.look == Look::default()));
        assert_eq!(width('\t'), 4);
        assert_eq!(width('字'), 2);
    }
}
