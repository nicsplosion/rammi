//! wttr.in's JSON (`format=j1`): current conditions, and three days in 3-hour steps.

use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime};
use serde::Deserialize;

use super::{Condition, Day, Hour, Now, Weather};
use crate::config::Units;

#[derive(Deserialize)]
struct Report {
    current_condition: Vec<Current>,
    #[serde(default)]
    nearest_area: Vec<Area>,
    #[serde(default)]
    weather: Vec<WttrDay>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Current {
    #[serde(rename = "temp_F")]
    temp_f: String,
    #[serde(rename = "temp_C")]
    temp_c: String,
    #[serde(rename = "FeelsLikeF")]
    feels_f: String,
    #[serde(rename = "FeelsLikeC")]
    feels_c: String,
    humidity: String,
    weather_code: String,
    #[serde(default)]
    weather_desc: Vec<Text>,
    windspeed_miles: String,
    windspeed_kmph: String,
}

#[derive(Deserialize)]
struct Text {
    value: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Area {
    #[serde(default)]
    area_name: Vec<Text>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WttrDay {
    date: String,
    #[serde(rename = "maxtempF")]
    max_f: String,
    #[serde(rename = "mintempF")]
    min_f: String,
    #[serde(rename = "maxtempC")]
    max_c: String,
    #[serde(rename = "mintempC")]
    min_c: String,
    #[serde(default)]
    astronomy: Vec<Astronomy>,
    #[serde(default)]
    hourly: Vec<WttrHour>,
}

#[derive(Deserialize)]
struct Astronomy {
    sunrise: String,
    sunset: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WttrHour {
    /// "0", "300", ... "2100".
    time: String,
    #[serde(rename = "tempF")]
    temp_f: String,
    #[serde(rename = "tempC")]
    temp_c: String,
    weather_code: String,
    chanceofrain: String,
    chanceofsnow: String,
}

pub fn fetch(agent: &ureq::Agent, location: &str, units: Units) -> Result<Weather, String> {
    let url = format!("https://wttr.in/{}", encode(location));
    let report: Report = agent
        .get(&url)
        .query("format", "j1")
        .call()
        .map_err(|e| format!("wttr.in: {e}"))?
        .body_mut()
        .read_json()
        .map_err(|e| format!("wttr.in: {e}"))?;
    convert(report, units, Local::now().naive_local())
}

/// Percent-encodes a location for the URL path; spaces become `+` as wttr.in expects.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b' ' => "+".to_string(),
            b if b.is_ascii_alphanumeric() || b"-_.,~".contains(&b) => (b as char).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

fn num(s: &str) -> Option<f64> {
    s.trim().parse().ok()
}

/// The larger of two optional numbers.
fn larger(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

fn convert(r: Report, units: Units, now: NaiveDateTime) -> Result<Weather, String> {
    let c = r
        .current_condition
        .into_iter()
        .next()
        .ok_or("wttr.in: no current conditions")?;
    let metric = units == Units::Metric;
    let pick = |f: &str, m: &str| num(if metric { m } else { f });
    let code = c.weather_code.parse().unwrap_or(119);
    let is_day = r
        .weather
        .first()
        .and_then(|d| d.astronomy.first())
        .and_then(|a| Some((clock(&a.sunrise)?, clock(&a.sunset)?)))
        .is_none_or(|(rise, set)| (rise..set).contains(&now.time()));

    let mut hours = Vec::new();
    let mut days = Vec::new();
    for d in &r.weather {
        let Ok(date) = NaiveDate::parse_from_str(&d.date, "%Y-%m-%d") else {
            continue;
        };
        for h in &d.hourly {
            let hhmm: u32 = h.time.parse().unwrap_or(0);
            let Some(t) = NaiveTime::from_hms_opt(hhmm / 100, hhmm % 100, 0) else {
                continue;
            };
            let time = date.and_time(t);
            let (Some(temp), true) = (
                pick(&h.temp_f, &h.temp_c),
                time + chrono::Duration::hours(3) > now,
            ) else {
                continue;
            };
            let precip = larger(num(&h.chanceofrain), num(&h.chanceofsnow));
            hours.push(Hour {
                time,
                temp,
                precip,
                condition: condition(h.weather_code.parse().unwrap_or(119)),
            });
        }
        let worst = d
            .hourly
            .iter()
            .filter_map(|h| h.weather_code.parse().ok())
            .max_by_key(|&c| severity(c));
        if let (Some(high), Some(low)) = (pick(&d.max_f, &d.max_c), pick(&d.min_f, &d.min_c)) {
            days.push(Day {
                date,
                high,
                low,
                precip: d
                    .hourly
                    .iter()
                    .filter_map(|h| larger(num(&h.chanceofrain), num(&h.chanceofsnow)))
                    .reduce(f64::max),
                condition: condition(worst.unwrap_or(119)),
            });
        }
    }
    hours.truncate(9);

    Ok(Weather {
        place: r
            .nearest_area
            .first()
            .and_then(|a| a.area_name.first())
            .map(|t| t.value.clone())
            .unwrap_or_default(),
        now: Now {
            temp: pick(&c.temp_f, &c.temp_c).ok_or("wttr.in: no temperature")?,
            feels_like: pick(&c.feels_f, &c.feels_c),
            humidity: num(&c.humidity),
            wind: pick(&c.windspeed_miles, &c.windspeed_kmph),
            condition: condition(code),
            description: c
                .weather_desc
                .first()
                .map(|t| t.value.clone())
                .unwrap_or_default(),
            is_day,
        },
        hours,
        days,
    })
}

/// "07:01 AM".
fn clock(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%I:%M %p").ok()
}

/// How much a day's condition says about it: rain beats clouds.
fn severity(code: u16) -> u8 {
    match condition(code) {
        Condition::Clear => 0,
        Condition::PartlyCloudy => 1,
        Condition::Cloudy => 2,
        Condition::Fog => 3,
        Condition::Drizzle => 4,
        Condition::Rain => 5,
        Condition::Sleet => 6,
        Condition::Snow => 7,
        Condition::Thunder => 8,
    }
}

/// WorldWeatherOnline codes, which wttr.in uses.
fn condition(code: u16) -> Condition {
    match code {
        113 => Condition::Clear,
        116 => Condition::PartlyCloudy,
        119 | 122 => Condition::Cloudy,
        143 | 248 | 260 => Condition::Fog,
        176 | 263 | 266 | 293 | 296 => Condition::Drizzle,
        299 | 302 | 305 | 308 | 353 | 356 | 359 => Condition::Rain,
        179 | 182 | 185 | 281 | 284 | 311 | 314 | 317 | 320 | 350 | 362 | 365 | 374 | 377 => {
            Condition::Sleet
        }
        227 | 230 | 323 | 326 | 329 | 332 | 335 | 338 | 368 | 371 | 392 | 395 => Condition::Snow,
        200 | 386 | 389 => Condition::Thunder,
        _ => Condition::Cloudy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"current_condition":[{"FeelsLikeC":"1","FeelsLikeF":"33",
        "humidity":"52","temp_C":"3","temp_F":"37","weatherCode":"113",
        "weatherDesc":[{"value":"Clear "}],"windspeedKmph":"8","windspeedMiles":"5"}],
        "nearest_area":[{"areaName":[{"value":"Weehawken"}]}],
        "weather":[{"date":"2026-12-19","maxtempC":"5","maxtempF":"41","mintempC":"-1",
        "mintempF":"30","astronomy":[{"sunrise":"07:15 AM","sunset":"04:32 PM"}],
        "hourly":[{"time":"1800","tempC":"3","tempF":"37","weatherCode":"113",
        "chanceofrain":"0","chanceofsnow":"0"},{"time":"2100","tempC":"2","tempF":"35",
        "weatherCode":"326","chanceofrain":"0","chanceofsnow":"40"}]}]}"#;

    #[test]
    fn converts_a_report() {
        let r: Report = serde_json::from_str(SAMPLE).unwrap();
        let now = NaiveDate::from_ymd_opt(2026, 12, 19)
            .unwrap()
            .and_hms_opt(20, 0, 0)
            .unwrap();
        let w = convert(r, Units::Imperial, now).unwrap();
        assert_eq!(w.place, "Weehawken");
        assert_eq!(w.now.temp, 37.0);
        assert_eq!(w.now.condition, Condition::Clear);
        assert!(!w.now.is_day, "after sunset");
        assert_eq!(w.hours.len(), 2);
        assert_eq!(w.hours[1].precip, Some(40.0));
        assert_eq!(w.days[0].condition, Condition::Snow, "the day's worst hour");
        assert_eq!(w.days[0].low, 30.0);
    }

    #[test]
    fn encodes_locations() {
        assert_eq!(encode("Los Angeles, CA"), "Los+Angeles,+CA");
        assert_eq!(encode("São Paulo"), "S%C3%A3o+Paulo");
    }
}
