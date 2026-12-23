//! Display state without drawing: word wrapping, which headline the rotation shows, and the
//! ticker's strip of cells and where it has scrolled to.

use std::time::{Duration, Instant};

use rammi::frame::cut;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::fetch::Headline;

/// `text` in lines of at most `width` columns, broken between words (inside a word only
/// when it's longer than a line). Past `max` lines the last one ends in "…".
pub fn wrap(text: &str, width: usize, max: usize) -> Vec<String> {
    if width == 0 || max == 0 {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let need = if line.is_empty() {
            word.width()
        } else {
            line.width() + 1 + word.width()
        };
        if need <= width {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
            continue;
        }
        if !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        for ch in word.chars() {
            if line.width() + ch.width().unwrap_or(0) > width {
                lines.push(std::mem::take(&mut line));
            }
            line.push(ch);
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    if lines.len() > max {
        let rest = lines[max].clone();
        lines.truncate(max);
        let last = &mut lines[max - 1];
        // The next line's text didn't fit on this one, so `cut` always adds the "…".
        *last = cut(&format!("{last} {rest}"), width);
    }
    lines
}

/// The headline shown in rotate mode, and since when.
#[derive(Debug, Clone, Copy)]
pub struct Rotor {
    pub index: usize,
    pub since: Instant,
}

impl Rotor {
    pub fn new(now: Instant) -> Rotor {
        Rotor {
            index: 0,
            since: now,
        }
    }

    pub fn current(&self, len: usize) -> Option<usize> {
        (len > 0).then(|| self.index.min(len - 1))
    }

    /// The next (`dir` > 0) or previous headline, wrapping; restarts the interval.
    pub fn step(&mut self, dir: i8, len: usize, now: Instant) {
        if len > 0 {
            let i = self.index.min(len - 1) as isize + dir.signum() as isize;
            self.index = i.rem_euclid(len as isize) as usize;
        }
        self.since = now;
    }

    /// Moves on once the interval is up; `true` if it did.
    pub fn tick(&mut self, now: Instant, period: Duration, len: usize) -> bool {
        if now.duration_since(self.since) < period {
            return false;
        }
        self.step(1, len, now);
        true
    }

    /// How far through the interval, 0 to 1.
    pub fn progress(&self, now: Instant, period: Duration) -> f64 {
        (now.duration_since(self.since).as_secs_f64() / period.as_secs_f64().max(0.001)).min(1.0)
    }

    /// After the list changed: stay on the same headline (by link, then title) if it's
    /// still there.
    pub fn follow(&mut self, old: Option<&Headline>, items: &[Headline]) {
        let Some(old) = old else {
            return;
        };
        if let Some(i) = items
            .iter()
            .position(|h| (!old.link.is_empty() && h.link == old.link) || h.title == old.title)
        {
            self.index = i;
        } else if !items.is_empty() {
            self.index = self.index.min(items.len() - 1);
        }
    }
}

/// What a ticker cell shows; the widget picks the style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Gap,
    Mark,
    Source,
    /// The source of a feed whose last check failed.
    Stale,
    Age,
    Title,
}

/// One column of the ticker: a grapheme, or `""` for the right half of a wide one.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub text: String,
    pub part: Part,
    /// The headline it belongs to.
    pub item: usize,
}

/// Every headline in a row, `◆ SOURCE 12m Title   `, at least `min` columns long.
#[derive(Debug, Clone, Default)]
pub struct Strip {
    pub cells: Vec<Cell>,
    /// Each headline's first column.
    pub starts: Vec<usize>,
}

pub struct StripOptions<'a> {
    pub source: bool,
    pub age: bool,
    pub ages: &'a [String],
    pub stale: &'a dyn Fn(&str) -> bool,
}

const GAP: usize = 3;

