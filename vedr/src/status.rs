//! `vedr --status`: the weather now in one line, from the cache.

use rammi::status::{Level, Line};

use crate::config::Config;
use crate::weather::{Condition, Weather};

/// One character for a condition (two columns for ⛅ and ⚡).
pub fn glyph(c: Condition, day: bool) -> &'static str {
    match c {
        Condition::Clear if day => "☀",
        Condition::Clear => "☾",
        Condition::PartlyCloudy if day => "⛅",
        Condition::PartlyCloudy | Condition::Cloudy => "☁",
        Condition::Fog => "≋",
        Condition::Drizzle | Condition::Rain => "☂",
        Condition::Sleet | Condition::Snow => "❄",
        Condition::Thunder => "⚡",
    }
}

pub fn line(c: &Config, w: &Weather, level: Level) -> Line {
    let colors = c.colors.resolve();
    let deg = |t: f64| format!("{}°", t.round() as i64);
    let mut l = Line::new();
    if level == Level::Long {
        let place = if w.place.is_empty() {
            c.weather.place_text()
        } else {
            w.place.clone()
        };
        l.push(format!("{place} "), Some(colors.text));
    }
    l.push(
        format!("{} ", glyph(w.now.condition, w.now.is_day)),
        Some(colors.accent),
    );
    l.push(
        format!("{}{}", w.now.temp.round() as i64, c.weather.units.temp()),
        Some(colors.text),
    );
    let today = w.days.first();
    if level != Level::Short
        && let Some(d) = today
    {
        l.push(format!(" ↑{}", deg(d.high)), Some(colors.gradient_at(1.0)));
        l.push(format!(" ↓{}", deg(d.low)), Some(colors.gradient_at(0.0)));
    }
    if level == Level::Long
        && let Some(p) = today.and_then(|d| d.precip)
    {
        l.push(" · ", Some(colors.border));
        l.push(format!("rain {}%", p.round() as i64), Some(colors.text));
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::weather::{Day, Now};
    use chrono::NaiveDate;
    use rammi::status::Markup;

    fn weather() -> Weather {
        Weather {
            place: "Los Angeles".into(),
            now: Now {
                temp: 57.6,
                condition: Condition::Clear,
                is_day: true,
                ..Default::default()
            },
            hours: vec![],
            days: vec![Day {
                date: NaiveDate::from_ymd_opt(2026, 12, 19).unwrap(),
                high: 78.2,
                low: 46.9,
                precip: Some(0.0),
                condition: Condition::Clear,
            }],
        }
    }

    #[test]
    fn levels() {
        let (c, w) = (Config::default(), weather());
        let text = |l| line(&c, &w, l).render(Markup::Plain, None);
        assert_eq!(text(Level::Short), "☀ 58°F");
        assert_eq!(text(Level::Default), "☀ 58°F ↑78° ↓47°");
        assert_eq!(text(Level::Long), "Los Angeles ☀ 58°F ↑78° ↓47° · rain 0%");
    }

    #[test]
    fn night_and_no_forecast() {
        let c = Config::default();
        let mut w = weather();
        w.now.is_day = false;
        w.days.clear();
        assert_eq!(
            line(&c, &w, Level::Long).render(Markup::Plain, None),
            "Los Angeles ☾ 58°F"
        );
    }
}
