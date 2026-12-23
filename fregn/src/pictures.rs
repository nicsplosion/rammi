//! The headlines' pictures: fetched on a thread as they're about to show, kept in memory.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

use rammi::thumb::Thumb;

/// Pictures kept, so stepping back and forth doesn't fetch again.
const KEEP: usize = 24;
/// Bytes; what's bigger isn't a news thumbnail.
const MAX_BYTES: u64 = 8 << 20;
const TIMEOUT: Duration = Duration::from_secs(15);

/// A fetched picture for this address; `None` if it couldn't be loaded.
pub type Fetched = (String, Option<Arc<Thumb>>);

enum State {
    Asked,
    Done(Option<Arc<Thumb>>),
}

#[derive(Default)]
pub struct Pictures {
    seen: VecDeque<(String, State)>,
    loader: Option<Sender<String>>,
}

impl Pictures {
    /// `report` gets each picture; it returns `false` once nobody listens.
    pub fn start(&mut self, report: impl Fn(Fetched) -> bool + Send + 'static) {
        let (tx, rx) = mpsc::channel::<String>();
        thread::spawn(move || {
            let agent = crate::fetch::agent();
            for url in rx {
                let picture = load(&agent, &url).map(Arc::new);
                if !report((url, picture)) {
                    return;
                }
            }
        });
        self.loader = Some(tx);
    }

    /// Fetches it, unless it's here or on its way.
    pub fn want(&mut self, url: &str) {
        if let Some(loader) = &self.loader
            && !self.seen.iter().any(|(u, _)| u == url)
        {
            let _ = loader.send(url.to_string());
            self.keep(url.to_string(), State::Asked);
        }
    }

    pub fn take(&mut self, (url, picture): Fetched) {
        self.seen.retain(|(u, _)| *u != url);
        self.keep(url, State::Done(picture));
    }

    fn keep(&mut self, url: String, state: State) {
        if self.seen.len() == KEEP {
            self.seen.pop_front();
        }
        self.seen.push_back((url, state));
    }

    pub fn get(&self, url: &str) -> Option<&Arc<Thumb>> {
        match self.seen.iter().find(|(u, _)| u == url) {
            Some((_, State::Done(picture))) => picture.as_ref(),
            _ => None,
        }
    }

    /// It couldn't be loaded, so no room is kept for it.
    pub fn failed(&self, url: &str) -> bool {
        (self.seen.iter()).any(|(u, s)| u == url && matches!(s, State::Done(None)))
    }
}

fn load(agent: &ureq::Agent, url: &str) -> Option<Thumb> {
    let mut resp = agent
        .get(url)
        .config()
        .timeout_global(Some(TIMEOUT))
        .build()
        .call()
        .ok()?;
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(MAX_BYTES)
        .read_to_vec()
        .ok()?;
    Thumb::decode(&bytes)
}

/// A made-up picture for `Widget::sample`: a sun over hills, in colors that go with `n`.
pub fn sample(n: usize) -> Thumb {
    const SKIES: [[(f32, f32, f32); 3]; 4] = [
        [(58., 42., 150.), (240., 130., 100.), (18., 44., 52.)],
        [(16., 60., 110.), (120., 200., 210.), (20., 60., 40.)],
        [(110., 30., 60.), (250., 180., 80.), (50., 20., 36.)],
        [(30., 32., 48.), (150., 160., 190.), (24., 26., 34.)],
    ];
    let [top, low, hill] = SKIES[n % SKIES.len()];
    let sun = (0.3 + 0.13 * (n % 4) as f32, 0.4);
    Thumb::from_fn(|x, y| {
        let ridge = 0.72 + 0.09 * (x * 9.0 + n as f32).sin() + 0.04 * (x * 21.0).sin();
        let (r, g, b) = if y > ridge {
            hill
        } else if (x - sun.0).hypot(y - sun.1) < 0.15 {
            (255., 220., 110.)
        } else {
            let mix = |a: f32, b: f32| a + (b - a) * (y / 0.75).min(1.0);
            (mix(top.0, low.0), mix(top.1, low.1), mix(top.2, low.2))
        };
        (r as u8, g as u8, b as u8)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetched_once_and_forgotten_in_turn() {
        let mut p = Pictures::default();
        p.want("https://x/0");
        assert!(p.seen.is_empty(), "nothing to fetch it with");
        let (tx, rx) = mpsc::channel();
        p.loader = Some(tx);
        p.want("https://x/0");
        p.want("https://x/0");
        assert_eq!(rx.try_iter().count(), 1);
        assert!(p.get("https://x/0").is_none() && !p.failed("https://x/0"));
        p.take(("https://x/0".into(), Some(Arc::new(sample(0)))));
        assert!(p.get("https://x/0").is_some());
        p.take(("https://x/1".into(), None));
        assert!(p.failed("https://x/1"));
        p.want("https://x/1");
        assert_eq!(rx.try_iter().count(), 0, "a failed one isn't tried again");
        for i in 2..=KEEP + 1 {
            p.take((format!("https://x/{i}"), None));
        }
        assert_eq!(p.seen.len(), KEEP);
        assert!(p.get("https://x/0").is_none());
    }
}