impl Strip {
    pub fn build(items: &[Headline], o: &StripOptions, min: usize) -> Strip {
        let mut s = Strip::default();
        for (i, h) in items.iter().enumerate() {
            s.starts.push(s.cells.len());
            s.push("◆ ", Part::Mark, i);
            if o.source {
                let part = if (o.stale)(&h.source) {
                    Part::Stale
                } else {
                    Part::Source
                };
                s.push(&h.source.to_uppercase(), part, i);
                s.push(" ", Part::Gap, i);
            }
            if o.age
                && let Some(a) = o.ages.get(i).filter(|a| !a.is_empty())
            {
                s.push(a, Part::Age, i);
                s.push(" ", Part::Gap, i);
            }
            s.push(&h.title, Part::Title, i);
            s.push(&" ".repeat(GAP), Part::Gap, i);
        }
        if !s.cells.is_empty() {
            let last = items.len() - 1;
            while s.cells.len() < min {
                s.push(" ", Part::Gap, last);
            }
        }
        s
    }

    fn push(&mut self, text: &str, part: Part, item: usize) {
        for ch in text.chars() {
            let w = ch.width().unwrap_or(0);
            if w == 0 {
                if let Some(c) = self.cells.last_mut() {
                    c.text.push(ch);
                }
                continue;
            }
            self.cells.push(Cell {
                text: ch.to_string(),
                part,
                item,
            });
            for _ in 1..w {
                self.cells.push(Cell {
                    text: String::new(),
                    part,
                    item,
                });
            }
        }
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn cell(&self, col: usize) -> Option<&Cell> {
        (!self.cells.is_empty()).then(|| &self.cells[col % self.cells.len()])
    }

    /// The headline at a column (wrapping).
    pub fn item_at(&self, col: usize) -> Option<usize> {
        self.cell(col).map(|c| c.item)
    }

    /// The first column of the headline after (`dir` > 0) or before the one at `col`.
    pub fn neighbour(&self, col: usize, dir: i8) -> Option<usize> {
        let n = self.starts.len();
        let i = self.item_at(col)? as isize + dir.signum() as isize;
        Some(self.starts[i.rem_euclid(n as isize) as usize])
    }
}

/// Where the ticker is: `base` columns at `origin`, moving at the speed given each time.
#[derive(Debug, Clone, Copy)]
pub struct Ticker {
    base: f64,
    origin: Instant,
}

impl Ticker {
    pub fn new(now: Instant) -> Ticker {
        Ticker {
            base: 0.0,
            origin: now,
        }
    }

    /// The strip's column at the left edge.
    pub fn offset(&self, now: Instant, speed: f64, len: usize) -> usize {
        if len == 0 {
            return 0;
        }
        let at = self.base + now.duration_since(self.origin).as_secs_f64() * speed;
        (at as usize) % len
    }

