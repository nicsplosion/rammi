//! The CPU package temperature: found once in hwmon (coretemp's "Package id 0", k10temp's
//! Tdie/Tctl, zenpower) or the thermal zones (x86_pkg_temp, cpu-thermal), then read each
//! sample.

use std::path::{Path, PathBuf};

pub const HWMON: &str = "/sys/class/hwmon";
pub const THERMAL: &str = "/sys/class/thermal";

/// A file of millidegrees Celsius.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sensor {
    pub path: PathBuf,
    /// e.g. `coretemp Package id 0`, for `--status=long` and debugging.
    pub name: String,
}

impl Sensor {
    pub fn read(&self) -> Option<f64> {
        read_milli(&self.path)
    }
}

pub fn find_default() -> Option<Sensor> {
    find(Path::new(HWMON), Path::new(THERMAL))
}

/// Lower rank wins; `None`: not a CPU package sensor.
fn hwmon_rank(chip: &str, label: &str) -> Option<u8> {
    match (chip, label) {
        ("coretemp", l) if l.starts_with("Package id") => Some(0),
        ("k10temp" | "zenpower", "Tdie") => Some(0),
        ("k10temp" | "zenpower", "Tctl") => Some(1),
        ("cpu_thermal" | "soc_thermal", _) => Some(3),
        _ => None,
    }
}

fn zone_rank(kind: &str) -> Option<u8> {
    match kind {
        "x86_pkg_temp" => Some(2),
        "cpu-thermal" | "cpu_thermal" | "soc-thermal" => Some(3),
        _ => None,
    }
}

pub fn find(hwmon: &Path, thermal: &Path) -> Option<Sensor> {
    let mut best: Option<(u8, Sensor)> = None;
    let mut offer = |rank: u8, s: Sensor| {
        if s.read().is_some() && best.as_ref().is_none_or(|(r, _)| rank < *r) {
            best = Some((rank, s));
        }
    };
    for dir in sorted_dirs(hwmon) {
        let chip = read_trim(&dir.join("name")).unwrap_or_default();
        for input in sorted_files(&dir, "temp", "_input") {
            let stem = input.to_string_lossy();
            let label_path = PathBuf::from(stem.replace("_input", "_label"));
            let label = read_trim(&label_path).unwrap_or_default();
            if let Some(rank) = hwmon_rank(&chip, &label) {
                let name = format!("{chip} {label}").trim().to_string();
                offer(rank, Sensor { path: input, name });
            }
        }
    }
    for dir in sorted_dirs(thermal) {
        if !dir
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("thermal_zone"))
        {
            continue;
        }
        let kind = read_trim(&dir.join("type")).unwrap_or_default();
        if let Some(rank) = zone_rank(&kind) {
            offer(
                rank,
                Sensor {
                    path: dir.join("temp"),
                    name: kind,
                },
            );
        }
    }
    best.map(|(_, s)| s)
}

fn read_trim(p: &Path) -> Option<String> {
    std::fs::read_to_string(p)
        .ok()
        .map(|s| s.trim().to_string())
}

fn read_milli(p: &Path) -> Option<f64> {
    let v: i64 = read_trim(p)?.parse().ok()?;
    Some(v as f64 / 1000.0)
}

fn sorted_dirs(root: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

fn sorted_files(dir: &Path, prefix: &str, suffix: &str) -> Vec<PathBuf> {
    sorted_dirs(dir)
        .into_iter()
        .filter(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .is_some_and(|n| n.starts_with(prefix) && n.ends_with(suffix))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(PathBuf);

    impl Fake {
        fn new(name: &str) -> Fake {
            let root =
                std::env::temp_dir().join(format!("systm-temp-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("hwmon")).unwrap();
            std::fs::create_dir_all(root.join("thermal")).unwrap();
            Fake(root)
        }

        fn file(&self, rel: &str, text: &str) -> &Fake {
            let p = self.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
            self
        }

        fn find(&self) -> Option<Sensor> {
            find(&self.0.join("hwmon"), &self.0.join("thermal"))
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn coretemp_package_beats_cores_and_zones() {
        let f = Fake::new("intel");
        f.file("hwmon/hwmon2/name", "acpitz\n")
            .file("hwmon/hwmon2/temp1_input", "70000\n")
            .file("hwmon/hwmon5/name", "coretemp\n")
            .file("hwmon/hwmon5/temp2_label", "Core 0\n")
            .file("hwmon/hwmon5/temp2_input", "60000\n")
            .file("hwmon/hwmon5/temp1_label", "Package id 0\n")
            .file("hwmon/hwmon5/temp1_input", "63000\n")
            .file("thermal/thermal_zone12/type", "x86_pkg_temp\n")
            .file("thermal/thermal_zone12/temp", "62000\n");
        let s = f.find().unwrap();
        assert_eq!(s.name, "coretemp Package id 0");
        assert_eq!(s.read(), Some(63.0));
    }

    #[test]
    fn amd_prefers_tdie_over_tctl() {
        let f = Fake::new("amd");
        f.file("hwmon/hwmon1/name", "k10temp\n")
            .file("hwmon/hwmon1/temp1_label", "Tctl\n")
            .file("hwmon/hwmon1/temp1_input", "75000\n")
            .file("hwmon/hwmon1/temp2_label", "Tdie\n")
            .file("hwmon/hwmon1/temp2_input", "48500\n");
        assert_eq!(f.find().unwrap().read(), Some(48.5));
    }

    #[test]
    fn falls_back_to_the_package_zone_or_nothing() {
        let f = Fake::new("zone");
        f.file("thermal/thermal_zone0/type", "acpitz\n")
            .file("thermal/thermal_zone0/temp", "40000\n");
        assert_eq!(f.find(), None);
        f.file("thermal/thermal_zone3/type", "x86_pkg_temp\n")
            .file("thermal/thermal_zone3/temp", "55000\n");
        assert_eq!(f.find().unwrap().name, "x86_pkg_temp");
    }

    #[test]
    fn unreadable_sensors_are_skipped() {
        let f = Fake::new("bad");
        f.file("hwmon/hwmon0/name", "coretemp\n")
            .file("hwmon/hwmon0/temp1_label", "Package id 0\n")
            .file("hwmon/hwmon0/temp1_input", "n/a\n");
        assert_eq!(f.find(), None);
    }
}
