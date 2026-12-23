//! GPU busy time per DRM client from `/proc/<pid>/fdinfo/<fd>` (the kernel's drm-usage-stats,
//! what nvtop and intel_gpu_top read), summed over clients per engine. Two counter kinds:
//!
//! - xe: `drm-cycles-<engine>` busy GPU cycles and `drm-total-cycles-<engine>` the GPU's
//!   timestamp, so a client's share is Δcycles / Δtotal-cycles;
//! - i915, amdgpu and most others: `drm-engine-<engine>: <ns> ns` busy time, so the share
//!   is Δns / Δwall-clock ns.
//!
//! `drm-engine-capacity-<engine>` (engine instances, 1 when missing) divides the sum.
//! Only the user's own processes are readable, which on a desktop is every GPU client
//! that matters (compositor, browser, games, video players).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counter {
    pub busy: u64,
    /// The GPU timestamp for cycle counters; `None` for ns counters (wall time is the base).
    pub total: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Client {
    pub id: u64,
    pub pdev: String,
    pub pid: u32,
    pub engines: BTreeMap<String, Counter>,
    pub capacity: BTreeMap<String, u32>,
    /// Bytes resident in any memory region (`drm-resident-<region>`), and of the buffers
    /// it shares with other clients (`drm-shared-<region>`).
    pub resident: u64,
    pub shared: u64,
}

/// One fdinfo file; `None` when it's not a DRM client with engine counters.
pub fn parse(text: &str, pid: u32) -> Option<Client> {
    let mut c = Client {
        pid,
        ..Client::default()
    };
    let mut is_drm = false;
    let mut id = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        let num = || {
            value
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok())
        };
        if key == "drm-driver" {
            is_drm = true;
        } else if key == "drm-client-id" {
            id = num();
        } else if key == "drm-pdev" {
            c.pdev = value.to_string();
        } else if key.starts_with("drm-resident-") {
            c.resident += size(value).unwrap_or(0);
        } else if key.starts_with("drm-shared-") {
            c.shared += size(value).unwrap_or(0);
        } else if let Some(e) = key.strip_prefix("drm-engine-capacity-") {
            if let Some(n) = num() {
                c.capacity.insert(e.to_string(), n.max(1) as u32);
            }
        } else if let Some(e) = key.strip_prefix("drm-engine-") {
            if let Some(ns) = num() {
                c.engines.insert(
                    e.to_string(),
                    Counter {
                        busy: ns,
                        total: None,
                    },
                );
            }
        } else if let Some(e) = key.strip_prefix("drm-total-cycles-") {
            if let Some(n) = num() {
                c.engines.entry(e.to_string()).or_default().total = Some(n);
            }
        } else if let Some(e) = key.strip_prefix("drm-cycles-")
            && let Some(n) = num()
        {
            c.engines.entry(e.to_string()).or_default().busy = n;
        }
    }
    c.id = id?;
    (is_drm && !c.engines.is_empty()).then_some(c)
}

/// A memory amount in drm-usage-stats: bytes, or with a `KiB` or `MiB` unit.
fn size(value: &str) -> Option<u64> {
    let mut w = value.split_whitespace();
    let n: u64 = w.next()?.parse().ok()?;
    let unit = match w.next() {
        None => 1,
        Some("KiB") => 1 << 10,
        Some("MiB") => 1 << 20,
        Some("GiB") => 1 << 30,
        Some(_) => return None,
    };
    Some(n * unit)
}

/// GPU memory the clients hold, bytes. A shared buffer is in the count of every client
/// holding it, most often two (an app and the compositor), so half of each client's
/// shared bytes is counted.
pub fn memory<'a>(clients: impl IntoIterator<Item = &'a Client>) -> u64 {
    clients
        .into_iter()
        .map(|c| {
            let shared = c.shared.min(c.resident);
            c.resident - shared + shared / 2
        })
        .sum()
}

/// Each engine's busy share (0-1) between two readings of the clients, keyed by client id;
/// clients that weren't there before are left out (no baseline yet). `wall_ns`: the time
/// between the readings, for ns counters.
pub fn busy(
    prev: &HashMap<u64, Client>,
    cur: &HashMap<u64, Client>,
    wall_ns: u64,
) -> BTreeMap<String, f64> {
    let mut out: BTreeMap<String, f64> = BTreeMap::new();
    for (id, c) in cur {
        for (engine, share) in client_shares(prev.get(id), c, wall_ns) {
            *out.entry(engine).or_default() += share;
        }
    }
    for (engine, v) in out.iter_mut() {
        let cap = cur
            .values()
            .find_map(|c| c.capacity.get(engine))
            .copied()
            .unwrap_or(1);
        *v = (*v / cap as f64).clamp(0.0, 1.0);
    }
    out
}

