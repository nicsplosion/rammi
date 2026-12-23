//! The last weather fetched, kept in `$XDG_CACHE_HOME/vedr/weather.json` for `--status`,
//! which mustn't wait on the network. Any running vedr writes it; `--status` starts a
//! background refresh when it's stale.

use std::fs;
use std::time::Duration;

use rammi::cache::{self, now};
use serde::{Deserialize, Serialize};

use crate::config::{APP, WeatherConfig};
use crate::weather::Weather;

/// A refresh started this recently is still under way; don't start another.
pub const REFRESH_LOCK: Duration = Duration::from_secs(60);

#[derive(Serialize, Deserialize)]
struct Cached {
    /// The settings it was fetched for.
    key: String,
    /// Unix seconds.
    fetched: u64,
    weather: Weather,
}

fn key(cfg: &WeatherConfig) -> String {
    format!(
        "{}|{}|{}|{}",
        cfg.source.name(),
        cfg.place_text(),
        cfg.units.temp(),
        cfg.command
    )
}

pub fn save(cfg: &WeatherConfig, weather: &Weather) {
    let c = Cached {
        key: key(cfg),
        fetched: now(),
        weather: weather.clone(),
    };
    let bytes = serde_json::to_vec(&c).unwrap_or_default();
    let _ = cache::write(&cache::dir(APP), "weather.json", &bytes);
}

/// The cached weather for these settings and its age.
pub fn load(cfg: &WeatherConfig) -> Option<(Weather, Duration)> {
    let c: Cached =
        serde_json::from_slice(&fs::read(cache::dir(APP).join("weather.json")).ok()?).ok()?;
    (c.key == key(cfg)).then(|| {
        (
            c.weather,
            Duration::from_secs(now().saturating_sub(c.fetched)),
        )
    })
}

/// Fetches now and caches the result (`--refresh-cache`).
pub fn refresh(cfg: &WeatherConfig) -> Result<(), String> {
    let result = crate::weather::fetch_now(cfg).map(|w| save(cfg, &w));
    cache::refresh_done(APP);
    result
}

/// Starts `vedr --refresh-cache` in the background, unless one started recently.
pub fn refresh_in_background(config_path: &std::path::Path) {
    cache::refresh_in_background(APP, REFRESH_LOCK, config_path);
}
