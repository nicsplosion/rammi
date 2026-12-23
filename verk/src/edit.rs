//! Changes to the todo file (`verk add` and `verk done`, and the box's own add, done,
//! reopen, edit and delete): the edits work on the text and leave every other line (and its
//! line ending) as it was; `write` replaces the file through a temporary file.

use std::io;
use std::path::Path;

use chrono::NaiveDate;

use crate::todo;

fn split_priority(s: &str) -> (Option<char>, &str) {
    let b = s.as_bytes();
    if b.len() >= 4 && b[0] == b'(' && b[1].is_ascii_uppercase() && b[2] == b')' && b[3] == b' ' {
        (Some(b[1] as char), s[4..].trim_start())
    } else {
        (None, s)
    }
}

fn starts_with_date(s: &str) -> bool {
    let first = s.split(' ').next().unwrap_or("");
    NaiveDate::parse_from_str(first, "%Y-%m-%d").is_ok()
}

/// `task` as a todo.txt line: today's creation date after the priority, unless it has one.
pub fn new_line(task: &str, today: NaiveDate) -> Result<String, String> {
    let task = task.trim();
    if task.is_empty() {
        return Err("nothing to add".into());
    }
    if task.contains(['\n', '\r']) {
        return Err("a task is one line".into());
    }
    if task.starts_with("x ") {
        return Ok(task.to_string());
    }
    let (pri, rest) = split_priority(task);
    if starts_with_date(rest) {
        return Ok(task.to_string());
    }
    let pri = pri.map(|p| format!("({p}) ")).unwrap_or_default();
    Ok(format!("{pri}{today} {rest}"))
}

/// The file with `task` appended; also its line number.
pub fn add(text: &str, task: &str, today: NaiveDate) -> Result<(String, usize), String> {
    let line = new_line(task, today)?;
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&line);
    out.push('\n');
    let n = out.lines().count();
    Ok((out, n))
}

/// The next one of a `rec:` task (`body` is its open line), done `today`: due and `t:`
/// dates moved on (`rec:1w` from today, `rec:+1w` from the old dates; a task with neither
/// gets a due date), a creation date of today if it had one. `None` without `rec:`.
pub fn recur(body: &str, today: NaiveDate) -> Option<String> {
    let task = todo::parse_line(body, 1)?;
    let rec = task.rec.as_deref()?;
    let strict = rec.starts_with('+');
    let from = |old: Option<NaiveDate>| if strict { old.unwrap_or(today) } else { today };
    let due = task.due.and_then(|_| todo::step(rec, from(task.due)));
    let threshold = match (task.threshold, task.due, due) {
        // Keeps its distance from the due date.
        (Some(t), Some(d), Some(nd)) => Some(t + (nd - d)),
        (Some(t), None, _) => todo::step(rec, from(Some(t))),
        _ => None,
    };
    let (pri, rest) = split_priority(body.trim());
    let mut words: Vec<String> = rest
        .split(' ')
        .map(|w| {
            if let (Some(_), Some(d)) = (w.strip_prefix("due:"), due) {
                format!("due:{d}")
            } else if let (Some(_), Some(d)) = (w.strip_prefix("t:"), threshold) {
                format!("t:{d}")
            } else {
                w.to_string()
            }
        })
        .collect();
    if task.created.is_some() {
        words[0] = today.to_string();
    }
    if task.due.is_none() && task.threshold.is_none() {
        words.push(format!("due:{}", todo::step(rec, today)?));
    }
    let pri = pri.map(|p| format!("({p}) ")).unwrap_or_default();
    Some(format!("{pri}{}", words.join(" ")))
}

/// The file with line `n` (1-based) marked done today: `x <today> <created> text`; a
/// priority is kept as a `pri:A` tag. A `rec:` task's next one is added at the end. Also
/// the done line and the added one.
pub fn done(
    text: &str,
    n: usize,
    today: NaiveDate,
) -> Result<(String, String, Option<String>), String> {
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let Some(raw) = n.checked_sub(1).and_then(|i| lines.get(i)) else {
        return Err(format!("no line {n}"));
    };
    let body = raw.trim_end_matches(['\n', '\r']);
    let ending = &raw[body.len()..];
    let Some(task) = todo::parse_line(body, n) else {
        return Err(format!("line {n} is empty"));
    };
    if task.done {
        return Err(format!("{n} is done already"));
    }
    let (pri, rest) = split_priority(body.trim());
    let mut line = format!("x {today} {rest}");
    if let Some(p) = pri {
        line.push_str(&format!(" pri:{p}"));
    }
    let replaced = format!("{line}{ending}");
    lines[n - 1] = &replaced;
    let mut out = lines.concat();
    let next = recur(body, today);
    if let Some(next) = &next {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(next);
        out.push('\n');
    }
    Ok((out, line, next))
}

