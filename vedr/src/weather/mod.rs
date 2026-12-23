//! The weather: one model filled by any source, fetched on a thread of its own.
//!
//! The model is also the JSON a `command` source prints, so it's kept plain:
//!
//! ```json
//! {"place": "Berlin",
//!  "now": {"temp": 41, "feels_like": 36, "humidity": 80, "wind": 9,
//!          "condition": "rain", "description": "Light rain", "is_day": true},
//!  "hours": [{"time": "2026-12-19T15:00", "temp": 41, "precip": 70, "condition": "rain"}],
//!  "days": [{"date": "2026-12-19", "high": 44, "low": 37, "precip": 80, "condition": "rain"}]}
//! ```
//!
//! Numbers are in the configured units; optional fields may be left out.

mod command;
mod open_meteo;
mod wttr;

use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

use crate::config::{Source, WeatherConfig};

/// The fetch error when no place is set: shown as a hint, not as being offline.
pub const NO_LOCATION: &str = "no location set";

/// After a failed fetch, try again this soon.
const RETRY: Duration = Duration::from_secs(5 * 60);
const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Weather {
    #[serde(default)]
    pub place: String,
    pub now: Now,
    #[serde(default)]
    pub hours: Vec<Hour>,
    #[serde(default)]
    pub days: Vec<Day>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Now {
    pub temp: f64,
    pub feels_like: Option<f64>,
    /// Percent.
    pub humidity: Option<f64>,
    pub wind: Option<f64>,
    #[serde(default)]
    pub condition: Condition,
    /// Defaults to the condition's name.
    #[serde(default)]
    pub description: String,
    #[serde(default = "yes")]
    pub is_day: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hour {
    #[serde(with = "minutes")]
    pub time: NaiveDateTime,
    pub temp: f64,
    /// Chance of rain or snow, percent.
    pub precip: Option<f64>,
    #[serde(default)]
    pub condition: Condition,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Day {
    pub date: NaiveDate,
    pub high: f64,
    pub low: f64,
    pub precip: Option<f64>,
    #[serde(default)]
    pub condition: Condition,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    Clear,
    PartlyCloudy,
    #[default]
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Sleet,
    Snow,
    Thunder,
}

impl Condition {
    pub fn name(self) -> &'static str {
        match self {
            Condition::Clear => "Clear",
            Condition::PartlyCloudy => "Partly cloudy",
            Condition::Cloudy => "Cloudy",
            Condition::Fog => "Fog",
            Condition::Drizzle => "Drizzle",
            Condition::Rain => "Rain",
            Condition::Sleet => "Sleet",
            Condition::Snow => "Snow",
            Condition::Thunder => "Thunderstorm",
        }
    }
}

impl Weather {
    /// Fills in what a source may leave out.
    fn tidy(mut self) -> Weather {
        if self.now.description.trim().is_empty() {
            self.now.description = self.now.condition.name().into();
        }
        self.now.description = self.now.description.trim().to_string();
        self
    }
}

/// `2026-12-19T15:00`, with seconds accepted on input.
mod minutes {
    use chrono::NaiveDateTime;
    use serde::{Deserialize, Deserializer, Serializer};

    const FORMAT: &str = "%Y-%m-%dT%H:%M";

    pub fn serialize<S: Serializer>(t: &NaiveDateTime, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&t.format(FORMAT).to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<NaiveDateTime, D::Error> {
        let text = String::deserialize(d)?;
        super::parse_time(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("bad time {text:?}")))
    }
}

pub fn parse_time(text: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S"))
        .ok()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent(concat!("vedr/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// Remembers the coordinates found for a location, so it's looked up once per run.
#[derive(Default)]
struct Places {
    found: Vec<(String, open_meteo::Place)>,
}

fn fetch(cfg: &WeatherConfig, agent: &ureq::Agent, places: &mut Places) -> Result<Weather, String> {
    let location = cfg.location.trim();
    let coords = cfg.latitude.zip(cfg.longitude);
    let w = match cfg.source {
        Source::OpenMeteo => {
            let place = match coords {
                Some((lat, lon)) => open_meteo::Place {
                    name: location.to_string(),
                    latitude: lat,
                    longitude: lon,
                },
                None if location.is_empty() => return Err(NO_LOCATION.into()),
                None => match places.found.iter().find(|(q, _)| q == location) {
                    Some((_, p)) => p.clone(),
                    None => {
                        let p = open_meteo::find(agent, location)?;
                        places.found.push((location.to_string(), p.clone()));
                        p
                    }
                },
            };
            open_meteo::fetch(agent, &place, cfg.units)?
        }
        Source::Wttr => {
            let query = match coords {
                Some((lat, lon)) => format!("{lat},{lon}"),
                None if location.is_empty() => return Err(NO_LOCATION.into()),
                None => location.to_string(),
            };
            wttr::fetch(agent, &query, cfg.units)?
        }
        Source::Command => command::fetch(&cfg.command, TIMEOUT)?,
    };
    Ok(w.tidy())
}

/// One fetch, outside the fetching thread.
pub fn fetch_now(cfg: &WeatherConfig) -> Result<Weather, String> {
    fetch(cfg, &agent(), &mut Places::default())
}

enum Request {
    Refresh,
    Config(WeatherConfig),
}

/// Fetches asked for by hand (a click, `r`) come at most this often.
const MIN_GAP: Duration = Duration::from_secs(30);

/// The fetching thread: fetches at once, then every `refresh_minutes`, and when asked
/// (`MIN_GAP` after the last one at the soonest).
pub struct Fetcher {
    tx: mpsc::Sender<Request>,
}

impl Fetcher {
    /// `report` gets each result.
    pub fn start(
        cfg: WeatherConfig,
        report: impl Fn(Result<Weather, String>) + Send + 'static,
    ) -> Fetcher {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut cfg = cfg;
            let agent = agent();
            let mut places = Places::default();
            loop {
                let started = std::time::Instant::now();
                let result = fetch(&cfg, &agent, &mut places);
                let wait = if result.is_ok() {
                    Duration::from_secs(cfg.refresh_minutes.max(5) as u64 * 60)
                } else {
                    RETRY
                };
                report(result);
                match rx.recv_timeout(wait) {
                    Ok(Request::Refresh) => {
                        thread::sleep(MIN_GAP.saturating_sub(started.elapsed()));
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Ok(Request::Config(c)) => cfg = c,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                // Several changes in a row (cycling a setting) make one fetch.
                while let Ok(r) = rx.try_recv() {
                    if let Request::Config(c) = r {
                        cfg = c;
                    }
                }
            }
        });
        Fetcher { tx }
    }

    pub fn refresh(&self) {
        let _ = self.tx.send(Request::Refresh);
    }

    pub fn reconfigure(&self, cfg: WeatherConfig) {
        let _ = self.tx.send(Request::Config(cfg));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_json_round_trips_and_fills_defaults() {
        let text = r#"{"now": {"temp": 41, "condition": "rain"},
            "hours": [{"time": "2026-12-19T15:00:00", "temp": 41}],
            "days": [{"date": "2026-12-19", "high": 44, "low": 37}]}"#;
        let w: Weather = serde_json::from_str(text).unwrap();
        let w = w.tidy();
        assert_eq!(w.now.description, "Rain");
        assert!(w.now.is_day);
        assert_eq!(w.hours[0].time.format("%H:%M").to_string(), "15:00");
        let back: Weather = serde_json::from_str(&serde_json::to_string(&w).unwrap()).unwrap();
        assert_eq!(back, w);
    }
}
