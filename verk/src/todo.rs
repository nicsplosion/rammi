//! todo.txt lines (https://github.com/todotxt/todo.txt): `x` done marker, `(A)` priority,
//! completion/creation dates, `+project`, `@context`, `key:value` tags.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub done: bool,
    pub priority: Option<char>,
    pub completed: Option<NaiveDate>,
    pub created: Option<NaiveDate>,
    pub text: String,
    pub projects: Vec<String>,
    pub contexts: Vec<String>,
    pub due: Option<NaiveDate>,
    /// `t:` — not shown before this date.
    pub threshold: Option<NaiveDate>,
    /// `h:1` — never shown.
    pub hidden: bool,
    /// `rec:` — what ticking it off brings back: `1w` from that day, `+1w` from the due date.
    pub rec: Option<String>,
    /// 1-based line number in the file, so edits can find the task again.
    pub line: usize,
}

fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

pub fn parse_line(raw: &str, line: usize) -> Option<Task> {
    let mut rest = raw.trim();
    if rest.is_empty() {
        return None;
    }
    let mut done = false;
    let mut completed = None;
    if let Some(r) = rest.strip_prefix("x ") {
        done = true;
        rest = r.trim_start();
        if let Some((d, r)) = rest.split_once(' ').filter(|(d, _)| date(d).is_some()) {
            completed = date(d);
            rest = r.trim_start();
        }
    }
    let mut priority = None;
    let b = rest.as_bytes();
    if b.len() >= 4 && b[0] == b'(' && b[1].is_ascii_uppercase() && b[2] == b')' && b[3] == b' ' {
        priority = Some(b[1] as char);
        rest = rest[4..].trim_start();
    }
    let mut created = None;
    if let Some((d, r)) = rest.split_once(' ').filter(|(d, _)| date(d).is_some()) {
        created = date(d);
        rest = r.trim_start();
    }
    let word = |p: char| -> Vec<String> {
        rest.split_whitespace()
            .filter_map(|w| {
                w.strip_prefix(p)
                    .filter(|t| !t.is_empty())
                    .map(String::from)
            })
            .collect()
    };
    let tag = |key: &str| {
        rest.split_whitespace()
            .find_map(|w| w.strip_prefix(key).filter(|v| !v.is_empty()))
    };
    let due = tag("due:").and_then(date);
    Some(Task {
        threshold: tag("t:").and_then(date),
        hidden: tag("h:") == Some("1"),
        rec: tag("rec:")
            .filter(|r| step(r, NaiveDate::MIN).is_some())
            .map(String::from),
        done,
        priority,
        completed,
        created,
        text: rest.to_string(),
        projects: word('+'),
        contexts: word('@'),
        due,
        line,
    })
}

pub fn parse(text: &str) -> Vec<Task> {
    text.lines()
        .enumerate()
        .filter_map(|(i, l)| parse_line(l, i + 1))
        .collect()
}

/// How the list is ordered; open tasks always come before done ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortBy {
    /// Priority (A first, any before none), then due date, then file order.
    #[default]
    Priority,
    /// Due date (soonest first, none last), then priority, then file order.
    Due,
    /// File order.
    File,
}

impl SortBy {
    pub const ALL: &[SortBy] = &[SortBy::Priority, SortBy::Due, SortBy::File];

    pub fn name(self) -> &'static str {
        match self {
            SortBy::Priority => "priority",
            SortBy::Due => "due date",
            SortBy::File => "file order",
        }
    }
}

pub fn sort(tasks: &mut [Task], by: SortBy) {
    let pri = |t: &Task| t.priority.unwrap_or('~');
    let due = |t: &Task| t.due.unwrap_or(NaiveDate::MAX);
    tasks.sort_by(|a, b| {
        let first = a.done.cmp(&b.done);
        let rest = match by {
            SortBy::Priority => pri(a).cmp(&pri(b)).then_with(|| due(a).cmp(&due(b))),
            SortBy::Due => due(a).cmp(&due(b)).then_with(|| pri(a).cmp(&pri(b))),
            SortBy::File => std::cmp::Ordering::Equal,
        };
        first.then(rest).then_with(|| a.line.cmp(&b.line))
    });
}

/// A filter typed in settings: space-separated terms that must all hold. `+project` and
/// `@context` match those tags, `-term` excludes, any other word matches the text; case is
/// ignored.
pub fn matches(t: &Task, filter: &str) -> bool {
    let text = t.text.to_lowercase();
    let has = |list: &[String], name: &str| list.iter().any(|p| p.to_lowercase() == name);
    filter.split_whitespace().all(|term| {
        let term = term.to_lowercase();
        let (negate, term) = match term.strip_prefix('-').filter(|r| !r.is_empty()) {
            Some(r) => (true, r.to_string()),
            None => (false, term),
        };
        let hit = if let Some(p) = term.strip_prefix('+').filter(|r| !r.is_empty()) {
            has(&t.projects, p)
        } else if let Some(c) = term.strip_prefix('@').filter(|r| !r.is_empty()) {
            has(&t.contexts, c)
        } else {
            text.contains(&term)
        };
        hit != negate
    })
}