/// A client's share of each engine since `prev` (a reading of the same client).
pub fn client_shares(prev: Option<&Client>, c: &Client, wall_ns: u64) -> Vec<(String, f64)> {
    let Some(p) = prev.filter(|p| p.pid == c.pid) else {
        // Engines it uses get a zero entry, so they still show as engines.
        return c.engines.keys().map(|e| (e.clone(), 0.0)).collect();
    };
    c.engines
        .iter()
        .map(|(engine, now)| {
            let before = p.engines.get(engine).copied().unwrap_or_default();
            let d = now.busy.saturating_sub(before.busy) as f64;
            let base = match (now.total, before.total) {
                (Some(t), Some(b)) => t.saturating_sub(b) as f64,
                (None, _) => wall_ns as f64,
                (Some(_), None) => 0.0,
            };
            let share = if base > 0.0 { d / base } else { 0.0 };
            (engine.clone(), share)
        })
        .collect()
}

/// Where DRM clients' fdinfo files are: `/proc/<pid>/fdinfo/<fd>` for every fd linking to
/// `/dev/dri/…`. Listing every fd of every process costs a few ms, so it's done every few
/// seconds and only the files found are read in between.
pub fn find_files(proc: &Path) -> Vec<(u32, PathBuf)> {
    let Ok(dir) = std::fs::read_dir(proc) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in dir.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|p| p.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(fds) = std::fs::read_dir(e.path().join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(link) = std::fs::read_link(fd.path()) else {
                continue;
            };
            if link.starts_with("/dev/dri/") {
                out.push((pid, e.path().join("fdinfo").join(fd.file_name())));
            }
        }
    }
    out
}

/// The clients of the GPU at `pdev` (e.g. `0000:00:02.0`) in `files`, one per client id
/// (several fds can share one), and the files that gave them: reading only those next time
/// saves most of the cost, as the kernel walks a client's buffers for each fdinfo read.
pub fn read_clients(
    files: &[(u32, PathBuf)],
    pdev: &str,
) -> (HashMap<u64, Client>, Vec<(u32, PathBuf)>) {
    let mut out = HashMap::new();
    let mut used = Vec::new();
    for (pid, path) in files {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        if let Some(c) = parse(&text, *pid)
            && (c.pdev.is_empty() || c.pdev == pdev)
            && !out.contains_key(&c.id)
        {
            out.insert(c.id, c);
            used.push((*pid, path.clone()));
        }
    }
    (out, used)
}

