//! Fetching every symbol, on a thread of its own: at once, then every `refresh_minutes`,
//! and when asked.

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::quotes::{self, Quote};

/// After a fetch where everything failed, try again this soon.
const RETRY: Duration = Duration::from_secs(2 * 60);
/// Asked-for refreshes come no closer together than this.
const MIN_GAP: Duration = Duration::from_secs(30);
/// CoinGecko's day chart is fetched again only this often (its free tier allows a few
/// calls a minute).
const SPARK_EVERY: Duration = Duration::from_secs(15 * 60);
/// Between CoinGecko calls.
const COINGECKO_GAP: Duration = Duration::from_millis(1500);

pub type Results = Vec<(String, Result<Quote, String>)>;

/// Day charts of coins, by `id|currency`, with when they were fetched.
#[derive(Default)]
pub struct Sparks {
    got: HashMap<String, (Instant, Vec<f64>)>,
}

/// Fetches every configured symbol once, ids as in `board::ids`.
pub fn fetch_all(cfg: &Config, agent: &ureq::Agent, sparks: &mut Sparks) -> Results {
    let mut out: Results = cfg
        .stocks
        .iter()
        .map(|s| (format!("s:{s}"), quotes::stock(agent, s)))
        .collect();
    let vs = cfg.currency.as_str();
    for (id, mut r) in quotes::crypto(agent, &cfg.crypto, vs) {
        if let Ok(q) = &mut r {
            let key = format!("{id}|{vs}");
            let fresh = sparks
                .got
                .get(&key)
                .is_some_and(|(t, _)| t.elapsed() < SPARK_EVERY);
            if !fresh {
                thread::sleep(COINGECKO_GAP);
                if let Ok(series) = quotes::crypto_series(agent, &id, vs) {
                    sparks.got.insert(key.clone(), (Instant::now(), series));
                }
            }
            if let Some((_, s)) = sparks.got.get(&key) {
                q.series = s.clone();
            }
        }
        out.push((format!("c:{id}"), r));
    }
    out
}

/// `AAPL: reason` for each failure.
pub fn errors(results: &Results) -> Vec<String> {
    results
        .iter()
        .filter_map(|(id, r)| {
            r.as_ref()
                .err()
                .map(|e| format!("{}: {e}", crate::board::id_label(id)))
        })
        .collect()
}

enum Request {
    Refresh,
    Config(Box<Config>),
}

pub struct Fetcher {
    tx: mpsc::Sender<Request>,
}

impl Fetcher {
    /// `report` gets each fetch's results.
    pub fn start(cfg: Config, report: impl Fn(Results) + Send + 'static) -> Fetcher {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut cfg = cfg;
            let agent = quotes::agent();
            let mut sparks = Sparks::default();
            loop {
                let started = Instant::now();
                let results = fetch_all(&cfg, &agent, &mut sparks);
                let wait = if results.iter().all(|(_, r)| r.is_err()) && !results.is_empty() {
                    RETRY
                } else {
                    Duration::from_secs(
                        cfg.refresh_minutes.max(crate::config::MIN_REFRESH_MINUTES) as u64 * 60,
                    )
                };
                report(results);
                match rx.recv_timeout(wait) {
                    Ok(Request::Refresh) => {
                        thread::sleep(MIN_GAP.saturating_sub(started.elapsed()));
                    }
                    Ok(Request::Config(c)) => cfg = *c,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                // Several changes in a row (cycling a setting) make one fetch.
                while let Ok(r) = rx.try_recv() {
                    if let Request::Config(c) = r {
                        cfg = *c;
                    }
                }
            }
        });
        Fetcher { tx }
    }

    pub fn refresh(&self) {
        let _ = self.tx.send(Request::Refresh);
    }

    pub fn reconfigure(&self, cfg: Config) {
        let _ = self.tx.send(Request::Config(Box::new(cfg)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_name_the_symbol() {
        let r: Results = vec![
            ("c:bitcoin".into(), Err("CoinGecko: 429".into())),
            ("s:AAPL".into(), Err("timeout".into())),
        ];
        assert_eq!(errors(&r), ["BTC: CoinGecko: 429", "AAPL: timeout"]);
    }
}
