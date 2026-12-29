//! `/proc/meminfo`: used memory as `free` counts it (total − available), buff/cache and
//! swap.

use std::time::Instant;

use crate::sample::Sampler;

pub const PATH: &str = "/proc/meminfo";

/// Bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mem {
    pub total: u64,
    pub available: u64,
    /// Not used for anything, MemFree.
    pub free: u64,
    /// Buffers + Cached + SReclaimable, `free`'s buff/cache.
    pub cache: u64,
    pub swap_total: u64,
    pub swap_free: u64,
}

impl Mem {
    pub fn parse(text: &str) -> Option<Mem> {
        let mut m = Mem::default();
        let mut free = None;
        let mut available = None;
        for line in text.lines() {
            let Some((key, rest)) = line.split_once(':') else {
                continue;
            };
            let mut words = rest.split_whitespace();
            let Some(n) = words.next().and_then(|w| w.parse::<u64>().ok()) else {
                continue;
            };
            let bytes = match words.next() {
                Some("kB") => n * 1024,
                _ => n,
            };
            match key {
                "MemTotal" => m.total = bytes,
                "MemFree" => free = Some(bytes),
                "MemAvailable" => available = Some(bytes),
                "Buffers" | "Cached" | "SReclaimable" => m.cache += bytes,
                "SwapTotal" => m.swap_total = bytes,
                "SwapFree" => m.swap_free = bytes,
                _ => {}
            }
        }
        if m.total == 0 {
            return None;
        }
        // Kernels before 3.14 have no MemAvailable: free + cache is the old estimate.
        m.available = available.or(free.map(|f| f + m.cache))?.min(m.total);
        m.free = free.unwrap_or(0).min(m.total);
        m.swap_free = m.swap_free.min(m.swap_total);
        Some(m)
    }

    pub fn read() -> Option<Mem> {
        Mem::parse(&std::fs::read_to_string(PATH).ok()?)
    }

    /// Available but not free: the cache the kernel can hand back.
    pub fn reclaimable(&self) -> u64 {
        self.available.saturating_sub(self.free)
    }

    pub fn used(&self) -> u64 {
        self.total - self.available
    }

    /// Used, 0-1.
    pub fn used_frac(&self) -> f64 {
        self.used() as f64 / self.total.max(1) as f64
    }

    pub fn cache_frac(&self) -> f64 {
        (self.cache as f64 / self.total.max(1) as f64).min(1.0)
    }

    pub fn swap_used(&self) -> u64 {
        self.swap_total - self.swap_free
    }

    /// Swap used, 0-1 of the swap there is (0 without swap).
    pub fn swap_frac(&self) -> f64 {
        if self.swap_total == 0 {
            0.0
        } else {
            self.swap_used() as f64 / self.swap_total as f64
        }
    }
}

/// zram swap, summed over the devices, bytes: what is stored and the
/// RAM it takes compressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Zram {
    pub stored: u64,
    pub ram: u64,
}

impl Zram {
    /// `mm_stat`'s fields: orig_data_size compr_data_size mem_used_total …
    pub fn parse_mm_stat(text: &str) -> Option<Zram> {
        let mut w = text.split_whitespace().map(|n| n.parse::<u64>().ok());
        let stored = w.next()??;
        w.next()?;
        let ram = w.next()??;
        Some(Zram { stored, ram })
    }

    /// Every `/sys/block/zram*`; `None` without zram.
    pub fn read() -> Option<Zram> {
        let mut total: Option<Zram> = None;
        for e in std::fs::read_dir("/sys/block").ok()?.flatten() {
            if !e.file_name().to_string_lossy().starts_with("zram") {
                continue;
            }
            let Some(z) = std::fs::read_to_string(e.path().join("mm_stat"))
                .ok()
                .and_then(|t| Zram::parse_mm_stat(&t))
            else {
                continue;
            };
            let t = total.get_or_insert_default();
            t.stored += z.stored;
            t.ram += z.ram;
        }
        total
    }

    /// Stored per byte of RAM, e.g. 3.5.
    pub fn ratio(&self) -> Option<f64> {
        (self.ram > 0).then_some(self.stored as f64 / self.ram as f64)
    }
}

/// Bytes read back from swap since boot: `pswpin` in `/proc/vmstat`, which counts pages.
pub fn parse_swapped_in(vmstat: &str) -> Option<u64> {
    let pages: u64 = vmstat
        .lines()
        .find_map(|l| l.strip_prefix("pswpin "))?
        .trim()
        .parse()
        .ok()?;
    Some(pages * crate::procs::page())
}

/// The rate of reading back from swap, bytes a second, between two readings.
#[derive(Debug, Default)]
pub struct SwapIn {
    last: Option<(u64, Instant)>,
}

