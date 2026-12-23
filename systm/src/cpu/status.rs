//! `systm cpu --status`: `cpu 23% 54°`. The load is the average since the last call: each
//! call keeps `/proc/stat`'s totals in `$XDG_RUNTIME_DIR/systm/cpu.stat`. Without a recent
//! one it measures for a moment instead.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rammi::colors::Resolved;
use rammi::status::{Level, Line};

use super::CpuConfig;
use super::stat::{Stat, Times};
use super::temp;
use crate::state;

const QUICK: Duration = Duration::from_millis(150);

pub fn state_path() -> PathBuf {
    state::path("cpu.stat")
}

fn load_state(path: &Path) -> Option<Times> {
    let (text, _) = state::load(path)?;
    let (busy, total) = text.trim().split_once(' ')?;
    Some(Times {
        busy: busy.parse().ok()?,
        total: total.parse().ok()?,
        ..Times::default()
    })
}

fn save_state(path: &Path, t: Times) {
    state::save(path, &format!("{} {}\n", t.busy, t.total));
}

/// The busy fraction since the last call (or over a short wait).
pub fn measure(path: &Path) -> Option<f64> {
    let now = Stat::read()?.all;
    let load = match load_state(path).filter(|p| now.total > p.total) {
        Some(prev) => now.busy_since(prev),
        None => {
            std::thread::sleep(QUICK);
            let later = Stat::read()?.all;
            save_state(path, later);
            return Some(later.busy_since(now));
        }
    };
    save_state(path, now);
    Some(load)
}

pub fn line(colors: &Resolved, load: Option<f64>, temp: Option<f64>, level: Level) -> Line {
    let mut l = Line::new();
    let Some(load) = load else { return l };
    if level != Level::Short {
        l.push("cpu ", Some(colors.border));
    }
    l.push(
        format!("{:.0}%", load * 100.0),
        Some(colors.gradient_at(load)),
    );
    if let Some(t) = temp {
        l.push(format!(" {t:.0}°"), Some(colors.text));
    }
    if level == Level::Long
        && let Some(avg) = loadavg()
    {
        l.push(format!(" load {avg}"), Some(colors.text));
    }
    l
}

fn loadavg() -> Option<String> {
    let text = std::fs::read_to_string("/proc/loadavg").ok()?;
    text.split_whitespace().next().map(str::to_string)
}

pub fn status_line(
    c: &CpuConfig,
    level: Level,
    markup: rammi::status::Markup,
    width: Option<usize>,
) -> String {
    let load = measure(&state_path());
    let temp = (c.part.cpu.temperature)
        .then(|| temp::find_default().and_then(|s| s.read()))
        .flatten();
    let colors = c.colors.resolve();
    rammi::status::fit_levels(level, markup, width, |l| line(&colors, load, temp, l))
}

#[cfg(test)]
mod tests {
    use rammi::status::Markup;

    use super::*;

    #[test]
    fn levels() {
        let colors = CpuConfig::default().colors.resolve();
        let render =
            |level, temp| line(&colors, Some(0.234), temp, level).render(Markup::Plain, None);
        assert_eq!(render(Level::Default, Some(54.4)), "cpu 23% 54°");
        assert_eq!(render(Level::Short, None), "23%");
        assert!(render(Level::Long, None).starts_with("cpu 23% load "));
        assert!(line(&colors, None, Some(50.0), Level::Default).is_empty());
    }

    #[test]
    fn second_call_measures_since_the_first() {
        let path = std::env::temp_dir().join(format!("systm-status-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let first = measure(&path).unwrap();
        assert!((0.0..=1.0).contains(&first));
        assert!(load_state(&path).is_some(), "kept for the next call");
        std::thread::sleep(Duration::from_millis(30));
        let second = measure(&path).unwrap();
        assert!((0.0..=1.0).contains(&second));
        let _ = std::fs::remove_file(&path);
    }
}
