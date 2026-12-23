//! Per-core detail: which logical CPUs are performance and efficiency cores (Intel's hybrid
//! parts list them in `/sys/devices/cpu_core` and `cpu_atom`), each core's temperature
//! (coretemp's `Core N`, by the CPU's physical core id), and the load average.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const DEVICES: &str = "/sys/devices";
pub const CPUS: &str = "/sys/devices/system/cpu";
pub const LOADAVG: &str = "/proc/loadavg";

/// A kind of core and its logical CPUs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// `P` or `E`.
    pub name: &'static str,
    pub cpus: Vec<usize>,
}

/// `0-3,8,10-11` → [0, 1, 2, 3, 8, 10, 11].
pub fn parse_cpulist(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for part in text.trim().split(',').filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                if let (Ok(a), Ok(b)) = (a.parse::<usize>(), b.parse::<usize>()) {
                    out.extend(a..=b);
                }
            }
            None => out.extend(part.parse::<usize>().ok()),
        }
    }
    out
}

/// P and E cores on a hybrid CPU; empty on one with a single kind.
pub fn groups(devices: &Path) -> Vec<Group> {
    let read = |dir: &str| {
        std::fs::read_to_string(devices.join(dir).join("cpus"))
            .map(|t| parse_cpulist(&t))
            .unwrap_or_default()
    };
    let (p, e) = (read("cpu_core"), read("cpu_atom"));
    if p.is_empty() || e.is_empty() {
        return Vec::new();
    }
    vec![Group { name: "P", cpus: p }, Group { name: "E", cpus: e }]
}

/// Each logical CPU's temperature file: coretemp's `Core <id>` for its physical core id.
/// Empty without coretemp (AMD's k10temp has no per-core sensors).
pub fn core_sensors(hwmon: &Path, cpus: &Path, n: usize) -> Vec<Option<PathBuf>> {
    let mut by_core: HashMap<u32, PathBuf> = HashMap::new();
    for dir in std::fs::read_dir(hwmon).into_iter().flatten().flatten() {
        let dir = dir.path();
        if std::fs::read_to_string(dir.join("name"))
            .ok()
            .as_deref()
            .map(str::trim)
            != Some("coretemp")
        {
            continue;
        }
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            let Some(stem) = name.strip_suffix("_label") else {
                continue;
            };
            let label = std::fs::read_to_string(f.path()).unwrap_or_default();
            if let Some(id) = label
                .trim()
                .strip_prefix("Core ")
                .and_then(|n| n.parse().ok())
            {
                by_core.insert(id, dir.join(format!("{stem}_input")));
            }
        }
    }
    if by_core.is_empty() {
        return Vec::new();
    }
    (0..n)
        .map(|cpu| {
            let id = std::fs::read_to_string(cpus.join(format!("cpu{cpu}/topology/core_id")))
                .ok()?
                .trim()
                .parse::<u32>()
                .ok()?;
            by_core.get(&id).cloned()
        })
        .collect()
}

/// Degrees Celsius per logical CPU (`None` where there's no sensor).
pub fn read_temps(sensors: &[Option<PathBuf>]) -> Vec<Option<f64>> {
    sensors
        .iter()
        .map(|p| {
            let milli: f64 = std::fs::read_to_string(p.as_ref()?)
                .ok()?
                .trim()
                .parse()
                .ok()?;
            Some(milli / 1000.0)
        })
        .collect()
}

/// The 1, 5 and 15 minute load averages.
pub fn parse_loadavg(text: &str) -> Option<[f64; 3]> {
    let mut w = text.split_whitespace().map(|n| n.parse::<f64>().ok());
    Some([w.next()??, w.next()??, w.next()??])
}

pub fn loadavg() -> Option<[f64; 3]> {
    parse_loadavg(&std::fs::read_to_string(LOADAVG).ok()?)
}

/// The mean of `values` at `cpus` and the hottest of `temps` there.
pub fn group_reading(group: &Group, loads: &[f64], temps: &[Option<f64>]) -> (f64, Option<f64>) {
    let l: Vec<f64> = group
        .cpus
        .iter()
        .filter_map(|&c| loads.get(c).copied())
        .collect();
    let mean = if l.is_empty() {
        0.0
    } else {
        l.iter().sum::<f64>() / l.len() as f64
    };
    let hot = group
        .cpus
        .iter()
        .filter_map(|&c| temps.get(c).copied().flatten())
        .reduce(f64::max);
    (mean, hot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpulists() {
        assert_eq!(parse_cpulist("0-3\n"), [0, 1, 2, 3]);
        assert_eq!(parse_cpulist("0-1,4,6-7"), [0, 1, 4, 6, 7]);
        assert!(parse_cpulist("").is_empty());
    }

    #[test]
    fn groups_need_both_kinds() {
        let dir = std::env::temp_dir().join(format!("systm-cores-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("cpu_core")).unwrap();
        std::fs::write(dir.join("cpu_core/cpus"), "0-3\n").unwrap();
        assert!(groups(&dir).is_empty(), "P cores alone aren't hybrid");
        std::fs::create_dir_all(dir.join("cpu_atom")).unwrap();
        std::fs::write(dir.join("cpu_atom/cpus"), "4-15\n").unwrap();
        let g = groups(&dir);
        assert_eq!(
            (g[0].name, g[0].cpus.len(), g[1].name, g[1].cpus.len()),
            ("P", 4, "E", 12)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn loadavg_and_group_readings() {
        assert_eq!(
            parse_loadavg("1.50 1.55 1.77 2/2981 1678390\n"),
            Some([1.5, 1.55, 1.77])
        );
        assert_eq!(parse_loadavg("1.5"), None);
        let g = Group {
            name: "P",
            cpus: vec![0, 2],
        };
        let (mean, hot) = group_reading(&g, &[0.2, 0.9, 0.6], &[Some(50.0), None, Some(61.0)]);
        assert!((mean - 0.4).abs() < 1e-9);
        assert_eq!(hot, Some(61.0));
    }

    #[test]
    fn this_machine_reads() {
        let _ = (groups(Path::new(DEVICES)), loadavg());
        let s = core_sensors(Path::new(super::super::temp::HWMON), Path::new(CPUS), 4);
        assert!(s.is_empty() || s.len() == 4);
    }
}
