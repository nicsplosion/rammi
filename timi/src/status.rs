//! `timi --status`: the date and time in one line.

use chrono::NaiveDateTime;
use rammi::status::{Level, Line};

use crate::clock::time_text;
use crate::config::{Config, DateStyle};

pub fn line(c: &Config, level: Level, now: NaiveDateTime) -> Line {
    let colors = c.colors.resolve();
    // Seconds only in the long line: status bars refresh every few seconds.
    let seconds = level == Level::Long && c.clock.seconds;
    let (time, suffix) = time_text(now, c.clock.hour24, seconds);
    let time = match suffix {
        Some(s) => format!("{time} {s}"),
        None => time,
    };
    let date = match level {
        Level::Short => None,
        Level::Default => c.clock.date.format(),
        Level::Long => DateStyle::Long.format(),
    };
    let mut l = Line::new();
    if let Some(fmt) = date {
        l.push(now.format(fmt).to_string(), Some(colors.text));
        let sep = if level == Level::Long { " · " } else { " " };
        l.push(sep, Some(colors.border));
    }
    l.push(time, Some(colors.gradient_at(0.5)));
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use rammi::status::Markup;

    fn at() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 19)
            .unwrap()
            .and_hms_opt(21, 44, 7)
            .unwrap()
    }

    fn text(c: &Config, level: Level) -> String {
        line(c, level, at()).render(Markup::Plain, None)
    }

    #[test]
    fn levels() {
        let mut c = Config::default();
        c.clock.hour24 = true;
        c.clock.date = DateStyle::Short;
        assert_eq!(text(&c, Level::Short), "21:44");
        assert_eq!(text(&c, Level::Default), "Sat Dec 19 21:44");
        assert_eq!(text(&c, Level::Long), "Saturday, December 19 · 21:44");
        c.clock.seconds = true;
        assert_eq!(text(&c, Level::Long), "Saturday, December 19 · 21:44:07");
        assert_eq!(text(&c, Level::Default), "Sat Dec 19 21:44");
    }

    #[test]
    fn follows_the_config() {
        let mut c = Config::default();
        c.clock.hour24 = false;
        c.clock.date = DateStyle::Off;
        assert_eq!(text(&c, Level::Default), "9:44 PM");
        c.clock.date = DateStyle::Numeric;
        assert_eq!(text(&c, Level::Default), "2026-12-19 9:44 PM");
        let tmux = line(&c, Level::Short, at()).render(Markup::Tmux, None);
        assert!(
            tmux.starts_with("#[fg=#") && tmux.contains("9:44 PM"),
            "{tmux}"
        );
    }
}
