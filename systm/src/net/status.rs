//! `systm net --status`: `net ↓ 12 MB/s ↑ 0.4 MB/s`, the average since the previous call
//! (the counters are kept in `$XDG_RUNTIME_DIR/systm/net.stat`), or over a short wait.

use std::path::Path;
use std::time::Duration;

use rammi::colors::Resolved;
use rammi::status::{Level, Line, Markup};

use super::NetConfig;
use super::dev::{self, Counters, Rates};
use super::route;
use crate::{state, units};

const QUICK: Duration = Duration::from_millis(250);

fn current(c: &NetConfig) -> Option<(String, Counters)> {
    let all = dev::read();
    let name = match c.part.net.pinned() {
        Some(n) => n.to_string(),
        None => route::auto(&all.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>())?,
    };
    let counters = dev::find(&all, &name)?;
    Some((name, counters))
}

fn load_state(path: &Path, name: &str) -> Option<(Counters, f64)> {
    let (text, age) = state::load(path)?;
    let mut w = text.split_whitespace();
    (w.next()? == name).then_some(())?;
    let c = Counters {
        rx: w.next()?.parse().ok()?,
        tx: w.next()?.parse().ok()?,
    };
    Some((c, age.as_secs_f64()))
}

fn save_state(path: &Path, name: &str, c: Counters) {
    state::save(path, &format!("{name} {} {}\n", c.rx, c.tx));
}

/// The interface and its rates since the last call (or over a short wait).
pub fn measure(c: &NetConfig, path: &Path) -> Option<(String, Rates)> {
    let (name, now) = current(c)?;
    let rates = match load_state(path, &name).filter(|(_, secs)| *secs > 0.05) {
        Some((prev, secs)) => dev::rates(prev, now, secs),
        None => {
            std::thread::sleep(QUICK);
            let later = dev::find(&dev::read(), &name)?;
            save_state(path, &name, later);
            return Some((name, dev::rates(now, later, QUICK.as_secs_f64())));
        }
    };
    save_state(path, &name, now);
    Some((name, rates))
}

pub fn line(colors: &Resolved, m: Option<&(String, Rates)>, level: Level) -> Line {
    let mut l = Line::new();
    let Some((name, r)) = m else { return l };
    if level != Level::Short {
        l.push("net ", Some(colors.border));
    }
    l.push("↓ ", Some(colors.border));
    l.push(units::rate(r.down), Some(colors.accent));
    l.push(" ↑ ", Some(colors.border));
    l.push(units::rate(r.up), Some(colors.text));
    if level == Level::Long {
        l.push(format!(" {name}"), Some(colors.text));
    }
    l
}

pub fn status_line(c: &NetConfig, level: Level, markup: Markup, width: Option<usize>) -> String {
    let m = measure(c, &state::path("net.stat"));
    let colors = c.colors.resolve();
    rammi::status::fit_levels(level, markup, width, |l| line(&colors, m.as_ref(), l))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        let colors = NetConfig::default().colors.resolve();
        let m = (
            "wlan0".to_string(),
            Rates {
                down: 12e6,
                up: 4e5,
            },
        );
        let render = |level| line(&colors, Some(&m), level).render(Markup::Plain, None);
        assert_eq!(render(Level::Default), "net ↓ 12 MB/s ↑ 0.4 MB/s");
        assert_eq!(render(Level::Short), "↓ 12 MB/s ↑ 0.4 MB/s");
        assert_eq!(render(Level::Long), "net ↓ 12 MB/s ↑ 0.4 MB/s wlan0");
        assert!(line(&colors, None, Level::Default).is_empty());
    }

    #[test]
    fn state_is_per_interface() {
        let path = std::env::temp_dir().join(format!("systm-net-{}", std::process::id()));
        save_state(&path, "eth0", Counters { rx: 5, tx: 6 });
        assert_eq!(
            load_state(&path, "eth0").map(|s| s.0),
            Some(Counters { rx: 5, tx: 6 })
        );
        assert_eq!(
            load_state(&path, "wlan0"),
            None,
            "another interface: start over"
        );
        let _ = std::fs::remove_file(&path);
    }
}
