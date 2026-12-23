//! Click-and-hold on a button: a short click does the button's action, holding it (or
//! dragging off it) does something else, such as opening draga to move the panel.

use std::time::{Duration, Instant};

/// How long a press lasts before it counts as a hold.
pub const HOLD: Duration = Duration::from_millis(400);
/// How far the pointer may move (device px) before the press counts as a drag.
pub const DRAG_PX: i64 = 6;

/// A press that hasn't been released yet.
#[derive(Clone, Copy, Debug)]
pub struct Hold {
    since: Instant,
    at: (i64, i64),
}

impl Hold {
    pub fn start(at: (i64, i64)) -> Hold {
        Hold::start_at(at, Instant::now())
    }

    pub fn start_at(at: (i64, i64), since: Instant) -> Hold {
        Hold { since, at }
    }

    /// Time left until the press counts as a hold; wait at most this long for input.
    pub fn left(&self, now: Instant) -> Duration {
        HOLD.saturating_sub(now.duration_since(self.since))
    }

    pub fn held(&self, now: Instant) -> bool {
        self.left(now).is_zero()
    }

    /// The pointer has moved far enough from the press to count as a drag.
    pub fn dragged(&self, to: (i64, i64)) -> bool {
        (to.0 - self.at.0).abs() > DRAG_PX || (to.1 - self.at.1).abs() > DRAG_PX
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_becomes_a_hold_after_the_delay() {
        let t = Instant::now();
        let h = Hold::start_at((10, 10), t);
        assert!(!h.held(t + Duration::from_millis(100)));
        assert_eq!(
            h.left(t + Duration::from_millis(100)),
            Duration::from_millis(300)
        );
        assert!(h.held(t + HOLD));
        assert_eq!(h.left(t + Duration::from_secs(5)), Duration::ZERO);
    }

    #[test]
    fn small_moves_are_not_drags() {
        let h = Hold::start((100, 100));
        assert!(!h.dragged((106, 94)));
        assert!(h.dragged((107, 100)));
        assert!(h.dragged((100, 90)));
    }
}
