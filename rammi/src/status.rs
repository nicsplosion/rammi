//! One-line status output (`--status`), for tmux's status bar, zjstatus and scripts: a
//! line of colored parts, shortened to a width, plain or with tmux color codes.

use std::str::FromStr;

use unicode_width::UnicodeWidthStr;

use crate::color::{Rgb, to_hex};

/// How much a status line says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    Short,
    #[default]
    Default,
    Long,
}

impl FromStr for Level {
    type Err = String;

    fn from_str(s: &str) -> Result<Level, String> {
        match s {
            "short" => Ok(Level::Short),
            "default" => Ok(Level::Default),
            "long" => Ok(Level::Long),
            _ => Err(format!("{s:?}: use short, default or long")),
        }
    }
}

/// How colors are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Markup {
    Plain,
    /// `#[fg=#rrggbb]`, for tmux's `status-left`/`status-right`.
    Tmux,
}

#[derive(Clone, Debug, PartialEq)]
struct Part {
    text: String,
    color: Option<Rgb>,
    /// Shortened first when the line is too wide.
    flex: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    parts: Vec<Part>,
}

impl Line {
    pub fn new() -> Line {
        Line::default()
    }

    pub fn push(&mut self, text: impl Into<String>, color: Option<Rgb>) -> &mut Line {
        self.add(text.into(), color, false)
    }

    /// A part that gives way when the line has to fit a width (a title).
    pub fn flex(&mut self, text: impl Into<String>, color: Option<Rgb>) -> &mut Line {
        self.add(text.into(), color, true)
    }

    fn add(&mut self, text: String, color: Option<Rgb>, flex: bool) -> &mut Line {
        if !text.is_empty() {
            self.parts.push(Part { text, color, flex });
        }
        self
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    pub fn width(&self) -> usize {
        self.parts.iter().map(|p| p.text.width()).sum()
    }

    /// The line in `markup`, at most `width` columns: flexible parts are shortened (with
    /// `…`) first, then the end is cut.
    pub fn render(&self, markup: Markup, width: Option<usize>) -> String {
        let mut parts = self.parts.clone();
        if let Some(max) = width {
            let over = self.width().saturating_sub(max);
            let mut left = over;
            for p in parts.iter_mut().filter(|p| p.flex) {
                if left == 0 {
                    break;
                }
                let w = p.text.width();
                let keep = w.saturating_sub(left).max(1);
                p.text = shorten(&p.text, keep);
                left = left.saturating_sub(w - p.text.width());
            }
            let mut room = max;
            for p in parts.iter_mut() {
                let cut = shorten(&p.text, room);
                let was_cut = cut != p.text;
                p.text = cut;
                room = if was_cut { 0 } else { room - p.text.width() };
            }
            parts.retain(|p| !p.text.is_empty());
        }
        let mut out = String::new();
        for p in &parts {
            match (markup, p.color) {
                (Markup::Tmux, Some(c)) => out.push_str(&format!(
                    "#[fg={}]{}#[fg=default]",
                    to_hex(c),
                    p.text.replace('#', "##")
                )),
                (Markup::Tmux, None) => out.push_str(&p.text.replace('#', "##")),
                (Markup::Plain, _) => out.push_str(&p.text),
            }
        }
        out
    }
}

impl Level {
    /// This level, then the shorter ones.
    pub fn and_shorter(self) -> &'static [Level] {
        match self {
            Level::Long => &[Level::Long, Level::Default, Level::Short],
            Level::Default => &[Level::Default, Level::Short],
            Level::Short => &[Level::Short],
        }
    }
}

/// The first of `lines` that fits `width` (lines for shorter levels after longer ones); the
/// last one shortened if none does.
pub fn fit(lines: &[Line], markup: Markup, width: Option<usize>) -> String {
    let fits = |l: &&Line| width.is_none_or(|w| l.width() <= w);
    match lines.iter().find(fits).or(lines.last()) {
        Some(l) => l.render(markup, width),
        None => String::new(),
    }
}

/// `fit` over `level`'s line and the shorter levels' (`line` makes each), so the longest
/// that fits `width` wins.
pub fn fit_levels(
    level: Level,
    markup: Markup,
    width: Option<usize>,
    line: impl Fn(Level) -> Line,
) -> String {
    let lines: Vec<Line> = level.and_shorter().iter().map(|&l| line(l)).collect();
    fit(&lines, markup, width)
}

/// `text` in at most `width` columns, ending in `…` when cut.
pub fn shorten(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    for c in text.chars() {
        let next = format!("{out}{c}");
        if next.width() + 1 > width {
            break;
        }
        out = next;
    }
    out.trim_end().to_string() + "…"
}

/// `3:07`, or `1:40:48` from an hour.
pub fn clock(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A `width`-cell progress bar at `f` (0-1): the played part and the rest.
pub fn bar(f: f64, width: usize) -> (String, String) {
    let done = (f.clamp(0.0, 1.0) * width as f64).round() as usize;
    ("━".repeat(done), "─".repeat(width - done))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> Line {
        let mut l = Line::new();
        l.push("▶ ", Some((1, 2, 3)))
            .flex("Artist – A Long Title", None)
            .push("  1:23/3:45", Some((9, 9, 9)));
        l
    }

    #[test]
    fn plain_and_tmux() {
        assert_eq!(
            line().render(Markup::Plain, None),
            "▶ Artist – A Long Title  1:23/3:45"
        );
        let mut l = Line::new();
        l.push("#1", Some((255, 0, 16))).push(" x", None);
        assert_eq!(
            l.render(Markup::Tmux, None),
            "#[fg=#ff0010]##1#[fg=default] x"
        );
    }

    #[test]
    fn the_title_gives_way_first() {
        let out = line().render(Markup::Plain, Some(25));
        assert_eq!(out, "▶ Artist – A…  1:23/3:45");
        assert_eq!(out.width(), 24);
        let tiny = line().render(Markup::Plain, Some(8));
        assert!(tiny.width() <= 8, "{tiny}");
    }

    #[test]
    fn fit_takes_the_longest_line_that_fits() {
        let line = |t: &str| {
            let mut l = Line::new();
            l.push(t, None);
            l
        };
        let lines = [line("Saturday 21:44"), line("Sat 21:44"), line("21:44")];
        assert_eq!(fit(&lines, Markup::Plain, None), "Saturday 21:44");
        assert_eq!(fit(&lines, Markup::Plain, Some(10)), "Sat 21:44");
        assert_eq!(fit(&lines, Markup::Plain, Some(3)), "21…");
        let mut two = Line::new();
        two.push("Saturday", None)
            .push(" · ", None)
            .push("21:44", None);
        assert_eq!(
            two.render(Markup::Plain, Some(6)),
            "Satur…",
            "one … at the cut"
        );
        assert_eq!(
            Level::Default.and_shorter(),
            &[Level::Default, Level::Short]
        );
    }

    #[test]
    fn empty_parts_are_left_out() {
        let mut l = Line::new();
        l.push("", None);
        assert!(l.is_empty());
    }

    #[test]
    fn levels_times_and_bars() {
        assert_eq!("long".parse(), Ok(Level::Long));
        assert!("loud".parse::<Level>().is_err());
        assert_eq!(clock(187), "3:07");
        assert_eq!(clock(6048), "1:40:48");
        assert_eq!(bar(0.25, 8), ("━━".to_string(), "──────".to_string()));
        assert_eq!(shorten("日本語の歌", 5), "日本…");
    }
}
