//! The GPU in `/sys/class/drm/card*`: its driver, PCI address and name, and what sysfs
//! gives without root.
//!
//! - xe (Intel Arc, Lunar/Panther Lake): `device/tile0/gt*/freq0/act_freq` and `rp0_freq`
//!   (the render GT, `gtidle/name` `gt0-rc`; the other GT is media). No hwmon on the
//!   integrated parts, and RAPL energy is root-only, so no power or temperature there.
//! - i915: `gt_act_freq_mhz`, `gt_RP0_freq_mhz` on the card.
//! - xe also says why the clock is held down: `freq0/throttle/reason_*` (1 while that limit
//!   applies: `pl1`, `thermal`, `prochot` …).
//! - amdgpu: `device/gpu_busy_percent` (busy without fdinfo), `pp_dpm_sclk` (the starred
//!   line is the current clock), `mem_info_vram_used`/`_total` (bytes).
//! - any driver: `device/hwmon/hwmon*/` `temp1_input`, `energy1_input` (µJ, xe on discrete
//!   cards), `power1_average`/`power1_input` (µW), the limit `power1_cap` or `power1_max`
//!   (µW).
//! - nvidia's proprietary driver has none of this (it needs NVML); the box says so
//!   (`Card::supported`).

use std::path::{Path, PathBuf};

pub const DRM: &str = "/sys/class/drm";
pub const PCI_IDS: &[&str] = &["/usr/share/hwdata/pci.ids", "/usr/share/misc/pci.ids"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// `/sys/class/drm/card1`.
    pub path: PathBuf,
    pub driver: String,
    /// `0000:00:02.0`, as in fdinfo's `drm-pdev`.
    pub pdev: String,
    /// `8086:B082`.
    pub pci_id: Option<String>,
}

const KNOWN: &[&str] = &["xe", "i915", "amdgpu"];

impl Card {
    /// Whether this card's driver is one systm reads.
    pub fn supported(&self) -> bool {
        KNOWN.contains(&self.driver.as_str())
    }
}

/// The first card with a driver systm reads (xe, i915, amdgpu), else the first card.
pub fn find(drm: &Path) -> Option<Card> {
    let mut cards: Vec<Card> = std::fs::read_dir(drm)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let n = name.strip_prefix("card")?;
            if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Card::at(&e.path())
        })
        .collect();
    cards.sort_by_key(|c| (!KNOWN.contains(&c.driver.as_str()), c.path.clone()));
    cards.into_iter().next()
}

fn base_name(link: &Path) -> Option<String> {
    Some(
        std::fs::read_link(link)
            .ok()?
            .file_name()?
            .to_str()?
            .to_string(),
    )
}

impl Card {
    pub fn at(path: &Path) -> Option<Card> {
        let dev = path.join("device");
        let uevent = std::fs::read_to_string(dev.join("uevent")).unwrap_or_default();
        let pci_id = uevent
            .lines()
            .find_map(|l| l.strip_prefix("PCI_ID="))
            .map(str::to_string);
        Some(Card {
            path: path.to_path_buf(),
            driver: base_name(&dev.join("driver"))?,
            pdev: base_name(&dev).unwrap_or_default(),
            pci_id,
        })
    }

    fn dev(&self) -> PathBuf {
        self.path.join("device")
    }

