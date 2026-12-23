//! `verk --status`: the open tasks in one line: how many, how many late, the first one.

use chrono::NaiveDate;
use rammi::colors::Resolved;
use rammi::status::{Level, Line};

use crate::todo::{self, Due, Task};

/// `tasks`: what the list shows, sorted. Empty when nothing is open.
pub fn line(tasks: &[Task], today: NaiveDate, colors: &Resolved, level: Level) -> Line {
    let open: Vec<&Task> = tasks.iter().filter(|t| !t.done).collect();
    let mut l = Line::new();
    let Some(first) = open.first() else {
        return l;
    };
    l.push("☐ ", Some(colors.accent));
    l.push(open.len().to_string(), Some(colors.text));
    let late = open
        .iter()
        .filter(|t| {
            t.due
                .is_some_and(|d| matches!(todo::due_status(d, today), Due::Overdue(_)))
        })
        .count();
    if level == Level::Long && late > 0 {
        l.push(" · ", Some(colors.border));
        l.push(format!("{late} late"), Some(colors.accent));
    }
    if level == Level::Short {
        return l;
    }
    l.push(" · ", Some(colors.border));
    if level == Level::Long
        && let Some(p) = first.priority
    {
        l.push(format!("({p}) "), Some(colors.accent));
    }
    l.flex(todo::shown_text(first), Some(colors.text));
    if level == Level::Long
        && let Some(d) = first.due
    {
        l.push(
            format!(" · {}", todo::due_label(d, today)),
            Some(colors.border),
        );
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use rammi::colors::Colors;
    use rammi::status::Markup;

    #[test]
    fn levels() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let ts = todo::view(
            &todo::parse("(A) Ship fregn due:2026-12-18\nplain\nx done\n"),
            todo::Show {
                done: true,
                later: false,
            },
            "",
            todo::SortBy::Priority,
            today,
        );
        let c = Colors::default().resolve();
        let text = |l| line(&ts, today, &c, l).render(Markup::Plain, None);
        assert_eq!(text(Level::Short), "☐ 2");
        assert_eq!(text(Level::Default), "☐ 2 · Ship fregn");
        assert_eq!(text(Level::Long), "☐ 2 · 1 late · (A) Ship fregn · 1d late");
        assert!(line(&[], today, &c, Level::Long).is_empty());
    }
}
