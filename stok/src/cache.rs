//! The last quotes fetched, kept in `$XDG_CACHE_HOME/stok/quotes.json`: the box starts from
//! them, and `--status` (which mustn't wait on the network) reads them. Any running stok
//! writes it; `--status` starts a background refresh when it's stale.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rammi::cache;
pub use rammi::cache::now;
use serde::{Deserialize, Serialize};

use crate::board::Board;
use crate::config::{APP, Config};

/// A refresh started this recently is still under way; don't start another.
const REFRESH_LOCK: Duration = Duration::from_secs(60);

#[derive(Serialize, Deserialize)]
struct Cached {
    /// The crypto currency it was fetched in.
    currency: String,
    board: Board,
}

pub fn save_to(dir: &Path, cfg: &Config, board: &Board) {
    let c = Cached {
        currency: cfg.currency.clone(),
        board: board.clone(),
    };
    let _ = cache::write(
        dir,
        "quotes.json",
        &serde_json::to_vec(&c).unwrap_or_default(),
    );
}

/// The cached quotes of the configured symbols, if fetched in the configured currency.
pub fn load_from(dir: &Path, cfg: &Config) -> Option<Board> {
    let c: Cached = serde_json::from_slice(&fs::read(dir.join("quotes.json")).ok()?).ok()?;
    if c.currency != cfg.currency {
        return None;
    }
    let mut board = c.board;
    board.retain(&crate::board::ids(cfg));
    Some(board)
}

pub fn save(cfg: &Config, board: &Board) {
    save_to(&dir(), cfg, board);
}

pub fn load(cfg: &Config) -> Option<Board> {
    load_from(&dir(), cfg)
}

/// Fetches now, merged into the cached quotes (`--refresh-cache`, `--print`). Returns the
/// board and the errors.
pub fn refresh(cfg: &Config) -> (Board, Vec<String>) {
    let mut board = load(cfg).unwrap_or_default();
    let results = crate::fetch::fetch_all(cfg, &crate::quotes::agent(), &mut Default::default());
    let errors = crate::fetch::errors(&results);
    board.merge(results, now());
    save(cfg, &board);
    cache::refresh_done(APP);
    (board, errors)
}

/// The cache folder, `$XDG_CACHE_HOME/stok`.
pub fn dir() -> PathBuf {
    cache::dir(APP)
}

/// Starts `stok --refresh-cache` in the background, unless one started recently.
pub fn refresh_in_background(config_path: &Path) {
    cache::refresh_in_background(APP, REFRESH_LOCK, config_path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quotes::Quote;

    #[test]
    fn saves_and_loads_for_the_same_currency() {
        let dir = std::env::temp_dir().join(format!("stok-cache-test-{}", std::process::id()));
        let mut cfg = Config::default();
        let mut b = Board::default();
        let q = Quote {
            label: "AAPL".into(),
            price: 1.5,
            change_pct: None,
            series: vec![1.0, 2.0],
            currency: "usd".into(),
        };
        b.merge(
            vec![("s:AAPL".into(), Ok(q.clone())), ("s:GONE".into(), Ok(q))],
            5,
        );
        save_to(&dir, &cfg, &b);
        let back = load_from(&dir, &cfg).unwrap();
        assert_eq!(back.entries.len(), 1, "unconfigured symbols dropped");
        assert_eq!(back.get("s:AAPL").unwrap().quote.series, [1.0, 2.0]);
        assert_eq!(back.updated, 5);
        cfg.currency = "eur".into();
        assert!(load_from(&dir, &cfg).is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
