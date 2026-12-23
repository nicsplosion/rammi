//! Pomodoro cycle: focus, short break, focus, ... and a long break after every
//! `rounds_before_long` focus rounds. Time is passed in, so the logic has no clock of its own.

use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub focus_minutes: u32,
    pub short_break_minutes: u32,
    pub long_break_minutes: u32,
    pub rounds_before_long: u32,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            focus_minutes: 25,
            short_break_minutes: 5,
            long_break_minutes: 15,
            rounds_before_long: 4,
        }
    }
}

/// The settings' limits, in minutes and rounds.
pub const FOCUS: (u32, u32) = (5, 120);
pub const SHORT_BREAK: (u32, u32) = (1, 30);
pub const LONG_BREAK: (u32, u32) = (5, 60);
pub const ROUNDS: (u32, u32) = (1, 8);

impl Plan {
    /// Brings every value within the settings' limits.
    pub fn clamp(&mut self) {
        self.focus_minutes = self.focus_minutes.clamp(1, FOCUS.1);
        self.short_break_minutes = self.short_break_minutes.clamp(1, SHORT_BREAK.1);
        self.long_break_minutes = self.long_break_minutes.clamp(1, LONG_BREAK.1);
        self.rounds_before_long = self.rounds_before_long.clamp(ROUNDS.0, ROUNDS.1);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Phase::Focus => "focus",
            Phase::ShortBreak => "break",
            Phase::LongBreak => "long break",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Timer {
    pub plan: Plan,
    pub phase: Phase,
    /// Focus rounds finished so far.
    pub rounds: u32,
    pub remaining: Duration,
    pub running: bool,
}

impl Timer {
    pub fn new(plan: Plan) -> Self {
        let remaining = minutes(plan.focus_minutes);
        Self {
            plan,
            phase: Phase::Focus,
            rounds: 0,
            remaining,
            running: false,
        }
    }

    pub fn length(&self, phase: Phase) -> Duration {
        minutes(match phase {
            Phase::Focus => self.plan.focus_minutes,
            Phase::ShortBreak => self.plan.short_break_minutes,
            Phase::LongBreak => self.plan.long_break_minutes,
        })
    }

    pub fn toggle(&mut self) {
        self.running = !self.running;
    }

    /// Ends the current phase now and moves to the next one (paused).
    pub fn skip(&mut self) {
        self.finish_phase();
        self.running = false;
    }

    pub fn reset(&mut self) {
        *self = Timer::new(self.plan.clone());
    }

    /// Advances by `dt`; returns the phases that finished, in order (usually none or one).
    pub fn tick(&mut self, mut dt: Duration) -> Vec<Phase> {
        let mut finished = Vec::new();
        if !self.running {
            return finished;
        }
        while dt >= self.remaining {
            dt -= self.remaining;
            finished.push(self.phase);
            self.finish_phase();
        }
        self.remaining -= dt;
        finished
    }

    fn finish_phase(&mut self) {
        self.phase = match self.phase {
            Phase::Focus => {
                self.rounds += 1;
                if self.plan.rounds_before_long > 0
                    && self.rounds.is_multiple_of(self.plan.rounds_before_long)
                {
                    Phase::LongBreak
                } else {
                    Phase::ShortBreak
                }
            }
            Phase::ShortBreak | Phase::LongBreak => Phase::Focus,
        };
        self.remaining = self.length(self.phase).max(Duration::from_secs(1));
    }

    /// The focus round the timer is in or resting after, counted from 1 within the cycle
    /// that ends in a long break, and how many the cycle has.
    pub fn round(&self) -> (u32, u32) {
        let n = self.plan.rounds_before_long.max(1);
        let done = self.rounds % n;
        let at = match self.phase {
            Phase::Focus => done + 1,
            Phase::ShortBreak => done,
            Phase::LongBreak => n,
        };
        (at.clamp(1, n), n)
    }

    /// 0.0 at the start of the phase, 1.0 at its end.
    pub fn progress(&self) -> f64 {
        let total = self.length(self.phase).as_secs_f64();
        if total == 0.0 {
            1.0
        } else {
            1.0 - self.remaining.as_secs_f64() / total
        }
    }
}

fn minutes(m: u32) -> Duration {
    Duration::from_secs(u64::from(m) * 60)
}

pub fn mmss(d: Duration) -> String {
    let s = d.as_secs() + u64::from(d.subsec_nanos() > 0);
    format!("{:02}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paused_timer_does_not_move() {
        let mut t = Timer::new(Plan::default());
        assert!(t.tick(Duration::from_secs(600)).is_empty());
        assert_eq!(t.remaining, minutes(25));
    }

    #[test]
    fn cycle_with_long_break() {
        let mut t = Timer::new(Plan {
            rounds_before_long: 2,
            ..Plan::default()
        });
        t.toggle();
        assert_eq!(t.tick(minutes(25)), [Phase::Focus]);
        assert_eq!(t.phase, Phase::ShortBreak);
        assert_eq!(t.tick(minutes(5)), [Phase::ShortBreak]);
        assert_eq!(t.tick(minutes(25)), [Phase::Focus]);
        assert_eq!(t.phase, Phase::LongBreak);
        assert_eq!(t.remaining, minutes(15));
        assert_eq!(t.rounds, 2);
    }

    #[test]
    fn big_tick_crosses_several_phases() {
        let mut t = Timer::new(Plan::default());
        t.toggle();
        let done = t.tick(minutes(31));
        assert_eq!(done, [Phase::Focus, Phase::ShortBreak]);
        assert_eq!(t.phase, Phase::Focus);
        assert_eq!(t.remaining, minutes(24));
    }

    #[test]
    fn round_counts_within_the_cycle() {
        let mut t = Timer::new(Plan::default());
        assert_eq!(t.round(), (1, 4));
        t.skip();
        assert_eq!((t.phase, t.round()), (Phase::ShortBreak, (1, 4)));
        t.skip();
        assert_eq!(t.round(), (2, 4));
        for _ in 0..5 {
            t.skip();
        }
        assert_eq!((t.phase, t.round()), (Phase::LongBreak, (4, 4)));
        t.skip();
        assert_eq!(t.round(), (1, 4));
    }

    #[test]
    fn skip_reset_progress_format() {
        let mut t = Timer::new(Plan::default());
        t.toggle();
        t.tick(Duration::from_secs(150));
        assert!((t.progress() - 0.1).abs() < 1e-9);
        assert_eq!(mmss(t.remaining), "22:30");
        t.skip();
        assert_eq!(t.phase, Phase::ShortBreak);
        assert!(!t.running);
        t.reset();
        assert_eq!(t.phase, Phase::Focus);
        assert_eq!(t.rounds, 0);
        assert_eq!(mmss(Duration::from_millis(59_200)), "01:00");
    }
}