    pub fn jump(&mut self, col: usize, now: Instant) {
        self.base = col as f64;
        self.origin = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(src: &str, title: &str) -> Headline {
        Headline {
            image: None,
            source: src.into(),
            title: title.into(),
            link: format!("https://x/{title}"),
            published: None,
        }
    }

    #[test]
    fn wraps_between_words() {
        assert_eq!(
            wrap("Mesa 26.1 lands Xe3 ray-tracing fixes", 16, 3),
            ["Mesa 26.1 lands", "Xe3 ray-tracing", "fixes"]
        );
        assert_eq!(wrap("  a   b ", 10, 2), ["a b"]);
        assert!(wrap("x", 0, 2).is_empty());
    }

    #[test]
    fn wrap_ends_in_an_ellipsis_past_the_last_line() {
        let lines = wrap("one two three four five six", 9, 2);
        assert_eq!(lines, ["one two", "three fo…"]);
        assert!(lines.iter().all(|l| l.width() <= 9));
    }

    #[test]
    fn wrap_breaks_long_words() {
        assert_eq!(wrap("abcdefghij k", 4, 5), ["abcd", "efgh", "ij k"]);
        assert_eq!(wrap("abcdefghij", 4, 2), ["abcd", "efg…"]);
    }

    #[test]
    fn wrap_counts_wide_characters() {
        let lines = wrap("日本語の見出し", 6, 3);
        assert_eq!(lines, ["日本語", "の見出", "し"]);
    }

    #[test]
    fn rotor_steps_wraps_and_ticks() {
        let t0 = Instant::now();
        let mut r = Rotor::new(t0);
        let p = Duration::from_secs(10);
        assert_eq!(r.current(0), None);
        r.step(-1, 3, t0);
        assert_eq!(r.current(3), Some(2));
        r.step(1, 3, t0);
        assert_eq!(r.current(3), Some(0));
        assert!(!r.tick(t0 + Duration::from_secs(9), p, 3));
        assert!((r.progress(t0 + Duration::from_secs(5), p) - 0.5).abs() < 1e-9);
        assert!(r.tick(t0 + Duration::from_secs(10), p, 3));
        assert_eq!(r.index, 1);
        assert_eq!(r.since, t0 + Duration::from_secs(10));
    }

    #[test]
    fn rotor_follows_its_headline_through_a_refresh() {
        let mut r = Rotor::new(Instant::now());
        r.index = 1;
        let old = [h("a", "one"), h("a", "two")];
        let new = vec![h("b", "zero"), h("a", "one"), h("a", "two")];
        r.follow(old.get(1), &new);
        assert_eq!(r.index, 2);
        r.follow(Some(&h("c", "gone")), &new[..1]);
        assert_eq!(r.index, 0);
    }

    fn strip(items: &[Headline], min: usize) -> Strip {
        let ages = vec!["5m".to_string(); items.len()];
        let stale = |s: &str| s == "bad";
        let o = StripOptions {
            source: true,
            age: true,
            ages: &ages,
            stale: &stale,
        };
        Strip::build(items, &o, min)
    }

    fn text(s: &Strip) -> String {
        s.cells.iter().map(|c| c.text.as_str()).collect()
    }

    #[test]
    fn strip_lays_out_headlines_in_a_row() {
        let s = strip(&[h("hn", "Hi"), h("bad", "Yo")], 0);
        assert_eq!(text(&s), "◆ HN 5m Hi   ◆ BAD 5m Yo   ");
        assert_eq!(s.starts, [0, 13]);
        assert_eq!(s.cells[2].part, Part::Source);
        assert_eq!(s.cells[15].part, Part::Stale);
        assert_eq!(s.item_at(12), Some(0));
        assert_eq!(s.item_at(13), Some(1));
        assert_eq!(s.item_at(13 + s.len()), Some(1), "wraps");
        assert_eq!(s.neighbour(3, 1), Some(13));
        assert_eq!(s.neighbour(3, -1), Some(13));
        assert_eq!(s.neighbour(14, 1), Some(0));
    }

    #[test]
    fn strip_pads_to_the_box_and_keeps_wide_cells() {
        let s = strip(&[h("x", "日本")], 40);
        assert_eq!(s.len(), 40);
        assert_eq!(text(&s).width(), 40);
        let wide = s.cells.iter().position(|c| c.text == "日").unwrap();
        assert_eq!(s.cells[wide + 1].text, "");
        assert!(
            Strip::build(
                &[],
                &StripOptions {
                    source: true,
                    age: false,
                    ages: &[],
                    stale: &|_| false
                },
                10
            )
            .cells
            .is_empty()
        );
    }

    #[test]
    fn ticker_moves_with_time_and_jumps() {
        let t0 = Instant::now();
        let mut t = Ticker::new(t0);
        assert_eq!(t.offset(t0, 6.0, 100), 0);
        assert_eq!(t.offset(t0 + Duration::from_millis(2500), 6.0, 100), 15);
        assert_eq!(
            t.offset(t0 + Duration::from_secs(20), 6.0, 100),
            20,
            "wraps at the strip's end"
        );
        t.jump(40, t0 + Duration::from_secs(1));
        assert_eq!(t.offset(t0 + Duration::from_secs(2), 6.0, 100), 46);
        assert_eq!(t.offset(t0, 6.0, 0), 0);
    }
}
