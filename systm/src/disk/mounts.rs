//! Mounted filesystems and their space (`/proc/self/mounts`, statvfs), bytes read and
//! written by the physical disks and by each filesystem's device (`/proc/diskstats`), and
//! the disks' temperatures (`/sys/block/<disk>/device/hwmon*/temp1_input`: NVMe drives,
//! and SATA drives with the drivetemp module).

use std::collections::HashMap;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::sample::Sampler;

pub const MOUNTS: &str = "/proc/self/mounts";
pub const DISKSTATS: &str = "/proc/diskstats";
pub const SYS_BLOCK: &str = "/sys/block";

/// Bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mount {
    /// `root` for `/`, else the mount point's last part (`boot`, `home`).
    pub name: String,
    pub path: String,
    /// The kernel's name for its device (`nvme0n1p2`, `dm-0`), as in diskstats.
    pub dev: String,
    pub total: u64,
    pub used: u64,
}

impl Mount {
    pub fn used_frac(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.used as f64 / self.total as f64
        }
    }
}

/// Real filesystems: one per device (btrfs subvolumes and bind mounts share theirs; the
/// shortest mount point names it), `/` first, then by path.
pub fn parse_mounts(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let mut f = line.split_whitespace();
        let (Some(dev), Some(path)) = (f.next(), f.next()) else {
            continue;
        };
        if !dev.starts_with("/dev/") || dev.starts_with("/dev/loop") {
            continue;
        }
        let path = unescape(path);
        match out.iter_mut().find(|(d, _)| d == dev) {
            Some((_, p)) if path.len() < p.len() => *p = path,
            Some(_) => {}
            None => out.push((dev.to_string(), path)),
        }
    }
    out.sort_by(|a, b| (a.1 != "/", &a.1).cmp(&(b.1 != "/", &b.1)));
    out
}

/// Mount points escape spaces and such as `\040` (octal).
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 3 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 4], 8)
        {
            out.push(v);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn name(path: &str) -> String {
    match path.rsplit('/').next() {
        Some("") | None => "root".to_string(),
        Some(last) => last.to_string(),
    }
}

/// Total and used bytes (used as df counts it: total − free).
pub fn space(path: &str) -> Option<(u64, u64)> {
    let c = CString::new(path).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid C string and `st` a writable statvfs.
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let size = st.f_frsize as u64;
    let total = st.f_blocks as u64 * size;
    let free = st.f_bfree as u64 * size;
    Some((total, total.saturating_sub(free)))
}

pub fn read_mounts() -> Vec<Mount> {
    let text = std::fs::read_to_string(MOUNTS).unwrap_or_default();
    parse_mounts(&text)
        .into_iter()
        .filter_map(|(dev, path)| {
            let (total, used) = space(&path)?;
            (total > 0).then(|| Mount {
                name: name(&path),
                path,
                dev: kernel_name(&dev),
                total,
                used,
            })
        })
        .collect()
}

/// `/dev/nvme0n1p2` → `nvme0n1p2`; `/dev/mapper/root` (a link) → `dm-0`.
fn kernel_name(dev: &str) -> String {
    let real = std::fs::canonicalize(dev).unwrap_or_else(|_| PathBuf::from(dev));
    real.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Bytes read and written so far by every device in diskstats, by name.
pub fn parse_devices(text: &str) -> HashMap<String, (u64, u64)> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let sectors = |i: usize| Some(f.get(i)?.parse::<u64>().ok()? * 512);
            Some((f.get(2)?.to_string(), (sectors(5)?, sectors(9)?)))
        })
        .collect()
}

/// The temperature sensor of `disk` under `sys_block`, if its device has a hwmon.
pub fn temp_sensor(sys_block: &Path, disk: &str) -> Option<PathBuf> {
    std::fs::read_dir(sys_block.join(disk).join("device"))
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("hwmon"))
        .map(|e| e.path().join("temp1_input"))
        .find(|p| p.exists())
}

fn read_temp(sensor: &Path) -> Option<f64> {
    let milli: f64 = std::fs::read_to_string(sensor).ok()?.trim().parse().ok()?;
    Some(milli / 1000.0)
}

/// Bytes read and written so far by the whole disks in `disks` (partitions, loop, zram and
/// device-mapper devices would count the same bytes twice).
pub fn parse_diskstats(text: &str, disks: &[String]) -> (u64, u64) {
    let (mut read, mut written) = (0, 0);
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 10 || !disks.iter().any(|d| d == f[2]) {
            continue;
        }
        let sectors = |i: usize| f[i].parse::<u64>().unwrap_or(0) * 512;
        read += sectors(5);
        written += sectors(9);
    }
    (read, written)
}

/// The physical disks under `/sys/block`.
pub fn disks(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            !["loop", "ram", "zram", "dm-", "md", "sr", "fd"]
                .iter()
                .any(|p| n.starts_with(p))
        })
        .collect();
    out.sort();
    out
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub mounts: Vec<Mount>,
    /// Bytes a second since the last sample; `None` on the first.
    pub read: Option<f64>,
    pub write: Option<f64>,
    /// More detail: read and write bytes a second per device (disks and partitions), and
    /// each physical disk's temperature where it has a sensor, °C.
    pub devices: HashMap<String, (f64, f64)>,
    pub temps: Vec<(String, f64)>,
}

impl Reading {
    /// The hottest disk, °C.
    pub fn hottest(&self) -> Option<f64> {
        self.temps.iter().map(|t| t.1).reduce(f64::max)
    }
}

