//! `systm battery --status`: `bat 87% ↓ 12 W 2h 41m`, `bat 100% AC`; empty without a
//! battery.

use std::path::Path;

use rammi::colors::Resolved;
use rammi::status::{Level, Line, Markup};

use super::BatteryConfig;
use super::supply::{self, Battery, State};
use crate::units;

pub fn line(colors: &Resolved, b: Option<&Battery>, on_ac: bool, level: Level) -> Line {
    let mut l = Line::new();
    let Some(b) = b else { return l };
    if level != Level::Short {
        l.push("bat ", Some(colors.border));
    }
    let f = b.percent / 100.0;
    l.push(format!("{:.0}%", b.percent), Some(colors.gradient_at(f)));
    if level == Level::Short {
        return l;
    }
    if on_ac && b.idle() {
        l.push(" AC", Some(colors.text));
        return l;
    }
    if let Some(w) = b.watts {
        let arrow = if b.state == State::Charging {
            "↑"
        } else {
            "↓"
        };
        l.push(format!(" {arrow} {w:.0} W"), Some(colors.text));
        if let Some(secs) = supply::time_left(b, w) {
            l.push(format!(" {}", units::duration(secs)), Some(colors.text));
        }
    }
    l
}

pub fn status_line(
    c: &BatteryConfig,
    level: Level,
    markup: Markup,
    width: Option<usize>,
) -> String {
    let (all, battery) = supply::read(Path::new(supply::DIR));
    let colors = c.colors.resolve();
    rammi::status::fit_levels(level, markup, width, |l| {
        line(&colors, battery.as_ref(), supply::on_ac(&all), l)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let colors = BatteryConfig::default().colors.resolve();
        let mut b = Battery {
            state: State::Discharging,
            percent: 87.0,
            watts: Some(12.0),
            wh_now: Some(32.2),
            ..Battery::default()
        };
        let render =
            |b: &Battery, ac, level| line(&colors, Some(b), ac, level).render(Markup::Plain, None);
        assert_eq!(render(&b, false, Level::Default), "bat 87% ↓ 12 W 2h 41m");
        assert_eq!(render(&b, false, Level::Short), "87%");
        b.state = State::Full;
        b.percent = 100.0;
        assert_eq!(render(&b, true, Level::Default), "bat 100% AC");
        assert!(
            line(&colors, None, true, Level::Default).is_empty(),
            "no battery"
        );
    }
}
