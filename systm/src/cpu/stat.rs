//! `/proc/stat`: busy and total jiffies for all CPUs and each core, and busy fractions
//! between two readings.

use serde::{Deserialize, Serialize};

use crate::sample::Sampler;

pub const PATH: &str = "/proc/stat";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Times {
    pub busy: u64,
    pub total: u64,
    /// user + nice.
    pub user: u64,
    /// system + irq + softirq.
    pub system: u64,
    pub iowait: u64,
}

impl Times {
    /// From a `cpu…` line's numbers: user nice system idle iowait irq softirq steal guest
    /// guest_nice. Guest time is already in user/nice; idle includes iowait.
    fn from_fields(f: &[u64]) -> Times {
        let get = |i: usize| f.get(i).copied().unwrap_or(0);
        let total: u64 = (0..8).map(get).sum();
        let idle = get(3) + get(4);
        Times {
            busy: total.saturating_sub(idle),
            total,
            user: get(0) + get(1),
            system: get(2) + get(5) + get(6),
            iowait: get(4),
        }
    }

    /// `field`'s jiffies.
    fn of(self, field: Field) -> u64 {
        match field {
            Field::Total => self.busy,
            Field::User => self.user,
            Field::System => self.system,
            Field::Iowait => self.iowait,
        }
    }

    /// Busy fraction (0-1) from `prev` to `self`; 0 when no time passed.
    pub fn busy_since(self, prev: Times) -> f64 {
        self.share_since(prev, Field::Total)
    }

    /// `field`'s fraction (0-1) of the time from `prev` to `self`.
    pub fn share_since(self, prev: Times, field: Field) -> f64 {
        let total = self.total.saturating_sub(prev.total);
        if total == 0 {
            return 0.0;
        }
        let part = self.of(field).saturating_sub(prev.of(field)).min(total);
        part as f64 / total as f64
    }
}

/// What a graph of the whole CPU shows (btop's `cpu_graph_upper` / `cpu_graph_lower`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Field {
    /// Everything but idle and iowait.
    #[default]
    Total,
    User,
    System,
    Iowait,
}

impl Field {
    pub const ALL: &[Field] = &[Field::Total, Field::User, Field::System, Field::Iowait];

    pub fn name(self) -> &'static str {
        match self {
            Field::Total => "total",
            Field::User => "user",
            Field::System => "system",
            Field::Iowait => "iowait",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stat {
    pub all: Times,
    /// By core number (`cpu0`, `cpu1`, …).
    pub cores: Vec<Times>,
}

impl Stat {
    pub fn parse(text: &str) -> Option<Stat> {
        let mut all = None;
        let mut cores = Vec::new();
        for line in text.lines() {
            let mut words = line.split_ascii_whitespace();
            let Some(name) = words.next().and_then(|w| w.strip_prefix("cpu")) else {
                continue;
            };
            let fields: Vec<u64> = words.filter_map(|w| w.parse().ok()).collect();
            let t = Times::from_fields(&fields);
            if name.is_empty() {
                all = Some(t);
            } else if let Ok(i) = name.parse::<usize>() {
                if cores.len() <= i {
                    cores.resize(i + 1, Times::default());
                }
                cores[i] = t;
            }
        }
        all.map(|all| Stat { all, cores })
    }

    pub fn read() -> Option<Stat> {
        Stat::parse(&std::fs::read_to_string(PATH).ok()?)
    }
}

/// Busy fractions between two readings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Load {
    pub total: f64,
    pub user: f64,
    pub system: f64,
    pub iowait: f64,
    pub cores: Vec<f64>,
    /// Each core's user, system and iowait shares.
    pub core_parts: Vec<[f64; 3]>,
}

impl Load {
    pub fn get(&self, field: Field) -> f64 {
        match field {
            Field::Total => self.total,
            Field::User => self.user,
            Field::System => self.system,
            Field::Iowait => self.iowait,
        }
    }

