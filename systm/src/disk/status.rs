//! `systm disk --status`: `disk 5% 89G/1.9T` for the root filesystem (the first), every
//! filesystem in the long form.

use rammi::colors::Resolved;
use rammi::status::{Level, Line, Markup};

use super::DiskConfig;
use super::mounts::{self, Mount};
use crate::units;

pub fn line(colors: &Resolved, mounts: &[Mount], level: Level) -> Line {
    let mut l = Line::new();
    if mounts.is_empty() {
        return l;
    }
    if level != Level::Short {
        l.push("disk", Some(colors.border));
    }
    let shown = if level == Level::Long {
        mounts
    } else {
        &mounts[..1]
    };
    for (i, m) in shown.iter().enumerate() {
        if level == Level::Long {
            l.push(format!(" {}", m.name), Some(colors.border));
        }
        let f = m.used_frac();
        let sep = if i == 0 && level == Level::Short {
            ""
        } else {
            " "
        };
        l.push(
            format!("{sep}{:.0}%", f * 100.0),
            Some(colors.gradient_at(f)),
        );
        if level != Level::Short {
            l.push(
                format!(
                    " {}/{}",
                    units::size_short(m.used),
                    units::size_short(m.total)
                ),
                Some(colors.text),
            );
        }
    }
    l
}

pub fn status_line(c: &DiskConfig, level: Level, markup: Markup, width: Option<usize>) -> String {
    let m = mounts::read_mounts();
    let colors = c.colors.resolve();
    rammi::status::fit_levels(level, markup, width, |l| line(&colors, &m, l))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let colors = DiskConfig::default().colors.resolve();
        let gib = 1u64 << 30;
        let m = vec![
            Mount {
                name: "root".into(),
                path: "/".into(),
                dev: "nvme0n1p2".into(),
                total: 1900 * gib,
                used: 95 * gib,
            },
            Mount {
                name: "boot".into(),
                path: "/boot".into(),
                dev: "nvme0n1p1".into(),
                total: 4 * gib,
                used: gib / 4,
            },
        ];
        let render = |level| line(&colors, &m, level).render(Markup::Plain, None);
        assert_eq!(render(Level::Short), "5%");
        assert_eq!(render(Level::Default), "disk 5% 95G/1.9T");
        assert_eq!(
            render(Level::Long),
            "disk root 5% 95G/1.9T boot 6% 256M/4.0G"
        );
        assert!(line(&colors, &[], Level::Default).is_empty());
    }
}
