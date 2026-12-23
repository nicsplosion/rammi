//! Sampling on a timer: a component's `Sampler` is read when its `Every` is due, from the
//! widget's `tick`; `wake` returns `Every::next` so the shell sleeps until then.

use std::time::{Duration, Instant};

/// Reads one source (a /proc or /sys file); `None` until there's something to show, e.g.
/// before the second reading of a counter.
pub trait Sampler {
    type Sample;
    fn sample(&mut self) -> Option<Self::Sample>;
}

/// A fixed period. Late ticks don't pile up: the next one is a whole period after the
/// late one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Every {
    period: Duration,
    next: Instant,
}

impl Every {
    pub fn new(period: Duration, now: Instant) -> Every {
        Every {
            period,
            next: now + period,
        }
    }

    pub fn next(&self) -> Instant {
        self.next
    }

    #[cfg(test)]
    pub fn period(&self) -> Duration {
        self.period
    }

    /// True once per period; moves the next time on. Never while the box shows sample
    /// values (`--sample`), so nothing real is read over them.
    pub fn due(&mut self, now: Instant) -> bool {
        self.step(now) && !rammi::shell::sampling()
    }

    fn step(&mut self, now: Instant) -> bool {
        if now < self.next {
            return false;
        }
        self.next += self.period;
        if self.next <= now {
            self.next = now + self.period;
        }
        true
    }

    pub fn set_period(&mut self, period: Duration, now: Instant) {
        self.period = period;
        self.next = now + period;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_once_per_period_without_catching_up() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut e = Every::new(ms(500), t0);
        assert!(!e.due(t0 + ms(499)));
        assert!(e.due(t0 + ms(500)));
        assert!(!e.due(t0 + ms(600)));
        assert_eq!(e.next(), t0 + ms(1000));
        assert!(e.due(t0 + ms(3000)), "late");
        assert_eq!(e.next(), t0 + ms(3500), "no burst of catch-up ticks");
        e.set_period(ms(250), t0 + ms(3100));
        assert_eq!((e.period(), e.next()), (ms(250), t0 + ms(3350)));
    }
}
