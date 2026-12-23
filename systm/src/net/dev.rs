//! `/proc/net/dev`: bytes received and sent per interface, and rates between two readings.

use std::time::Instant;

pub const PATH: &str = "/proc/net/dev";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub rx: u64,
    pub tx: u64,
}

/// Bytes per second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rates {
    pub down: f64,
    pub up: f64,
}

/// Each interface's counters, in the file's order.
pub fn parse(text: &str) -> Vec<(String, Counters)> {
    text.lines()
        .filter_map(|line| {
            let (name, rest) = line.split_once(':')?;
            let f: Vec<u64> = rest
                .split_whitespace()
                .map(|w| w.parse().ok())
                .collect::<Option<_>>()?;
            Some((
                name.trim().to_string(),
                Counters {
                    rx: *f.first()?,
                    tx: *f.get(8)?,
                },
            ))
        })
        .collect()
}

pub fn read() -> Vec<(String, Counters)> {
    std::fs::read_to_string(PATH)
        .map(|t| parse(&t))
        .unwrap_or_default()
}

pub fn find(all: &[(String, Counters)], name: &str) -> Option<Counters> {
    all.iter().find(|(n, _)| n == name).map(|(_, c)| *c)
}

/// Rates from `prev` to `cur` over `secs`. A counter that went backwards (the interface
/// was reset or re-created) counts as nothing sent rather than a huge jump.
pub fn rates(prev: Counters, cur: Counters, secs: f64) -> Rates {
    if secs <= 0.0 {
        return Rates::default();
    }
    let per = |a: u64, b: u64| b.saturating_sub(a) as f64 / secs;
    Rates {
        down: per(prev.rx, cur.rx),
        up: per(prev.tx, cur.tx),
    }
}

/// One interface's rates between calls; starts over when the interface changes.
#[derive(Debug, Default)]
pub struct RateSampler {
    prev: Option<(String, Counters, Instant)>,
}

impl RateSampler {
    pub fn update(&mut self, name: &str, cur: Counters, now: Instant) -> Option<Rates> {
        let out = match &self.prev {
            Some((n, prev, at)) if n == name => {
                Some(rates(*prev, cur, now.duration_since(*at).as_secs_f64()))
            }
            _ => None,
        };
        self.prev = Some((name.to_string(), cur, now));
        out
    }

    pub fn forget(&mut self) {
        self.prev = None;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const SAMPLE: &str = "Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo:  449882    3079    0    0    0     0          0         0   449882    3079    0    0    0     0       0          0
 wlan0: 300718888  590284    0   58    0     0          0         0 112055325  185186    0   73    0     0       0          0
enp5s0: 59836568736 39827696    0   17    0     0          0         0 311640878 2977040    0    0    0     0       0          0
";

    #[test]
    fn parses_every_interface() {
        let all = parse(SAMPLE);
        assert_eq!(all.len(), 3);
        assert_eq!(
            find(&all, "enp5s0"),
            Some(Counters {
                rx: 59_836_568_736,
                tx: 311_640_878
            }),
            "no space after a long name's colon"
        );
        assert_eq!(find(&all, "wlan0").unwrap().tx, 112_055_325);
        assert_eq!(find(&all, "eth9"), None);
        assert!(parse("garbage\nx: 1 2\n").is_empty());
    }

    #[test]
    fn rates_and_counter_resets() {
        let a = Counters { rx: 1000, tx: 500 };
        let b = Counters { rx: 3000, tx: 600 };
        assert_eq!(
            rates(a, b, 2.0),
            Rates {
                down: 1000.0,
                up: 50.0
            }
        );
        assert_eq!(rates(b, a, 1.0), Rates::default(), "reset: no jump");
        assert_eq!(rates(a, b, 0.0), Rates::default());
    }

    #[test]
    fn sampler_starts_over_on_another_interface() {
        let t0 = Instant::now();
        let mut s = RateSampler::default();
        let c = |rx| Counters { rx, tx: 0 };
        assert_eq!(s.update("eth0", c(0), t0), None);
        let r = s
            .update("eth0", c(500), t0 + Duration::from_millis(500))
            .unwrap();
        assert_eq!(r.down, 1000.0);
        assert_eq!(
            s.update("wlan0", c(9_999_999), t0 + Duration::from_secs(1)),
            None
        );
        let r = s
            .update("wlan0", c(9_999_999), t0 + Duration::from_secs(2))
            .unwrap();
        assert_eq!(r.down, 0.0);
    }
}
