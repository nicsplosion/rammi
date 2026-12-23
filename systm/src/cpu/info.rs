//! The optional info text: the CPU's model (`/proc/cpuinfo`), its clock (cpufreq, else
//! `/proc/cpuinfo`'s `cpu MHz`) and the uptime (`/proc/uptime`).

use std::path::Path;

const CPUINFO: &str = "/proc/cpuinfo";
const CPUS: &str = "/sys/devices/system/cpu";
const UPTIME: &str = "/proc/uptime";

/// Words that say nothing about which CPU it is.
const NOISE: &[&str] = &["Intel", "AMD", "CPU", "Processor"];

/// `Intel(R) Core(TM) Ultra X9 388H` → `Core Ultra X9 388H`: no trademarks, vendor,
/// "CPU"/"Processor", core count, base clock or integrated graphics.
pub fn shorten_model(name: &str) -> String {
    let mut s = name.to_string();
    for mark in ["(R)", "(r)", "(TM)", "(tm)", "®", "™"] {
        s = s.replace(mark, " ");
    }
    for cut in [" @ ", " with ", " w/ "] {
        if let Some(i) = s.find(cut) {
            s.truncate(i);
        }
    }
    let words: Vec<&str> = (s.split_whitespace())
        .filter(|w| !NOISE.contains(w))
        .filter(|w| {
            !w.strip_suffix("-Core")
                .is_some_and(|n| n.parse::<u32>().is_ok())
        })
        .collect();
    words.join(" ")
}

/// The first `model name` in `/proc/cpuinfo`'s text.
pub fn model_in(cpuinfo: &str) -> Option<String> {
    let line = cpuinfo.lines().find(|l| l.starts_with("model name"))?;
    let name = shorten_model(line.split_once(':')?.1);
    (!name.is_empty()).then_some(name)
}

pub fn model() -> Option<String> {
    model_in(&std::fs::read_to_string(CPUINFO).ok()?)
}

/// The average of `cpu MHz` lines.
fn cpuinfo_mhz(cpuinfo: &str) -> Option<f64> {
    let mhz: Vec<f64> = (cpuinfo.lines())
        .filter(|l| l.starts_with("cpu MHz"))
        .filter_map(|l| l.split_once(':')?.1.trim().parse().ok())
        .collect();
    (!mhz.is_empty()).then(|| mhz.iter().sum::<f64>() / mhz.len() as f64)
}

/// The cores' average clock in MHz.
pub fn clock_mhz() -> Option<f64> {
    let khz: Vec<f64> = (std::fs::read_dir(CPUS).ok()?.flatten())
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.strip_prefix("cpu")
                .is_some_and(|n| n.parse::<u32>().is_ok())
        })
        .filter_map(|e| read_num(&e.path().join("cpufreq/scaling_cur_freq")))
        .collect();
    if khz.is_empty() {
        return cpuinfo_mhz(&std::fs::read_to_string(CPUINFO).ok()?);
    }
    Some(khz.iter().sum::<f64>() / khz.len() as f64 / 1000.0)
}

fn read_num(path: &Path) -> Option<f64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Seconds since boot.
pub fn uptime() -> Option<f64> {
    let text = std::fs::read_to_string(UPTIME).ok()?;
    text.split_whitespace().next()?.parse().ok()
}

/// `800 MHz`, `2.4 GHz`.
pub fn clock_label(mhz: f64) -> String {
    crate::units::mhz(mhz)
}

/// `up 12m`, `up 5h 12m`, `up 3d 4h`.
pub fn uptime_label(secs: f64) -> String {
    format!("up {}", crate::units::duration(secs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_lose_the_vendor_noise() {
        let cases = [
            ("Intel(R) Core(TM) Ultra X9 388H", "Core Ultra X9 388H"),
            ("Intel(R) Core(TM) i7-8550U CPU @ 1.80GHz", "Core i7-8550U"),
            (
                "11th Gen Intel(R) Core(TM) i7-1165G7 @ 2.80GHz",
                "11th Gen Core i7-1165G7",
            ),
            (
                "Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz",
                "Xeon E5-2680 v4",
            ),
            ("AMD Ryzen 9 7950X 16-Core Processor", "Ryzen 9 7950X"),
            (
                "AMD Ryzen 7 PRO 7840U w/ Radeon 780M Graphics",
                "Ryzen 7 PRO 7840U",
            ),
            ("AMD Ryzen 5 5600G with Radeon Graphics", "Ryzen 5 5600G"),
            ("  Cortex-A72  ", "Cortex-A72"),
        ];
        for (long, short) in cases {
            assert_eq!(shorten_model(long), short);
        }
    }

    #[test]
    fn model_and_clock_from_cpuinfo() {
        let text = "processor\t: 0\nvendor_id\t: GenuineIntel\n\
                    model name\t: Intel(R) Core(TM) Ultra X9 388H\ncpu MHz\t\t: 1000.000\n\n\
                    processor\t: 1\nmodel name\t: Intel(R) Core(TM) Ultra X9 388H\n\
                    cpu MHz\t\t: 3000.000\n";
        assert_eq!(model_in(text).as_deref(), Some("Core Ultra X9 388H"));
        assert_eq!(cpuinfo_mhz(text), Some(2000.0));
        assert_eq!(model_in("processor\t: 0\nmodel name\t: CPU\n"), None);
        assert_eq!(cpuinfo_mhz("processor\t: 0\n"), None);
    }

    #[test]
    fn uptime_is_short() {
        assert_eq!(uptime_label(42.0), "up 0m");
        assert_eq!(uptime_label(12.0 * 60.0 + 5.0), "up 12m");
        assert_eq!(uptime_label(5.0 * 3600.0 + 12.0 * 60.0), "up 5h 12m");
        assert_eq!(uptime_label(3600.0), "up 1h 0m");
        assert_eq!(
            uptime_label(3.0 * 86400.0 + 4.0 * 3600.0 + 59.0 * 60.0),
            "up 3d 4h"
        );
        assert_eq!(uptime_label(86400.0), "up 1d 0h");
    }

    #[test]
    fn clock_labels() {
        assert_eq!(clock_label(800.0), "800 MHz");
        assert_eq!(clock_label(1088.062), "1.1 GHz");
        assert_eq!(clock_label(4950.0), "5.0 GHz");
    }

    #[test]
    fn this_machine_reads() {
        // Either may be missing (a container, a CPU without cpufreq); what reads is sane.
        assert!(uptime().is_none_or(|s| s > 0.0));
        assert!(clock_mhz().is_none_or(|m| m > 0.0));
    }
}
