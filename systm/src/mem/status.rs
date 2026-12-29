//! `systm mem --status`: `mem 41% 12.9/31 GB`, with swap in the long form while in use.

use rammi::colors::Resolved;
use rammi::status::{Level, Line, Markup};

use super::MemConfig;
use super::meminfo::Mem;
use crate::units;

/// `pressed`: memory pressure is over its level, so the % takes the alarm color.
pub fn line(colors: &Resolved, mem: Option<Mem>, pressed: bool, level: Level) -> Line {
    let mut l = Line::new();
    let Some(m) = mem else { return l };
    if level != Level::Short {
        l.push("mem ", Some(colors.border));
    }
    let f = m.used_frac();
    let color = if pressed {
        colors.alarm
    } else {
        colors.gradient_at(f)
    };
    l.push(format!("{:.0}%", f * 100.0), Some(color));
    if level != Level::Short {
        l.push(
            format!(" {}", units::gb_of(m.used(), m.total)),
            Some(colors.text),
        );
    }
    if level == Level::Long && m.swap_used() > 0 {
        l.push(
            format!(" swap {}", units::bytes(m.swap_used())),
            Some(colors.text),
        );
    }
    l
}

pub fn status_line(c: &MemConfig, level: Level, markup: Markup, width: Option<usize>) -> String {
    let mem = Mem::read();
    let colors = c.colors.resolve();
    let warn = c.part.mem.warn.pressure;
    let pressed = warn > 0 && super::meminfo::read_pressure().is_some_and(|p| p >= warn as f64);
    rammi::status::fit_levels(level, markup, width, |l| line(&colors, mem, pressed, l))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let colors = MemConfig::default().colors.resolve();
        let gib = 1u64 << 30;
        let m = Mem {
            total: 32 * gib,
            available: 19 * gib,
            swap_total: 8 * gib,
            swap_free: 6 * gib,
            ..Mem::default()
        };
        let render = |level| line(&colors, Some(m), false, level).render(Markup::Plain, None);
        assert_eq!(render(Level::Short), "41%");
        assert_eq!(render(Level::Default), "mem 41% 13.0/32 GB");
        assert_eq!(render(Level::Long), "mem 41% 13.0/32 GB swap 2.0 GB");
        assert!(line(&colors, None, false, Level::Default).is_empty());
    }
}
