//! The top consumer while a box is busy, from `/proc/<pid>/stat`, summed by command name (so
//! parallel `rustc`s or a browser's content processes count as one): CPU time between two
//! scans as % of one core like top (the cpu box), or resident memory (the mem box).

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

pub const PROC: &str = "/proc";
/// The least time between scans.
pub const SCAN_EVERY: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub comm: String,
    /// utime + stime, jiffies.
    pub ticks: u64,
    /// Start time, jiffies after boot; tells a reused pid from the old process.
    pub start: u64,
    /// Resident set, pages.
    pub rss: u64,
}

/// Bytes per page for `Entry::rss`, as the kernel reports it (4 KiB on x86-64, up to
/// 64 KiB on arm64).
pub fn page() -> u64 {
    static PAGE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *PAGE.get_or_init(|| {
        // SAFETY: sysconf takes no pointers and only reads a constant of the system.
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        u64::try_from(size).ok().filter(|&s| s > 0).unwrap_or(4096)
    })
}

/// One `/proc/<pid>/stat` line. The command can hold spaces and parentheses, so the
/// fields are counted from the last `)`.
pub fn parse_stat(text: &str) -> Option<Entry> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?.to_string();
    let rest: Vec<&str> = text.get(close + 1..)?.split_ascii_whitespace().collect();
    let num = |i: usize| rest.get(i).and_then(|w| w.parse::<u64>().ok());
    Some(Entry {
        comm,
        ticks: num(11)? + num(12)?,
        start: num(19)?,
        rss: num(21).unwrap_or(0),
    })
}

pub fn scan(proc: &Path) -> HashMap<u32, Entry> {
    let Ok(dir) = std::fs::read_dir(proc) else {
        return HashMap::new();
    };
    dir.flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            let text = std::fs::read_to_string(e.path().join("stat")).ok()?;
            Some((pid, parse_stat(&text)?))
        })
        .collect()
}

/// The `n` names using the most CPU between two scans, most first, each in % of one core.
/// `jiffies_per_core`: the time that passed, from `/proc/stat`'s total divided by the
/// number of cores.
pub fn top_n(
    prev: &HashMap<u32, Entry>,
    cur: &HashMap<u32, Entry>,
    jiffies_per_core: f64,
    n: usize,
) -> Vec<(String, f64)> {
    if jiffies_per_core <= 0.0 {
        return Vec::new();
    }
    let mut by_name: HashMap<&str, u64> = HashMap::new();
    for (pid, e) in cur {
        let before = match prev.get(pid) {
            Some(p) if p.start == e.start => p.ticks,
            _ => continue,
        };
        *by_name.entry(&e.comm).or_default() += e.ticks.saturating_sub(before);
    }
    let mut all: Vec<(&str, u64)> = by_name.into_iter().filter(|&(_, t)| t > 0).collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    all.into_iter()
        .take(n)
        .map(|(name, t)| (name.to_string(), t as f64 / jiffies_per_core * 100.0))
        .collect()
}

/// The `n` names holding the most resident memory (summed over their processes), most
/// first, in bytes.
pub fn top_rss_n(cur: &HashMap<u32, Entry>, n: usize) -> Vec<(String, u64)> {
    let mut by_name: HashMap<&str, u64> = HashMap::new();
    for e in cur.values() {
        *by_name.entry(&e.comm).or_default() += e.rss * page();
    }
    let mut all: Vec<(&str, u64)> = by_name.into_iter().filter(|&(_, b)| b > 0).collect();
    all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    all.into_iter()
        .take(n)
        .map(|(name, b)| (name.to_string(), b))
        .collect()
}

/// The name holding the most resident memory, in bytes.
pub fn top_rss(cur: &HashMap<u32, Entry>) -> Option<(String, u64)> {
    let mut by_name: HashMap<&str, u64> = HashMap::new();
    for e in cur.values() {
        *by_name.entry(&e.comm).or_default() += e.rss * page();
    }
    let (name, bytes) = by_name
        .into_iter()
        .filter(|&(_, b)| b > 0)
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))?;
    Some((name.to_string(), bytes))
}

/// Scans only while asked to (the CPU is busy), at most once per `SCAN_EVERY`.
#[derive(Debug, Default)]
pub struct TopTracker {
    prev: Option<(Instant, HashMap<u32, Entry>, u64)>,
    pub current: Option<(String, f64)>,
    /// The top `keep` names, most first (`current` is the first).
    pub list: Vec<(String, f64)>,
    /// How many names `list` keeps; 0 is 1.
    pub keep: usize,
}