impl SwapIn {
    /// `None` on the first reading, and when the counter went back.
    pub fn step(&mut self, bytes: u64, now: Instant) -> Option<f64> {
        let last = self.last.replace((bytes, now));
        let (before, at) = last?;
        let secs = now.saturating_duration_since(at).as_secs_f64();
        (secs > 0.0 && bytes >= before).then(|| (bytes - before) as f64 / secs)
    }

    pub fn read(&mut self, now: Instant) -> Option<f64> {
        let bytes = parse_swapped_in(&std::fs::read_to_string("/proc/vmstat").ok()?)?;
        self.step(bytes, now)
    }
}

/// `/proc/pressure/memory`'s `some avg10`: the % of the last 10 s in which a task waited
/// for memory. `None` on a kernel without pressure stall information.
pub fn parse_pressure(text: &str) -> Option<f64> {
    text.lines()
        .find_map(|l| l.strip_prefix("some "))?
        .split_whitespace()
        .find_map(|w| w.strip_prefix("avg10="))?
        .parse()
        .ok()
}

pub fn read_pressure() -> Option<f64> {
    parse_pressure(&std::fs::read_to_string("/proc/pressure/memory").ok()?)
}

#[derive(Debug, Default)]
pub struct MemSampler;

impl Sampler for MemSampler {
    type Sample = Mem;
    fn sample(&mut self) -> Option<Mem> {
        Mem::read()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "MemTotal:       32383420 kB
MemFree:         5207144 kB
MemAvailable:   12623748 kB
Buffers:              60 kB
Cached:          7357072 kB
SwapCached:          676 kB
SwapTotal:      32382972 kB
SwapFree:       26346692 kB
SReclaimable:    1500000 kB
HugePages_Total:       0
";

    #[test]
    fn parses_used_cache_and_swap() {
        let m = Mem::parse(SAMPLE).unwrap();
        assert_eq!(m.total, 32_383_420 * 1024);
        assert_eq!(m.used(), (32_383_420 - 12_623_748) * 1024);
        assert!((m.used_frac() - 0.6102).abs() < 1e-3, "{}", m.used_frac());
        assert_eq!(m.cache, (60 + 7_357_072 + 1_500_000) * 1024);
        assert_eq!(m.swap_used(), (32_382_972 - 26_346_692) * 1024);
        assert!((m.swap_frac() - 0.1864).abs() < 1e-3);
    }

    #[test]
    fn missing_fields() {
        assert_eq!(Mem::parse(""), None);
        assert_eq!(Mem::parse("MemFree: 10 kB\n"), None, "no total");
        let m = Mem::parse("MemTotal: 100 kB\nMemFree: 40 kB\nCached: 10 kB\n").unwrap();
        assert_eq!(m.available, 50 * 1024, "old kernels: free + cache");
        assert_eq!((m.swap_frac(), m.swap_used()), (0.0, 0), "no swap");
        let m = Mem::parse("MemTotal: 100 kB\nMemAvailable: 400 kB\n").unwrap();
        assert_eq!(m.used(), 0, "available clamped to the total");
    }

    #[test]
    fn zram_stored_and_ram() {
        let z = Zram::parse_mm_stat(
            "13304897536 3756484033 3866869760        0 4085157888   549554    61520   548229   562325\n",
        )
        .unwrap();
        assert_eq!((z.stored, z.ram), (13_304_897_536, 3_866_869_760));
        assert!((z.ratio().unwrap() - 3.44).abs() < 0.01);
        assert_eq!(Zram::parse_mm_stat("1 2"), None);
        assert_eq!(Zram::default().ratio(), None);
    }

    #[test]
    fn swap_in_rate_and_pressure() {
        let page = crate::procs::page();
        assert_eq!(
            parse_swapped_in("pswpout 9\npswpin 250\npgfault 1\n"),
            Some(250 * page)
        );
        assert_eq!(parse_swapped_in("pgfault 1\n"), None);
        let t0 = Instant::now();
        let mut s = SwapIn::default();
        assert_eq!(s.step(1000, t0), None, "the first reading");
        let later = t0 + std::time::Duration::from_millis(500);
        assert_eq!(s.step(3000, later), Some(4000.0));
        assert_eq!(s.step(10, later + std::time::Duration::from_secs(1)), None);
        let text = "some avg10=12.50 avg60=3.00 avg300=1.00 total=1708\n\
                    full avg10=4.00 avg60=0.00 avg300=0.00 total=1593\n";
        assert_eq!(parse_pressure(text), Some(12.5));
        assert_eq!(parse_pressure(""), None);
    }

    #[test]
    fn this_machine_reads() {
        if let Some(m) = Mem::read() {
            assert!(m.total > 0 && m.used() <= m.total);
        }
    }
}