/// `render`, `video` …: one name per engine class whatever the driver calls it.
pub fn engine_label(engine: &str) -> &str {
    match engine {
        "rcs" | "gfx" => "render",
        "bcs" => "copy",
        "vcs" | "dec" => "video",
        "vecs" | "video-enhance" => "enhance",
        "ccs" => "compute",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XE: &str = "pos:\t0
flags:\t02100002
drm-driver:\txe
drm-client-id:\t1949
drm-pdev:\t0000:00:02.0
drm-total-system:\t20248 KiB
drm-resident-system:\t0
drm-shared-gtt:\t8 MiB
drm-resident-gtt:\t8396 KiB
drm-cycles-rcs:\t12094
drm-total-cycles-rcs:\t2402220954380
drm-cycles-vcs:\t0
drm-total-cycles-vcs:\t2402220954380
drm-cycles-bcs:\t538
drm-total-cycles-bcs:\t2402220954380
";

    const I915: &str = "drm-driver:\ti915
drm-client-id:\t7
drm-pdev:\t0000:00:02.0
drm-engine-render:\t25662044495 ns
drm-engine-copy:\t0 ns
drm-engine-video:\t1000 ns
drm-engine-capacity-video:\t2
drm-engine-video-enhance:\t0 ns
";

    fn xe(id: u64, pid: u32, rcs: u64, total: u64) -> Client {
        let text = XE
            .replace("1949", &id.to_string())
            .replace("drm-cycles-rcs:\t12094", &format!("drm-cycles-rcs:\t{rcs}"))
            .replace("2402220954380", &total.to_string());
        parse(&text, pid).unwrap()
    }

    #[test]
    fn parses_xe_cycles() {
        let c = parse(XE, 42).unwrap();
        assert_eq!((c.id, c.pid, c.pdev.as_str()), (1949, 42, "0000:00:02.0"));
        assert_eq!(
            c.engines["rcs"],
            Counter {
                busy: 12094,
                total: Some(2_402_220_954_380)
            }
        );
        assert_eq!(c.engines.len(), 3, "memory lines aren't engines");
        assert_eq!((c.resident, c.shared), (8396 << 10, 8 << 20));
    }

    #[test]
    fn memory_counts_shared_buffers_half() {
        let mut a = parse(XE, 1).unwrap();
        (a.resident, a.shared) = (100, 40);
        let mut b = a.clone();
        (b.resident, b.shared) = (50, 80);
        assert_eq!(memory([&a, &b]), 60 + 20 + 25);
        assert_eq!(memory([]), 0);
        assert_eq!(
            (size("12"), size("3 KiB"), size("2 MiB"), size("1 PB")),
            (Some(12), Some(3072), Some(2 << 20), None)
        );
    }

    #[test]
    fn parses_i915_ns_and_capacity() {
        let c = parse(I915, 1).unwrap();
        assert_eq!(
            c.engines["render"],
            Counter {
                busy: 25_662_044_495,
                total: None
            }
        );
        assert_eq!(c.capacity["video"], 2);
        assert!(!c.engines.contains_key("capacity-video"));
        assert_eq!(c.engines.len(), 4);
    }

    #[test]
    fn not_a_drm_client() {
        assert_eq!(parse("pos:\t0\nflags:\t02\n", 1), None);
        assert_eq!(
            parse("drm-driver:\txe\ndrm-client-id:\t3\n", 1),
            None,
            "no engines"
        );
        assert_eq!(
            parse("drm-driver:\txe\ndrm-cycles-rcs:\t3\n", 1),
            None,
            "no id"
        );
    }

    #[test]
    fn busy_sums_client_shares_per_engine() {
        let prev: HashMap<_, _> = [(1, xe(1, 10, 0, 1000)), (2, xe(2, 20, 100, 1000))].into();
        let cur: HashMap<_, _> = [
            (1, xe(1, 10, 250, 2000)),
            (2, xe(2, 20, 350, 2000)),
            (3, xe(3, 30, 900, 2000)),
        ]
        .into();
        let b = busy(&prev, &cur, 0);
        // 25% + 25%; client 3 is new, so it has no baseline yet.
        assert!((b["rcs"] - 0.5).abs() < 1e-9, "{b:?}");
        assert_eq!(b["vcs"], 0.0);
        assert!(busy(&HashMap::new(), &cur, 0).values().all(|&v| v == 0.0));
    }

    #[test]
    fn busy_is_capped_and_divided_by_capacity() {
        let a: HashMap<_, _> = [(1, xe(1, 1, 0, 0)), (2, xe(2, 2, 0, 0))].into();
        let b: HashMap<_, _> = [(1, xe(1, 1, 900, 1000)), (2, xe(2, 2, 900, 1000))].into();
        assert_eq!(busy(&a, &b, 0)["rcs"], 1.0, "never over 100%");
        let p = parse(I915, 1).unwrap();
        let mut c = p.clone();
        c.engines.get_mut("video").unwrap().busy += 1_000_000;
        c.engines.get_mut("render").unwrap().busy += 500_000;
        let b = busy(&[(7, p)].into(), &[(7, c)].into(), 1_000_000);
        assert!((b["render"] - 0.5).abs() < 1e-9);
        assert!(
            (b["video"] - 0.5).abs() < 1e-9,
            "two video engines: half busy"
        );
    }

    #[test]
    fn a_reused_client_id_starts_over() {
        let prev: HashMap<_, _> = [(1, xe(1, 10, 0, 1000))].into();
        let cur: HashMap<_, _> = [(1, xe(1, 99, 500, 2000))].into();
        assert_eq!(busy(&prev, &cur, 0)["rcs"], 0.0);
    }

    #[test]
    fn labels() {
        assert_eq!(engine_label("rcs"), "render");
        assert_eq!(engine_label("video-enhance"), "enhance");
        assert_eq!(engine_label("jpeg"), "jpeg");
    }

    #[test]
    fn this_machine_lists() {
        // Whatever is running; the call itself mustn't fail.
        let files = find_files(Path::new("/proc"));
        let _ = read_clients(&files, "0000:00:02.0");
    }
}
