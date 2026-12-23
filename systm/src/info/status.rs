//! `systm info --status`: `Arch Linux up 5h 12m` (default), the distro alone (short), and
//! the kernel and memory too (long).

use rammi::colors::Resolved;
use rammi::status::{Level, Line, Markup};

use super::InfoConfig;
use super::facts;
use crate::mem::meminfo::Mem;
use crate::units;

pub struct Summary {
    pub distro: Option<String>,
    pub kernel: Option<String>,
    pub uptime: Option<f64>,
    pub mem: Option<(u64, u64)>,
}

pub fn line(colors: &Resolved, s: &Summary, level: Level) -> Line {
    let mut l = Line::new();
    let part = |l: &mut Line, text: String, color| {
        if !l.is_empty() {
            l.push(" ", None);
        }
        l.push(text, Some(color));
    };
    if let Some(d) = &s.distro {
        part(&mut l, d.clone(), colors.text);
    }
    if level == Level::Short {
        return l;
    }
    if level == Level::Long
        && let Some(k) = &s.kernel
    {
        part(&mut l, k.clone(), colors.border);
    }
    if let Some(u) = s.uptime {
        part(&mut l, format!("up {}", units::duration(u)), colors.text);
    }
    if level == Level::Long
        && let Some((used, total)) = s.mem
    {
        part(
            &mut l,
            format!("mem {}", units::gb_of(used, total)),
            colors.text,
        );
    }
    l
}

pub fn status_line(c: &InfoConfig, level: Level, markup: Markup, width: Option<usize>) -> String {
    let s = Summary {
        distro: facts::distro(),
        kernel: facts::kernel(),
        uptime: crate::cpu::info::uptime(),
        mem: Mem::read().map(|m| (m.used(), m.total)),
    };
    let colors = c.colors.resolve();
    rammi::status::fit_levels(level, markup, width, |l| line(&colors, &s, l))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let colors = InfoConfig::default().colors.resolve();
        let s = Summary {
            distro: Some("Arch Linux".into()),
            kernel: Some("6.1.0-test".into()),
            uptime: Some(3.0 * 3600.0),
            mem: None,
        };
        let render = |level| line(&colors, &s, level).render(Markup::Plain, None);
        assert_eq!(render(Level::Short), "Arch Linux");
        assert_eq!(render(Level::Default), "Arch Linux up 3h 0m");
        assert_eq!(render(Level::Long), "Arch Linux 6.1.0-test up 3h 0m");
    }
}