    /// The render GT's frequency directory (xe).
    fn xe_freq_dir(&self) -> Option<PathBuf> {
        let tile = self.dev().join("tile0");
        let mut gts: Vec<PathBuf> = std::fs::read_dir(&tile)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("freq0").is_dir())
            .collect();
        gts.sort();
        let render = gts
            .iter()
            .find(|gt| read(&gt.join("gtidle/name")).is_some_and(|n| n.trim().ends_with("-rc")));
        Some(render.or(gts.first())?.join("freq0"))
    }

    /// The actual and the highest frequency, MHz.
    pub fn freq(&self) -> Option<(f64, f64)> {
        match self.driver.as_str() {
            "xe" => {
                let dir = self.xe_freq_dir()?;
                Some((num(&dir.join("act_freq"))?, num(&dir.join("rp0_freq"))?))
            }
            "i915" => Some((
                num(&self.path.join("gt_act_freq_mhz"))?,
                num(&self.path.join("gt_RP0_freq_mhz"))?,
            )),
            "amdgpu" => parse_dpm(&read(&self.dev().join("pp_dpm_sclk"))?),
            _ => None,
        }
    }

    /// amdgpu's VRAM in use and its size, bytes.
    pub fn vram(&self) -> Option<(u64, u64)> {
        if self.driver != "amdgpu" {
            return None;
        }
        let dev = self.dev();
        let used = num(&dev.join("mem_info_vram_used"))?;
        let total = num(&dev.join("mem_info_vram_total"))?;
        (total > 0.0).then_some((used as u64, total as u64))
    }

    /// The limits holding the clock down now (xe), e.g. `["pl1"]`; empty when none or not
    /// known.
    pub fn throttle(&self) -> Vec<String> {
        if self.driver != "xe" {
            return Vec::new();
        }
        self.xe_freq_dir()
            .map(|dir| throttle_reasons(&dir.join("throttle")))
            .unwrap_or_default()
    }

    /// amdgpu's own busy %, 0-1.
    pub fn busy_percent(&self) -> Option<f64> {
        (self.driver == "amdgpu")
            .then(|| num(&self.dev().join("gpu_busy_percent")))
            .flatten()
            .map(|p| (p / 100.0).clamp(0.0, 1.0))
    }

    pub fn hwmon(&self) -> Option<PathBuf> {
        std::fs::read_dir(self.dev().join("hwmon"))
            .ok()?
            .flatten()
            .map(|e| e.path())
            .next()
    }

    /// The name from pci.ids: the bracketed marketing name when there is one
    /// (`Panther Lake [Arc B390]` → `Arc B390`).
    pub fn model(&self) -> Option<String> {
        let id = self.pci_id.as_ref()?.to_lowercase();
        let (vendor, device) = id.split_once(':')?;
        let text = PCI_IDS
            .iter()
            .find_map(|p| std::fs::read_to_string(p).ok())?;
        pci_name(&text, vendor, device)
    }
}

/// What the card's hwmon has: temperature °C, and power from an energy counter or a power
/// reading.
#[derive(Debug, Default)]
pub struct Hwmon {
    dir: Option<PathBuf>,
    energy: Option<(u64, std::time::Instant)>,
}

impl Hwmon {
    pub fn new(dir: Option<PathBuf>) -> Hwmon {
        Hwmon { dir, energy: None }
    }

    pub fn temp(&self) -> Option<f64> {
        Some(num(&self.dir.as_ref()?.join("temp1_input"))? / 1000.0)
    }

    pub fn has_power(&self) -> bool {
        self.dir.as_ref().is_some_and(|d| {
            ["energy1_input", "power1_average", "power1_input"]
                .iter()
                .any(|f| d.join(f).exists())
        })
    }

    /// The power limit, W.
    pub fn power_limit(&self) -> Option<f64> {
        let dir = self.dir.as_ref()?;
        ["power1_cap", "power1_max"]
            .iter()
            .find_map(|f| num(&dir.join(f)))
            .filter(|uw| *uw > 0.0)
            .map(|uw| uw / 1e6)
    }

    /// Watts: from the energy counter between calls, or the power reading.
    pub fn watts(&mut self, now: std::time::Instant) -> Option<f64> {
        let dir = self.dir.as_ref()?;
        if let Some(uj) = num(&dir.join("energy1_input")) {
            let uj = uj as u64;
            let prev = self.energy.replace((uj, now));
            let (before, at) = prev?;
            let secs = now.duration_since(at).as_secs_f64();
            return (secs > 0.0 && uj >= before).then(|| (uj - before) as f64 / 1e6 / secs);
        }
        ["power1_average", "power1_input"]
            .iter()
            .find_map(|f| num(&dir.join(f)))
            .map(|uw| uw / 1e6)
    }
}

fn read(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok()
}

fn num(p: &Path) -> Option<f64> {
    read(p)?.trim().parse().ok()
}

/// The `reason_<name>` files in xe's `throttle` directory that read 1, by name, sorted.
pub fn throttle_reasons(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let reason = name.strip_prefix("reason_")?.to_string();
            (num(&e.path())? > 0.0).then_some(reason)
        })
        .collect();
    out.sort();
    out
}