#[derive(Default)]
pub struct DiskSampler {
    pub disks: Vec<String>,
    last: Option<(Instant, u64, u64)>,
    /// Read what more detail shows.
    pub more: bool,
    last_devices: Option<HashMap<String, (u64, u64)>>,
    sensors: Vec<(String, PathBuf)>,
}

impl DiskSampler {
    pub fn new() -> DiskSampler {
        let sys = Path::new(SYS_BLOCK);
        let disks = disks(sys);
        let sensors = disks
            .iter()
            .filter_map(|d| Some((d.clone(), temp_sensor(sys, d)?)))
            .collect();
        DiskSampler {
            disks,
            sensors,
            ..DiskSampler::default()
        }
    }
}

/// Rates from two readings of byte counters `secs` apart; a counter that went backwards
/// (a disk removed) counts as 0.
fn per_second(prev: (u64, u64), cur: (u64, u64), secs: f64) -> (f64, f64) {
    (
        cur.0.saturating_sub(prev.0) as f64 / secs,
        cur.1.saturating_sub(prev.1) as f64 / secs,
    )
}

impl Sampler for DiskSampler {
    type Sample = Reading;

    fn sample(&mut self) -> Option<Reading> {
        let now = Instant::now();
        let text = std::fs::read_to_string(DISKSTATS).unwrap_or_default();
        let (r, w) = parse_diskstats(&text, &self.disks);
        let secs = self
            .last
            .map(|(at, ..)| now.duration_since(at).as_secs_f64().max(1e-3));
        let rates = self
            .last
            .zip(secs)
            .map(|((_, r0, w0), secs)| per_second((r0, w0), (r, w), secs));
        self.last = Some((now, r, w));
        let mut reading = Reading {
            mounts: read_mounts(),
            read: rates.map(|r| r.0),
            write: rates.map(|r| r.1),
            ..Reading::default()
        };
        if self.more {
            let cur = parse_devices(&text);
            if let (Some(prev), Some(secs)) = (&self.last_devices, secs) {
                reading.devices = cur
                    .iter()
                    .filter_map(|(n, c)| Some((n.clone(), per_second(*prev.get(n)?, *c, secs))))
                    .collect();
            }
            self.last_devices = Some(cur);
            reading.temps = self
                .sensors
                .iter()
                .filter_map(|(d, p)| Some((d.clone(), read_temp(p)?)))
                .collect();
        } else {
            self.last_devices = None;
        }
        Some(reading)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_filesystem_per_device_root_first() {
        let text = "\
/dev/nvme0n1p2 /home btrfs rw 0 0
proc /proc proc rw 0 0
/dev/nvme0n1p2 / btrfs rw 0 0
/dev/nvme0n1p2 /var/log btrfs rw 0 0
/dev/nvme0n1p1 /boot vfat rw 0 0
/dev/loop0 /snap/x squashfs ro 0 0
/dev/sda1 /mnt/my\\040disk ext4 rw 0 0
";
        let m = parse_mounts(text);
        let paths: Vec<_> = m.iter().map(|(_, p)| p.as_str()).collect();
        assert_eq!(paths, ["/", "/boot", "/mnt/my disk"]);
        assert_eq!(
            (name("/"), name("/boot"), name("/mnt/my disk")),
            ("root".into(), "boot".into(), "my disk".into())
        );
    }

    #[test]
    fn diskstats_counts_whole_disks_only() {
        let text = "\
 259       0 nvme0n1 100 0 2000 0 50 0 4000 0 0 0 0
 259       1 nvme0n1p1 10 0 200 0 5 0 400 0 0 0 0
   7       0 loop0 1 0 999 0 0 0 0 0 0 0 0
";
        let disks = vec!["nvme0n1".to_string()];
        assert_eq!(parse_diskstats(text, &disks), (2000 * 512, 4000 * 512));
    }

    #[test]
    fn devices_by_name_partitions_too() {
        let text = "\
 259       0 nvme0n1 100 0 2000 0 50 0 4000 0 0 0 0
 259       1 nvme0n1p1 10 0 200 0 5 0 400 0 0 0 0
 253       0 dm-0 1 0 8 0 0 0 16 0 0 0 0
   1       0 short 1 2
";
        let d = parse_devices(text);
        assert_eq!(d["nvme0n1p1"], (200 * 512, 400 * 512));
        assert_eq!(d["dm-0"], (8 * 512, 16 * 512));
        assert!(!d.contains_key("short"));
        assert_eq!(per_second((100, 50), (300, 40), 2.0), (100.0, 0.0));
    }

    #[test]
    fn disk_temperature_from_its_hwmon() {
        let dir = std::env::temp_dir().join(format!("systm-block-{}", std::process::id()));
        let hwmon = dir.join("nvme0n1/device/hwmon4");
        std::fs::create_dir_all(&hwmon).unwrap();
        std::fs::create_dir_all(dir.join("sda/device")).unwrap();
        std::fs::write(hwmon.join("temp1_input"), "34850\n").unwrap();
        let sensor = temp_sensor(&dir, "nvme0n1").unwrap();
        assert_eq!(read_temp(&sensor), Some(34.85));
        assert_eq!(temp_sensor(&dir, "sda"), None);
        assert_eq!(temp_sensor(&dir, "sdz"), None);
        let r = Reading {
            temps: vec![("a".into(), 40.0), ("b".into(), 52.5)],
            ..Reading::default()
        };
        assert_eq!(r.hottest(), Some(52.5));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn root_has_space() {
        let (total, used) = space("/").unwrap();
        assert!(total > 0 && used <= total);
    }
}