    pub fn between(prev: &Stat, cur: &Stat) -> Load {
        let share = |f| cur.all.share_since(prev.all, f);
        Load {
            total: share(Field::Total),
            user: share(Field::User),
            system: share(Field::System),
            iowait: share(Field::Iowait),
            cores: (cur.cores.iter().enumerate())
                .map(|(i, c)| c.busy_since(prev.cores.get(i).copied().unwrap_or_default()))
                .collect(),
            core_parts: (cur.cores.iter().enumerate())
                .map(|(i, c)| {
                    let p = prev.cores.get(i).copied().unwrap_or_default();
                    [Field::User, Field::System, Field::Iowait].map(|f| c.share_since(p, f))
                })
                .collect(),
        }
    }
}

/// Reads `/proc/stat` (or text fed in by tests) and gives the load since the last reading.
#[derive(Debug, Default)]
pub struct StatSampler {
    prev: Option<Stat>,
}

impl StatSampler {
    pub fn update(&mut self, cur: Stat) -> Option<Load> {
        let load = self.prev.as_ref().map(|p| Load::between(p, &cur));
        self.prev = Some(cur);
        load
    }

    /// The latest reading.
    pub fn last(&self) -> Option<&Stat> {
        self.prev.as_ref()
    }
}

impl Sampler for StatSampler {
    type Sample = Load;

    fn sample(&mut self) -> Option<Load> {
        self.update(Stat::read()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "cpu  100 0 50 800 50 0 0 0 0 0\n\
                     cpu0 50 0 25 400 25 0 0 0 0 0\n\
                     cpu1 50 0 25 400 25 0 0 0 0 0\n\
                     intr 12345\nctxt 999\n";
    const B: &str = "cpu  250 0 100 850 50 0 0 0 0 0\n\
                     cpu0 150 0 50 400 25 0 0 0 0 0\n\
                     cpu1 100 0 50 450 25 0 0 0 0 0\n";

    #[test]
    fn parses_totals_and_cores() {
        let s = Stat::parse(A).unwrap();
        assert_eq!(
            s.all,
            Times {
                busy: 150,
                total: 1000,
                user: 100,
                system: 50,
                iowait: 50,
            }
        );
        assert_eq!(s.cores.len(), 2);
        assert_eq!((s.cores[1].busy, s.cores[1].total), (75, 500));
        assert!(Stat::parse("intr 1\n").is_none());
    }

    #[test]
    fn deltas_give_busy_fractions() {
        let mut s = StatSampler::default();
        assert!(
            s.update(Stat::parse(A).unwrap()).is_none(),
            "first reading: no delta"
        );
        let l = s.update(Stat::parse(B).unwrap()).unwrap();
        assert_eq!(l.total, 200.0 / 250.0);
        assert_eq!(l.cores, [1.0, 0.6]);
        assert_eq!((l.user, l.system, l.iowait), (150.0 / 250.0, 0.2, 0.0));
        assert_eq!(l.get(Field::Total), l.total);
    }

    #[test]
    fn fields_split_user_system_and_iowait() {
        // user nice system idle iowait irq softirq steal
        let a = Stat::parse("cpu 10 5 20 100 0 1 2 0 0 0\n").unwrap();
        let b = Stat::parse("cpu 35 20 30 150 50 2 3 48 0 0\n").unwrap();
        assert_eq!((a.all.user, a.all.system, a.all.iowait), (15, 23, 0));
        let l = Load::between(&a, &b);
        // 200 jiffies passed: user 40, system 12, iowait 50, idle 50, steal 48.
        assert_eq!(l.user, 0.2);
        assert_eq!(l.system, 0.06);
        assert_eq!(l.iowait, 0.25);
        assert_eq!(l.total, 0.5, "steal counts as busy, iowait doesn't");
        let short = Stat::parse("cpu 1 2 3 4\n").unwrap();
        assert_eq!((short.all.iowait, short.all.total), (0, 10), "old kernels");
    }

    #[test]
    fn counters_going_backwards_or_standing_still_are_zero() {
        let a = Times {
            busy: 10,
            total: 100,
            ..Times::default()
        };
        assert_eq!(a.busy_since(a), 0.0);
        let b = Times {
            busy: 5,
            total: 120,
            ..Times::default()
        };
        assert_eq!(b.busy_since(a), 0.0);
    }

    #[test]
    fn this_machine_reads() {
        // Machines without a /proc/stat (some build sandboxes) have nothing to check.
        if let Some(s) = Stat::read() {
            assert!(!s.cores.is_empty() && s.all.total > 0);
        }
    }
}
