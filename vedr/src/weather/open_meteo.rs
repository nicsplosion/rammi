//! open-meteo.com: forecast by coordinates, and its geocoding API for place names and
//! postal codes.

use serde::Deserialize;

use super::{Condition, Day, Hour, Now, Weather, parse_time};
use crate::config::Units;

const FORECAST: &str = "https://api.open-meteo.com/v1/forecast";
const GEOCODING: &str = "https://geocoding-api.open-meteo.com/v1/search";

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Deserialize)]
struct Found {
    #[serde(default)]
    results: Vec<Candidate>,
}

#[derive(Clone, Deserialize)]
struct Candidate {
    name: String,
    latitude: f64,
    longitude: f64,
    #[serde(default)]
    admin1: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    country_code: String,
}

/// Looks up `query`: a place name, a postal code, or `name, region` where the region is a
/// state, province, country or US state abbreviation (`Los Angeles, CA`).
pub fn find(agent: &ureq::Agent, query: &str) -> Result<Place, String> {
    let (name, region) = match query.split_once(',') {
        Some((n, r)) => (n.trim(), r.trim()),
        None => (query.trim(), ""),
    };
    let found: Found = agent
        .get(GEOCODING)
        .query("name", name)
        .query("count", "20")
        .call()
        .map_err(|e| format!("place lookup: {e}"))?
        .body_mut()
        .read_json()
        .map_err(|e| format!("place lookup: {e}"))?;
    pick(found.results, region).ok_or_else(|| format!("no place called {query:?}"))
}

fn pick(results: Vec<Candidate>, region: &str) -> Option<Place> {
    let region = region.to_lowercase();
    let state = us_state(&region);
    let matches = |c: &Candidate| {
        region.is_empty()
            || [&c.admin1, &c.country, &c.country_code]
                .iter()
                .any(|f| f.to_lowercase() == region)
            || state.is_some_and(|s| c.country_code == "US" && c.admin1 == s)
    };
    let c = results.into_iter().find(matches)?;
    Some(Place {
        name: c.name,
        latitude: c.latitude,
        longitude: c.longitude,
    })
}

fn us_state(abbr: &str) -> Option<&'static str> {
    const STATES: &[(&str, &str)] = &[
        ("al", "Alabama"),
        ("ak", "Alaska"),
        ("az", "Arizona"),
        ("ar", "Arkansas"),
        ("ca", "California"),
        ("co", "Colorado"),
        ("ct", "Connecticut"),
        ("de", "Delaware"),
        ("dc", "District of Columbia"),
        ("fl", "Florida"),
        ("ga", "Georgia"),
        ("hi", "Hawaii"),
        ("id", "Idaho"),
        ("il", "Illinois"),
        ("in", "Indiana"),
        ("ia", "Iowa"),
        ("ks", "Kansas"),
        ("ky", "Kentucky"),
        ("la", "Louisiana"),
        ("me", "Maine"),
        ("md", "Maryland"),
        ("ma", "Massachusetts"),
        ("mi", "Michigan"),
        ("mn", "Minnesota"),
        ("ms", "Mississippi"),
        ("mo", "Missouri"),
        ("mt", "Montana"),
        ("ne", "Nebraska"),
        ("nv", "Nevada"),
        ("nh", "New Hampshire"),
        ("nj", "New Jersey"),
        ("nm", "New Mexico"),
        ("ny", "New York"),
        ("nc", "North Carolina"),
        ("nd", "North Dakota"),
        ("oh", "Ohio"),
        ("ok", "Oklahoma"),
        ("or", "Oregon"),
        ("pa", "Pennsylvania"),
        ("ri", "Rhode Island"),
        ("sc", "South Carolina"),
        ("sd", "South Dakota"),
        ("tn", "Tennessee"),
        ("tx", "Texas"),
        ("ut", "Utah"),
        ("vt", "Vermont"),
        ("va", "Virginia"),
        ("wa", "Washington"),
        ("wv", "West Virginia"),
        ("wi", "Wisconsin"),
        ("wy", "Wyoming"),
    ];
    STATES.iter().find(|(a, _)| *a == abbr).map(|(_, s)| *s)
}

#[derive(Deserialize)]
struct Forecast {
    current: Current,
    hourly: Hourly,
    daily: Daily,
}

#[derive(Deserialize)]
struct Current {
    temperature_2m: f64,
    apparent_temperature: Option<f64>,
    relative_humidity_2m: Option<f64>,
    weather_code: Option<u16>,
    wind_speed_10m: Option<f64>,
    is_day: Option<u8>,
}

#[derive(Deserialize)]
struct Hourly {
    time: Vec<String>,
    temperature_2m: Vec<Option<f64>>,
    precipitation_probability: Vec<Option<f64>>,
    weather_code: Vec<Option<u16>>,
}

#[derive(Deserialize)]
struct Daily {
    time: Vec<String>,
    weather_code: Vec<Option<u16>>,
    temperature_2m_max: Vec<Option<f64>>,
    temperature_2m_min: Vec<Option<f64>>,
    precipitation_probability_max: Vec<Option<f64>>,
}

