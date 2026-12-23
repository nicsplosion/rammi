//! `systm gpu --status`: `gpu 14% 2.1 GHz`, measured over a short wait.

use std::path::Path;

use rammi::colors::Resolved;
use rammi::status::{Level, Line, Markup};

use super::GpuConfig;
use super::card::{self, Card};
use super::load::{self, Reading};
use crate::units;

pub fn line(colors: &Resolved, r: Option<&Reading>, level: Level) -> Line {
    let mut l = Line::new();
    let Some(r) = r else { return l };
    let Some(busy) = r.busy else { return l };
    if level != Level::Short {
        l.push("gpu ", Some(colors.border));
    }
    l.push(
        format!("{:.0}%", busy * 100.0),
        Some(colors.gradient_at(busy)),
    );
    if level != Level::Short
        && let Some((act, _)) = r.freq.filter(|f| f.0 > 0.0)
    {
        l.push(format!(" {}", units::mhz(act)), Some(colors.text));
    }
    if level == Level::Long {
        if let Some(t) = r.temp {
            l.push(format!(" {t:.0}°"), Some(colors.text));
        }
        if let Some(w) = r.watts {
            l.push(format!(" {w:.0} W"), Some(colors.text));
        }
    }
    l
}

pub fn status_line(c: &GpuConfig, level: Level, markup: Markup, width: Option<usize>) -> String {
    let reading = card::find(Path::new(card::DRM)).map(|card: Card| load::quick(card));
    let colors = c.colors.resolve();
    rammi::status::fit_levels(level, markup, width, |l| line(&colors, reading.as_ref(), l))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let colors = GpuConfig::default().colors.resolve();
        let r = Reading {
            busy: Some(0.14),
            freq: Some((2150.0, 2500.0)),
            temp: Some(45.0),
            ..Reading::default()
        };
        let render = |level| line(&colors, Some(&r), level).render(Markup::Plain, None);
        assert_eq!(render(Level::Short), "14%");
        assert_eq!(render(Level::Default), "gpu 14% 2.1 GHz");
        assert_eq!(render(Level::Long), "gpu 14% 2.1 GHz 45°");
        assert!(line(&colors, None, Level::Default).is_empty(), "no gpu");
    }
}