/// Line `n` (1-based) without its line ending.
pub fn line(text: &str, n: usize) -> Option<&str> {
    let raw = text.split_inclusive('\n').nth(n.checked_sub(1)?)?;
    Some(raw.trim_end_matches(['\n', '\r']))
}

/// `Ok` if line `n` still holds `task` (same text, same done state), so an edit made from a
/// list read earlier lands on the right line.
pub fn check(text: &str, n: usize, task: &todo::Task) -> Result<(), String> {
    match line(text, n).and_then(|l| todo::parse_line(l, n)) {
        Some(t) if t.text == task.text && t.done == task.done => Ok(()),
        _ => Err("the file changed; try again".into()),
    }
}

/// The file with line `n` replaced by `new` (one line), its line ending kept.
fn set_line(text: &str, n: usize, new: Option<&str>) -> Result<String, String> {
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let Some(raw) = n.checked_sub(1).and_then(|i| lines.get(i)) else {
        return Err(format!("no line {n}"));
    };
    let body = raw.trim_end_matches(['\n', '\r']);
    let replaced = new.map(|l| format!("{l}{}", &raw[body.len()..]));
    match &replaced {
        Some(r) => lines[n - 1] = r,
        None => {
            lines.remove(n - 1);
        }
    }
    Ok(lines.concat())
}

/// The file with line `n` reopened: the `x` and completion date dropped, a `pri:A` tag
/// back in front as `(A)`. Also the new line.
pub fn undone(text: &str, n: usize) -> Result<(String, String), String> {
    let body = line(text, n).ok_or_else(|| format!("no line {n}"))?;
    let Some(rest) = body.trim().strip_prefix("x ") else {
        return Err(format!("{n} isn't done"));
    };
    let mut rest = rest.trim_start();
    // The completion date, when a creation date follows it (or nothing else is dated).
    if let Some((d, r)) = rest.split_once(' ')
        && NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok()
    {
        rest = r.trim_start();
    }
    let mut pri = None;
    let words: Vec<&str> = rest
        .split(' ')
        .filter(|w| match w.strip_prefix("pri:") {
            Some(p) if p.len() == 1 && p.as_bytes()[0].is_ascii_uppercase() => {
                pri = p.chars().next();
                false
            }
            _ => true,
        })
        .collect();
    let mut new = words.join(" ");
    if let Some(p) = pri {
        new = format!("({p}) {new}");
    }
    Ok((set_line(text, n, Some(&new))?, new))
}

/// The file with line `n` replaced by `task` (as typed: one line, not empty).
pub fn replace(text: &str, n: usize, task: &str) -> Result<String, String> {
    let task = task.trim();
    if task.is_empty() {
        return Err("a task needs text".into());
    }
    if task.contains(['\n', '\r']) {
        return Err("a task is one line".into());
    }
    set_line(text, n, Some(task))
}

/// The file without line `n`.
pub fn delete(text: &str, n: usize) -> Result<String, String> {
    set_line(text, n, None)
}