pub fn fetch(agent: &ureq::Agent, place: &Place, units: Units) -> Result<Weather, String> {
    let (temp, wind) = match units {
        Units::Imperial => ("fahrenheit", "mph"),
        Units::Metric => ("celsius", "kmh"),
    };
    let f: Forecast = agent
        .get(FORECAST)
        .query("latitude", place.latitude.to_string())
        .query("longitude", place.longitude.to_string())
        .query(
            "current",
            "temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,is_day",
        )
        .query("hourly", "temperature_2m,precipitation_probability,weather_code")
        .query(
            "daily",
            "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max",
        )
        .query("temperature_unit", temp)
        .query("wind_speed_unit", wind)
        .query("timezone", "auto")
        .query("forecast_days", "7")
        .query("forecast_hours", "24")
        .call()
        .map_err(|e| format!("open-meteo: {e}"))?
        .body_mut()
        .read_json()
        .map_err(|e| format!("open-meteo: {e}"))?;
    Ok(convert(f, &place.name))
}

fn convert(f: Forecast, place: &str) -> Weather {
    let c = f.current;
    let code = c.weather_code.unwrap_or(3);
    let hours = f
        .hourly
        .time
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            Some(Hour {
                time: parse_time(t)?,
                temp: (*f.hourly.temperature_2m.get(i)?)?,
                precip: f.hourly.precipitation_probability.get(i).copied().flatten(),
                condition: condition(f.hourly.weather_code.get(i).copied().flatten().unwrap_or(3)),
            })
        })
        .collect();
    let d = f.daily;
    let days = d
        .time
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            Some(Day {
                date: chrono::NaiveDate::parse_from_str(t, "%Y-%m-%d").ok()?,
                high: (*d.temperature_2m_max.get(i)?)?,
                low: (*d.temperature_2m_min.get(i)?)?,
                precip: d.precipitation_probability_max.get(i).copied().flatten(),
                condition: condition(d.weather_code.get(i).copied().flatten().unwrap_or(3)),
            })
        })
        .collect();
    Weather {
        place: place.to_string(),
        now: Now {
            temp: c.temperature_2m,
            feels_like: c.apparent_temperature,
            humidity: c.relative_humidity_2m,
            wind: c.wind_speed_10m,
            condition: condition(code),
            description: describe(code).into(),
            is_day: c.is_day != Some(0),
        },
        hours,
        days,
    }
}

/// WMO weather interpretation codes.
fn condition(code: u16) -> Condition {
    match code {
        0 => Condition::Clear,
        1 | 2 => Condition::PartlyCloudy,
        3 => Condition::Cloudy,
        45 | 48 => Condition::Fog,
        51..=55 => Condition::Drizzle,
        56 | 57 | 66 | 67 => Condition::Sleet,
        61..=65 | 80..=82 => Condition::Rain,
        71..=77 | 85 | 86 => Condition::Snow,
        95..=99 => Condition::Thunder,
        _ => Condition::Cloudy,
    }
}

fn describe(code: u16) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mainly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 => "Fog",
        48 => "Freezing fog",
        51 => "Light drizzle",
        53 => "Drizzle",
        55 => "Heavy drizzle",
        56 | 57 => "Freezing drizzle",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        66 | 67 => "Freezing rain",
        71 => "Light snow",
        73 => "Snow",
        75 => "Heavy snow",
        77 => "Snow grains",
        80 => "Light showers",
        81 => "Showers",
        82 => "Heavy showers",
        85 | 86 => "Snow showers",
        95 => "Thunderstorm",
        96 | 99 => "Thunderstorm, hail",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"current":{"time":"2026-12-19T20:45","temperature_2m":32.4,
        "apparent_temperature":23.0,"relative_humidity_2m":46,"weather_code":2,
        "wind_speed_10m":8.4,"is_day":0},
        "hourly":{"time":["2026-12-19T20:00","2026-12-19T21:00"],"temperature_2m":[33.6,null],
        "precipitation_probability":[0,5],"weather_code":[1,61]},
        "daily":{"time":["2026-12-19","2026-12-20"],"weather_code":[3,73],
        "temperature_2m_max":[40.1,35.0],"temperature_2m_min":[28.2,27.0],
        "precipitation_probability_max":[2,null]}}"#;

    #[test]
    fn converts_a_forecast() {
        let f: Forecast = serde_json::from_str(SAMPLE).unwrap();
        let w = convert(f, "New York");
        assert_eq!(w.place, "New York");
        assert_eq!(w.now.temp, 32.4);
        assert_eq!(w.now.condition, Condition::PartlyCloudy);
        assert_eq!(w.now.description, "Partly cloudy");
        assert!(!w.now.is_day);
        assert_eq!(w.hours.len(), 1, "hours without a temperature are dropped");
        assert_eq!(w.days[1].condition, Condition::Snow);
        assert_eq!(w.days[1].precip, None);
    }

    fn candidate(name: &str, admin1: &str, cc: &str) -> Candidate {
        Candidate {
            name: name.into(),
            latitude: 1.0,
            longitude: 2.0,
            admin1: admin1.into(),
            country: String::new(),
            country_code: cc.into(),
        }
    }

    #[test]
    fn picks_the_place_in_the_named_region() {
        let results = || {
            vec![
                candidate("Los Angeles", "California", "US"),
                candidate("Los Angeles", "Biobío", "CL"),
                candidate("Los Angeles", "Texas", "US"),
            ]
        };
        assert_eq!(pick(results(), "").unwrap().name, "Los Angeles");
        let tx = pick(vec![candidate("Los Angeles", "Texas", "US")], "tx");
        assert!(tx.is_some());
        let found = pick(results(), "ca").map(|p| p.latitude);
        assert_eq!(found, Some(1.0));
        assert!(pick(results(), "Oregon").is_none());
        assert!(pick(results(), "texas").is_some());
    }
}