/// `pp_dpm_sclk`: `0: 500Mhz`, `1: 2100Mhz *`: the starred and the last.
pub fn parse_dpm(text: &str) -> Option<(f64, f64)> {
    let mhz = |l: &str| -> Option<f64> {
        let w = l.split_whitespace().nth(1)?;
        w.trim_end_matches(|c: char| c.is_ascii_alphabetic())
            .parse()
            .ok()
    };
    let cur = text
        .lines()
        .find(|l| l.trim_end().ends_with('*'))
        .and_then(mhz)?;
    let max = text.lines().filter_map(mhz).fold(0.0, f64::max);
    Some((cur, max))
}

/// The device's name in pci.ids under `vendor` (lowercase hex ids).
pub fn pci_name(text: &str, vendor: &str, device: &str) -> Option<String> {
    let mut in_vendor = false;
    for line in text.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !line.starts_with('\t') {
            in_vendor = line.starts_with(vendor) && line[vendor.len()..].starts_with(' ');
            continue;
        }
        if in_vendor
            && !line.starts_with("\t\t")
            && let Some(rest) = line[1..].strip_prefix(device)
        {
            let name = rest.trim();
            return Some(match (name.find('['), name.rfind(']')) {
                (Some(a), Some(b)) if b > a => name[a + 1..b].to_string(),
                _ => name.to_string(),
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pci_names() {
        let text = "# comment
8086  Intel Corporation
\t1234  Something Else
\tb082  Panther Lake [Arc B390]
\t\t1102 0010  MB0820 Integrated
1002  Advanced Micro Devices, Inc. [AMD/ATI]
\t744c  Navi 31 [Radeon RX 7900 XT/7900 XTX]
\tb082  Not this one
";
        assert_eq!(pci_name(text, "8086", "b082").as_deref(), Some("Arc B390"));
        assert_eq!(
            pci_name(text, "8086", "1234").as_deref(),
            Some("Something Else")
        );
        assert_eq!(
            pci_name(text, "1002", "744c").as_deref(),
            Some("Radeon RX 7900 XT/7900 XTX")
        );
        assert_eq!(pci_name(text, "10de", "b082"), None);
    }

    #[test]
    fn amd_dpm_levels() {
        assert_eq!(
            parse_dpm("0: 500Mhz\n1: 1800Mhz *\n2: 2500Mhz\n"),
            Some((1800.0, 2500.0))
        );
        assert_eq!(parse_dpm("0: 500Mhz\n"), None, "no current level");
    }

    #[test]
    fn missing_card_is_none() {
        assert_eq!(find(Path::new("/nonexistent")), None);
        let mut h = Hwmon::new(None);
        assert_eq!(
            (h.temp(), h.watts(std::time::Instant::now()), h.has_power()),
            (None, None, false)
        );
    }

    #[test]
    fn energy_counter_gives_watts() {
        let dir = std::env::temp_dir().join(format!("systm-hwmon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("energy1_input"), "1000000\n").unwrap();
        std::fs::write(dir.join("temp1_input"), "45000\n").unwrap();
        std::fs::write(dir.join("power1_max"), "35000000\n").unwrap();
        let mut h = Hwmon::new(Some(dir.clone()));
        let t0 = std::time::Instant::now();
        assert_eq!(h.watts(t0), None, "needs two readings");
        std::fs::write(dir.join("energy1_input"), "6000000\n").unwrap();
        assert_eq!(
            h.watts(t0 + std::time::Duration::from_millis(500)),
            Some(10.0)
        );
        assert_eq!(h.temp(), Some(45.0));
        assert!(h.has_power());
        assert_eq!(h.power_limit(), Some(35.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn throttle_reasons_that_apply() {
        let dir = std::env::temp_dir().join(format!("systm-throttle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (f, v) in [
            ("status", "1"),
            ("reason_pl1", "1\n"),
            ("reason_thermal", "0\n"),
            ("reason_prochot", "1\n"),
            ("reasons", "pl1 prochot\n"),
        ] {
            std::fs::write(dir.join(f), v).unwrap();
        }
        assert_eq!(throttle_reasons(&dir), ["pl1", "prochot"]);
        assert!(throttle_reasons(Path::new("/nonexistent")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn this_machine() {
        if let Some(c) = find(Path::new(DRM)) {
            assert!(!c.driver.is_empty());
            let _ = (
                c.freq(),
                c.model(),
                c.busy_percent(),
                c.vram(),
                c.throttle(),
            );
        }
    }
}