/// Replaces `path` with `text` through a temporary file in the same folder (a symlink's
/// target is replaced, the link kept), keeping the file's permissions.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    rammi::config::write_atomic(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()
    }

    #[test]
    fn new_lines_get_a_creation_date() {
        let t = today();
        assert_eq!(
            new_line("Buy milk @shop", t).unwrap(),
            "2026-12-19 Buy milk @shop"
        );
        assert_eq!(
            new_line(" (A) Ship it ", t).unwrap(),
            "(A) 2026-12-19 Ship it"
        );
        assert_eq!(new_line("2026-01-02 dated", t).unwrap(), "2026-01-02 dated");
        assert_eq!(
            new_line("(B) 2026-01-02 dated", t).unwrap(),
            "(B) 2026-01-02 dated"
        );
        assert!(new_line("  ", t).is_err());
        assert!(new_line("two\nlines", t).is_err());
    }

    #[test]
    fn add_appends_and_counts_lines() {
        let t = today();
        assert_eq!(add("", "a", t).unwrap(), ("2026-12-19 a\n".into(), 1));
        assert_eq!(
            add("one\ntwo", "a", t).unwrap(),
            ("one\ntwo\n2026-12-19 a\n".into(), 3)
        );
        assert_eq!(add("one\n\n", "a", t).unwrap().1, 3);
    }

    #[test]
    fn done_changes_only_its_line() {
        let text = "(A) 2026-12-01 Ship +rammi\r\nkeep  this   spacing\n(b) not a priority";
        let (out, line, next) = done(text, 1, today()).unwrap();
        assert_eq!(next, None);
        assert_eq!(line, "x 2026-12-19 2026-12-01 Ship +rammi pri:A");
        assert_eq!(
            out,
            "x 2026-12-19 2026-12-01 Ship +rammi pri:A\r\nkeep  this   spacing\n(b) not a priority"
        );
        let (out, ..) = done(text, 3, today()).unwrap();
        assert!(
            out.ends_with("spacing\nx 2026-12-19 (b) not a priority"),
            "{out}"
        );
    }

    #[test]
    fn done_refuses_what_it_cant_do() {
        let text = "x 2026-12-18 old\n\nopen\n";
        assert!(done(text, 1, today()).unwrap_err().contains("done already"));
        assert!(done(text, 2, today()).unwrap_err().contains("empty"));
        assert!(done(text, 4, today()).unwrap_err().contains("no line"));
        assert!(done(text, 0, today()).is_err());
        assert!(done(text, 3, today()).is_ok());
    }

    #[test]
    fn undone_reopens_with_its_priority() {
        let text = "x 2026-12-19 2026-12-01 Ship +rammi pri:A\r\nx 2026-12-19 plain\nopen\n";
        let (out, line) = undone(text, 1).unwrap();
        assert_eq!(line, "(A) 2026-12-01 Ship +rammi");
        assert_eq!(
            out,
            "(A) 2026-12-01 Ship +rammi\r\nx 2026-12-19 plain\nopen\n"
        );
        assert_eq!(undone(text, 2).unwrap().1, "plain");
        assert!(undone(text, 3).unwrap_err().contains("isn't done"));
        let (round, ..) = done(&undone(text, 1).unwrap().0, 1, today()).unwrap();
        assert!(
            round.starts_with("x 2026-12-19 2026-12-01 Ship +rammi pri:A\r\n"),
            "{round}"
        );
    }

    #[test]
    fn done_brings_a_rec_task_back() {
        let t = today();
        let text = "(A) 2026-12-01 Water plants due:2026-12-18 t:2026-12-16 rec:1w\nother";
        let (out, done_line, next) = done(text, 1, t).unwrap();
        assert!(done_line.starts_with("x 2026-12-19 2026-12-01 Water plants"));
        let next = next.unwrap();
        assert_eq!(
            next,
            "(A) 2026-12-19 Water plants due:2026-12-26 t:2026-12-24 rec:1w"
        );
        assert_eq!(out, format!("{done_line}\nother\n{next}\n"));
        let strict = recur("Pay rent due:2026-12-01 rec:+1m", t).unwrap();
        assert_eq!(
            strict, "Pay rent due:2027-01-01 rec:+1m",
            "from the old due date"
        );
        assert_eq!(
            recur("Stretch rec:2d", t).unwrap(),
            "Stretch rec:2d due:2026-12-21"
        );
        assert_eq!(
            recur("Review t:2026-12-10 rec:+1w", t).unwrap(),
            "Review t:2026-12-17 rec:+1w"
        );
        assert_eq!(recur("plain", t), None);
    }

    #[test]
    fn replace_and_delete_touch_only_their_line() {
        let text = "one\r\ntwo\nthree";
        assert_eq!(replace(text, 2, " (B) 2 ").unwrap(), "one\r\n(B) 2\nthree");
        assert_eq!(replace(text, 3, "3").unwrap(), "one\r\ntwo\n3");
        assert!(replace(text, 1, "  ").is_err());
        assert!(replace(text, 1, "a\nb").is_err());
        assert!(replace(text, 4, "x").is_err());
        assert_eq!(delete(text, 1).unwrap(), "two\nthree");
        assert_eq!(delete(text, 3).unwrap(), "one\r\ntwo\n");
        assert!(delete(text, 0).is_err());
    }

    #[test]
    fn check_finds_a_moved_line() {
        let text = "(A) first\nsecond\n";
        let t = todo::parse_line("(A) first", 1).unwrap();
        assert!(check(text, 1, &t).is_ok());
        assert!(check(text, 2, &t).is_err());
        assert!(check("second\n(A) first\n", 1, &t).is_err());
        assert_eq!(line(text, 2), Some("second"));
        assert_eq!(line(text, 3), None);
    }

    #[test]
    fn write_replaces_through_a_link() {
        let dir = std::env::temp_dir().join(format!("verk-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let real = dir.join("real.txt");
        let link = dir.join("todo.txt");
        fs::write(&real, "old\n").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write(&link, "new\n").unwrap();
        assert_eq!(fs::read_to_string(&real).unwrap(), "new\n");
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            2,
            "no temporary file left"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