/// Which tasks a list shows besides the open ones of today.
#[derive(Clone, Copy, Debug, Default)]
pub struct Show {
    /// Done tasks too.
    pub done: bool,
    /// Tasks whose `t:` date hasn't come yet.
    pub later: bool,
}

/// The tasks to show: open ones (and done ones with `show.done`, ones not started with
/// `show.later`) matching `filter`, sorted. `h:1` tasks never show.
pub fn view(tasks: &[Task], show: Show, filter: &str, by: SortBy, today: NaiveDate) -> Vec<Task> {
    let mut v: Vec<Task> = tasks
        .iter()
        .filter(|t| !t.hidden && (show.done || !t.done) && matches(t, filter))
        .filter(|t| show.later || t.threshold.is_none_or(|d| d <= today))
        .cloned()
        .collect();
    sort(&mut v, by);
    v
}

/// The text without the tags shown apart or not at all (`due:`, `t:`, `h:`).
pub fn shown_text(t: &Task) -> String {
    t.text
        .split(' ')
        .filter(|w| {
            !["due:", "t:", "h:"]
                .iter()
                .any(|k| w.starts_with(k) && w.len() > k.len())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `from` moved on by a `rec:` value (`3d`, `1w`, `2m`, `1y`, `5b` business days; a leading
/// `+` is the caller's concern). `None` if it isn't one.
pub fn step(rec: &str, from: NaiveDate) -> Option<NaiveDate> {
    use chrono::{Datelike, Days, Months, Weekday};
    let r = rec.strip_prefix('+').unwrap_or(rec);
    let unit = r.chars().last()?;
    let n: u32 = r[..r.len() - unit.len_utf8()]
        .parse()
        .ok()
        .filter(|&n| n > 0)?;
    match unit {
        'd' => from.checked_add_days(Days::new(n as u64)),
        'w' => from.checked_add_days(Days::new(7 * n as u64)),
        'm' => from.checked_add_months(Months::new(n)),
        'y' => from.checked_add_months(Months::new(12 * n)),
        'b' => {
            let mut d = from;
            for _ in 0..n {
                d = d.succ_opt()?;
                while matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
                    d = d.succ_opt()?;
                }
            }
            Some(d)
        }
        _ => None,
    }
}

/// Where a due date stands against today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// Days late.
    Overdue(i64),
    Today,
    Tomorrow,
    /// Within the next week: shown as a weekday.
    Soon(i64),
    Later,
}

pub fn due_status(due: NaiveDate, today: NaiveDate) -> Due {
    match (due - today).num_days() {
        d if d < 0 => Due::Overdue(-d),
        0 => Due::Today,
        1 => Due::Tomorrow,
        d if d < 7 => Due::Soon(d),
        _ => Due::Later,
    }
}

/// A short due label: `2d late`, `today`, `tomorrow`, `Fri`, `Dec 24`, `2027-01-05`.
pub fn due_label(due: NaiveDate, today: NaiveDate) -> String {
    use chrono::Datelike;
    match due_status(due, today) {
        Due::Overdue(d) => format!("{d}d late"),
        Due::Today => "today".into(),
        Due::Tomorrow => "tomorrow".into(),
        Due::Soon(_) => due.format("%a").to_string(),
        Due::Later if due.year() == today.year() => due.format("%b %-d").to_string(),
        Due::Later => due.format("%Y-%m-%d").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_line() {
        let t = parse_line("(A) 2026-12-19 Ship fregn +rammi @desk due:2026-12-24", 3).unwrap();
        assert!(!t.done);
        assert_eq!(t.priority, Some('A'));
        assert_eq!(t.created, date("2026-12-19"));
        assert_eq!(t.text, "Ship fregn +rammi @desk due:2026-12-24");
        assert_eq!(t.projects, ["rammi"]);
        assert_eq!(t.contexts, ["desk"]);
        assert_eq!(t.due, date("2026-12-24"));
        assert_eq!(t.line, 3);
    }

    #[test]
    fn done_line() {
        let t = parse_line("x 2026-12-19 2026-12-18 Log out to test outlines", 1).unwrap();
        assert!(t.done);
        assert_eq!(t.completed, date("2026-12-19"));
        assert_eq!(t.created, date("2026-12-18"));
        assert_eq!(t.priority, None);
    }

    #[test]
    fn not_a_priority_or_done() {
        let t = parse_line("(a) lower case is text, xylophone too", 1).unwrap();
        assert_eq!(t.priority, None);
        assert!(!t.done);
        assert!(parse_line("   ", 1).is_none());
    }

    #[test]
    fn sorting() {
        let mut ts = parse("plain\n(B) b\nx (A) done\n(A) a\n(B) b due due:2026-01-01\n");
        sort(&mut ts, SortBy::Priority);
        let order: Vec<_> = ts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(order, ["a", "b due due:2026-01-01", "b", "plain", "done"]);
        sort(&mut ts, SortBy::Due);
        let order: Vec<_> = ts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(order, ["b due due:2026-01-01", "a", "b", "plain", "done"]);
        sort(&mut ts, SortBy::File);
        let order: Vec<_> = ts.iter().map(|t| t.line).collect();
        assert_eq!(order, [1, 2, 4, 5, 3]);
    }

    #[test]
    fn filters() {
        let t = parse_line("(A) Ship fregn +rammi @desk", 1).unwrap();
        assert!(matches(&t, ""));
        assert!(matches(&t, "+Rammi"));
        assert!(matches(&t, "+rammi @desk ship"));
        assert!(!matches(&t, "+ris"));
        assert!(!matches(&t, "@home"));
        assert!(!matches(&t, "-@desk"));
        assert!(matches(&t, "-@home -milk"));
        assert!(matches(&t, "FREG"), "words match inside the text");
    }

    #[test]
    fn view_filters_and_hides_done() {
        let ts = parse("b +x\nx done +x\n(A) a\nc due:2026-12-20 +x\n");
        let text = |v: Vec<Task>| v.into_iter().map(|t| shown_text(&t)).collect::<Vec<_>>();
        let today = date("2026-12-19").unwrap();
        let (open, all) = (
            Show::default(),
            Show {
                done: true,
                later: false,
            },
        );
        assert_eq!(
            text(view(&ts, open, "+x", SortBy::File, today)),
            ["b +x", "c +x"]
        );
        assert_eq!(
            text(view(&ts, all, "+x", SortBy::Due, today)),
            ["c +x", "b +x", "done +x"]
        );
    }

    #[test]
    fn hidden_and_later_tasks() {
        let ts = parse("now\nh:1 placeholder\nsoon t:2026-12-21\nstarted t:2026-12-19\n");
        assert!(ts[1].hidden && ts[2].threshold.is_some());
        let today = date("2026-12-19").unwrap();
        let text = |show| {
            view(&ts, show, "", SortBy::File, today)
                .into_iter()
                .map(|t| shown_text(&t))
                .collect::<Vec<_>>()
        };
        assert_eq!(text(Show::default()), ["now", "started"]);
        assert_eq!(
            text(Show {
                done: false,
                later: true
            }),
            ["now", "soon", "started"],
            "h:1 never shows"
        );
        let t = parse_line("tags t: h:0 rec:1w due:", 1).unwrap();
        assert_eq!(shown_text(&t), "tags t: rec:1w due:", "bare keys are words");
        assert!(!t.hidden && t.threshold.is_none());
        assert_eq!(t.rec.as_deref(), Some("1w"));
        assert_eq!(parse_line("x rec:often", 1).unwrap().rec, None);
    }

    #[test]
    fn rec_steps() {
        let d = |s| date(s).unwrap();
        let from = d("2026-12-19"); // a Saturday
        assert_eq!(step("3d", from), Some(d("2026-12-22")));
        assert_eq!(step("+1w", from), Some(d("2026-12-26")));
        assert_eq!(step("1m", d("2027-01-31")), Some(d("2027-02-28")));
        assert_eq!(step("1y", from), Some(d("2027-12-19")));
        assert_eq!(step("1b", from), Some(d("2026-12-21")), "Monday");
        assert_eq!(step("5b", d("2026-12-21")), Some(d("2026-12-28")));
        for bad in ["", "w", "0d", "1x", "-1d", "1.5d", "+"] {
            assert_eq!(step(bad, from), None, "{bad}");
        }
    }

    #[test]
    fn due_dates() {
        let today = date("2026-12-19").unwrap();
        let d = |s| date(s).unwrap();
        assert_eq!(due_status(d("2026-12-17"), today), Due::Overdue(2));
        assert_eq!(due_status(today, today), Due::Today);
        assert_eq!(due_status(d("2026-12-20"), today), Due::Tomorrow);
        assert_eq!(due_status(d("2026-12-25"), today), Due::Soon(6));
        assert_eq!(due_status(d("2026-12-26"), today), Due::Later);
        assert_eq!(due_label(d("2026-12-17"), today), "2d late");
        assert_eq!(due_label(d("2026-12-25"), today), "Fri");
        assert_eq!(due_label(d("2026-12-31"), today), "Dec 31");
        assert_eq!(due_label(d("2027-01-05"), today), "2027-01-05");
    }
}
