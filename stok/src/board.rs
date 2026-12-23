//! The last good quote for each symbol, kept across failed fetches.

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::quotes::Quote;

/// A symbol as configured: `s:AAPL` for a stock, `c:bitcoin` for a coin.
pub fn ids(cfg: &Config) -> Vec<String> {
    let stocks = cfg.stocks.iter().map(|s| format!("s:{s}"));
    stocks
        .chain(cfg.crypto.iter().map(|c| format!("c:{c}")))
        .collect()
}

/// What to show for an id that has no quote yet.
pub fn id_label(id: &str) -> String {
    match id.split_once(':') {
        Some(("c", c)) => crate::quotes::crypto_label(c),
        Some((_, s)) => s.to_string(),
        None => id.to_string(),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub quote: Quote,
    /// Unix seconds.
    pub fetched: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub entries: Vec<Entry>,
    /// Unix seconds of the last fetch, good or not.
    pub attempted: u64,
    /// Unix seconds of the last fetch that brought anything.
    pub updated: u64,
}

impl Board {
    /// Takes a fetch's results: good quotes replace the old ones, failures keep them.
    pub fn merge(&mut self, results: Vec<(String, Result<Quote, String>)>, now: u64) {
        self.attempted = now;
        for (id, r) in results {
            let Ok(quote) = r else { continue };
            self.updated = now;
            let e = Entry {
                id: id.clone(),
                quote,
                fetched: now,
            };
            match self.entries.iter_mut().find(|e| e.id == id) {
                Some(old) => *old = e,
                None => self.entries.push(e),
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Drops symbols no longer configured.
    pub fn retain(&mut self, ids: &[String]) {
        self.entries.retain(|e| ids.contains(&e.id));
    }

    /// The entry missed the last fetch, or is older than `max_age` seconds.
    pub fn stale(&self, e: &Entry, now: u64, max_age: u64) -> bool {
        e.fetched < self.attempted || now.saturating_sub(e.fetched) > max_age
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(label: &str, price: f64) -> Quote {
        Quote {
            label: label.into(),
            price,
            change_pct: Some(1.0),
            series: vec![],
            currency: "usd".into(),
        }
    }

    #[test]
    fn failures_keep_the_last_good_quote() {
        let mut b = Board::default();
        b.merge(
            vec![
                ("s:AAPL".into(), Ok(q("AAPL", 100.0))),
                ("c:bitcoin".into(), Err("x".into())),
            ],
            10,
        );
        assert_eq!(b.entries.len(), 1);
        assert_eq!(b.updated, 10);
        b.merge(vec![("s:AAPL".into(), Err("offline".into()))], 20);
        let e = b.get("s:AAPL").unwrap();
        assert_eq!((e.quote.price, e.fetched), (100.0, 10));
        assert!(b.stale(e, 20, 600), "missed the last fetch");
        assert_eq!((b.attempted, b.updated), (20, 10));
        b.merge(vec![("s:AAPL".into(), Ok(q("AAPL", 101.0)))], 30);
        let e = b.get("s:AAPL").unwrap();
        assert!(!b.stale(e, 30, 600));
        assert!(b.stale(e, 700, 600), "too old");
    }

    #[test]
    fn ids_and_labels() {
        let c = Config::default();
        let ids = ids(&c);
        assert_eq!(ids[0], "s:^GSPC");
        assert_eq!(ids[3], "c:bitcoin");
        assert_eq!(id_label(&ids[3]), "BTC");
        assert_eq!(id_label("s:NVDA"), "NVDA");
        let mut b = Board::default();
        b.merge(
            vec![
                ("s:OLD".into(), Ok(q("OLD", 1.0))),
                ("s:AAPL".into(), Ok(q("AAPL", 1.0))),
            ],
            1,
        );
        b.retain(&ids);
        assert_eq!(b.entries.len(), 1);
    }
}
