//! The background feed thread: checks due feeds through the cache, reports every feed's
//! state after each request, then sleeps until the next one falls due.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use crate::cache::{self, Cache, FeedState};
use crate::config::{CustomFeed, Feeds};
use crate::fetch;

enum Request {
    Refresh,
    Feeds(Feeds),
}

pub type States = Vec<(CustomFeed, FeedState)>;

pub struct Engine {
    tx: mpsc::Sender<Request>,
}

impl Engine {
    /// `report` gets the enabled feeds' states; it returns `false` once nobody listens.
    pub fn start(feeds: Feeds, report: impl Fn(States) -> bool + Send + 'static) -> Engine {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let agent = fetch::agent();
            let mut feeds = feeds;
            let mut force = false;
            let send = |c: &Cache, f: &Feeds| report(c.states(&f.resolved()));
            loop {
                let (cache, next) = cache::update(&feeds, force, &agent, |c| {
                    send(c, &feeds);
                });
                if !send(&cache, &feeds) {
                    break;
                }
                force = false;
                // At least a minute apart, so a feed that keeps failing can't spin.
                let wait = next.saturating_sub(cache::now()).max(60);
                match rx.recv_timeout(Duration::from_secs(wait)) {
                    Ok(Request::Refresh) => force = true,
                    Ok(Request::Feeds(f)) => feeds = f,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                // Several changes in a row (toggling presets) make one pass.
                while let Ok(r) = rx.try_recv() {
                    match r {
                        Request::Refresh => force = true,
                        Request::Feeds(f) => feeds = f,
                    }
                }
            }
        });
        Engine { tx }
    }

    /// Checks every feed now (still conditional GETs).
    pub fn refresh(&self) {
        let _ = self.tx.send(Request::Refresh);
    }

    pub fn reconfigure(&self, feeds: Feeds) {
        let _ = self.tx.send(Request::Feeds(feeds));
    }
}
