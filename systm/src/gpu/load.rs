//! One reading of the GPU: busy per engine (fdinfo, or amdgpu's own %), frequency, power,
//! temperature and the busiest client.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::card::{Card, Hwmon};
use super::fdinfo::{self, Client};

/// The DRM fds are looked for again this often (new clients show up after at most this).
/// Listing every process's fds costs ~20 ms.
const FIND_EVERY: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// 0-1: the busiest engine.
    pub busy: Option<f64>,
    /// Busy is the frequency's share of its maximum: no engine counters could be read.
    pub freq_based: bool,
    pub engines: BTreeMap<String, f64>,
    /// Actual and highest, MHz.
    pub freq: Option<(f64, f64)>,
    pub watts: Option<f64>,
    pub temp: Option<f64>,
    /// The client (by command name) busiest on its busiest engine, and that share.
    pub top: Option<(String, f64)>,
    /// What more detail adds (read only for it): memory in use, bytes, and the card's
    /// memory when known (amdgpu's VRAM; integrated GPUs share the system's RAM).
    pub mem: Option<(u64, Option<u64>)>,
    /// The power limit, W.
    pub power_limit: Option<f64>,
    /// The limits holding the clock down now (xe's throttle reasons).
    pub throttle: Vec<String>,
}

pub struct GpuSampler {
    pub card: Card,
    hwmon: Hwmon,
    files: Vec<(u32, PathBuf)>,
    files_at: Option<Instant>,
    prev: Option<(HashMap<u64, Client>, Instant)>,
    clients_seen: bool,
}

impl GpuSampler {
    pub fn new(card: Card) -> GpuSampler {
        GpuSampler {
            hwmon: Hwmon::new(card.hwmon()),
            card,
            files: Vec::new(),
            files_at: None,
            prev: None,
            clients_seen: false,
        }
    }

    pub fn has_power(&self) -> bool {
        self.hwmon.has_power()
    }

    /// A reading; `more` adds what more detail shows.
    pub fn read(&mut self, now: Instant, more: bool) -> Reading {
        let mut r = Reading {
            freq: self.card.freq(),
            watts: self.hwmon.watts(now),
            temp: self.hwmon.temp(),
            ..Reading::default()
        };
        if self.files_at.is_none_or(|t| now >= t + FIND_EVERY) {
            self.files_at = Some(now);
            self.files = fdinfo::find_files(Path::new("/proc"));
        }
        let (cur, used) = fdinfo::read_clients(&self.files, &self.card.pdev);
        self.files = used;
        self.clients_seen |= !cur.is_empty();
        if more {
            r.mem = match self.card.vram() {
                Some((used, total)) => Some((used, Some(total))),
                None if self.clients_seen => Some((fdinfo::memory(cur.values()), None)),
                None => None,
            };
            r.power_limit = self.hwmon.power_limit();
            r.throttle = self.card.throttle();
        }
        if let Some((prev, at)) = &self.prev {
            let wall = now.duration_since(*at).as_nanos() as u64;
            r.engines = fdinfo::busy(prev, &cur, wall);
            r.top = top_client(prev, &cur, wall);
            if self.clients_seen {
                r.busy = Some(r.engines.values().copied().fold(0.0, f64::max));
            }
        }
        self.prev = Some((cur, now));
        if let Some(b) = self.card.busy_percent() {
            r.busy = Some(b);
        } else if !self.clients_seen
            && let Some((act, max)) = r.freq.filter(|f| f.1 > 0.0)
        {
            r.busy = Some((act / max).clamp(0.0, 1.0));
            r.freq_based = true;
        }
        r
    }
}

fn comm(pid: u32) -> Option<String> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(text.trim().to_string())
}

/// Summed by command name like the cpu box's top process.
fn top_client(
    prev: &HashMap<u64, Client>,
    cur: &HashMap<u64, Client>,
    wall_ns: u64,
) -> Option<(String, f64)> {
    let mut by_pid: HashMap<u32, BTreeMap<String, f64>> = HashMap::new();
    for (id, c) in cur {
        let shares = by_pid.entry(c.pid).or_default();
        for (e, v) in fdinfo::client_shares(prev.get(id), c, wall_ns) {
            *shares.entry(e).or_default() += v;
        }
    }
    let mut by_name: HashMap<String, BTreeMap<String, f64>> = HashMap::new();
    for (pid, shares) in by_pid {
        let Some(name) = comm(pid) else { continue };
        let total = by_name.entry(name).or_default();
        for (e, v) in shares {
            *total.entry(e).or_default() += v;
        }
    }
    by_name
        .into_iter()
        .map(|(n, s)| (n, s.values().copied().fold(0.0, f64::max).min(1.0)))
        .filter(|(_, v)| *v > 0.0)
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
}

/// A reading over a short wait, for `--status`.
pub fn quick(card: Card) -> Reading {
    let mut s = GpuSampler::new(card);
    let t0 = Instant::now();
    s.read(t0, false);
    std::thread::sleep(Duration::from_millis(200));
    s.read(Instant::now(), false)
}