impl TopTracker {
    /// `total_jiffies`: `/proc/stat`'s all-CPU total now; `cores`: how many.
    pub fn update(&mut self, now: Instant, total_jiffies: u64, cores: usize) {
        if self
            .prev
            .as_ref()
            .is_some_and(|(t, _, _)| now < *t + SCAN_EVERY)
        {
            return;
        }
        let cur = scan(Path::new(PROC));
        self.step(now, cur, total_jiffies, cores);
    }

    pub fn step(&mut self, now: Instant, cur: HashMap<u32, Entry>, total: u64, cores: usize) {
        if let Some((_, prev, prev_total)) = &self.prev {
            let per_core = total.saturating_sub(*prev_total) as f64 / cores.max(1) as f64;
            self.list = top_n(prev, &cur, per_core, self.keep.max(1));
            self.current = self.list.first().cloned();
        }
        self.prev = Some((now, cur, total));
    }

    pub fn stop(&mut self) {
        self.prev = None;
        self.current = None;
        self.list.clear();
    }
}

/// `rustc 380%`.
pub fn label(name: &str, pct: f64) -> String {
    format!("{name} {pct:.0}%")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pid: u32, comm: &str, utime: u64, stime: u64, start: u64) -> String {
        format!(
            "{pid} ({comm}) R 1 2 3 0 -1 4194304 100 0 0 0 {utime} {stime} 0 0 20 0 1 0 {start} 1000 50"
        )
    }

    fn table(rows: &[(u32, &str, u64, u64)]) -> HashMap<u32, Entry> {
        rows.iter()
            .map(|&(pid, comm, ticks, start)| {
                (pid, parse_stat(&line(pid, comm, ticks, 0, start)).unwrap())
            })
            .collect()
    }

    #[test]
    fn parses_odd_command_names() {
        let e = parse_stat(&line(42, "Web Content (x)", 120, 30, 777)).unwrap();
        assert_eq!(
            e,
            Entry {
                comm: "Web Content (x)".into(),
                ticks: 150,
                start: 777,
                rss: 50,
            }
        );
        assert!(parse_stat("42 (short) R 1").is_none());
    }

    #[test]
    fn top_sums_by_name_and_skips_reused_pids() {
        let prev = table(&[
            (1, "rustc", 100, 5),
            (2, "rustc", 100, 5),
            (3, "firefox", 0, 5),
            (4, "old", 0, 5),
        ]);
        let cur = table(&[
            (1, "rustc", 250, 5),
            (2, "rustc", 250, 5),
            (3, "firefox", 200, 5),
            (4, "new", 900, 9),
        ]);
        // 100 jiffies per core passed: rustc used 300 = 3 cores.
        assert_eq!(top_n(&prev, &cur, 100.0, 1), [("rustc".to_string(), 300.0)]);
        assert!(top_n(&prev, &prev, 100.0, 5).is_empty(), "idle: nobody");
        assert!(top_n(&prev, &cur, 0.0, 5).is_empty());
    }

    #[test]
    fn tracker_needs_two_scans_and_forgets_on_stop() {
        let t0 = Instant::now();
        let mut t = TopTracker::default();
        t.step(t0, table(&[(1, "make", 0, 1)]), 1000, 4);
        assert_eq!(t.current, None);
        t.step(t0 + SCAN_EVERY, table(&[(1, "make", 50, 1)]), 1400, 4);
        assert_eq!(t.current, Some(("make".into(), 50.0)));
        assert_eq!(label("make", 50.0), "make 50%");
        t.stop();
        assert_eq!(t.current, None);
        t.update(t0, 0, 4);
        t.update(t0, 0, 4);
        assert!(
            t.current.is_none(),
            "the second call within a second doesn't scan"
        );
    }

    #[test]
    fn top_rss_sums_by_name() {
        let mut t = table(&[
            (1, "firefox", 0, 1),
            (2, "firefox", 0, 1),
            (3, "kitty", 0, 1),
        ]);
        t.get_mut(&3).unwrap().rss = 90;
        assert_eq!(top_rss(&t), Some(("firefox".into(), 100 * page())));
        assert_eq!(top_rss(&HashMap::new()), None);
    }

    #[test]
    fn this_machine_scans() {
        // Only where there is a /proc to scan (not in every build sandbox).
        if Path::new(PROC).join("self/stat").exists() {
            let me = std::process::id();
            assert!(scan(Path::new(PROC)).contains_key(&me));
        }
        assert!(page() >= 4096 && page().is_power_of_two());
    }
}
