//! `/sys/class/power_supply`: the system battery (type Battery, not a device's like a
//! mouse's, scope Device), whether a charger is plugged in (Mains or USB-C online), and
//! the numbers for charge, watts and time left.
//!
//! Drivers report either energy (µWh, `energy_*`, `power_now` µW) or charge (µAh,
//! `charge_*`, `current_now` µA, times `voltage_now` µV for watts); either may be missing.

use std::collections::HashMap;
use std::path::Path;

pub const DIR: &str = "/sys/class/power_supply";

/// A supply's `uevent`, keys without `POWER_SUPPLY_`, lowercase.
pub type Fields = HashMap<String, String>;

pub fn parse_uevent(text: &str) -> Fields {
    text.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            Some((
                k.strip_prefix("POWER_SUPPLY_")?.to_lowercase(),
                v.trim().to_string(),
            ))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    Charging,
    Discharging,
    Full,
    /// Plugged in but held (at a charge limit, or the firmware's choice).
    NotCharging,
    #[default]
    Unknown,
}

impl State {
    fn parse(s: &str) -> State {
        match s {
            "Charging" => State::Charging,
            "Discharging" => State::Discharging,
            "Full" => State::Full,
            "Not charging" => State::NotCharging,
            _ => State::Unknown,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Battery {
    pub name: String,
    pub state: State,
    /// 0-100.
    pub percent: f64,
    /// Watts flowing in or out (a magnitude); `None` when the driver gives neither power
    /// nor current.
    pub watts: Option<f64>,
    /// Wh now and when full, for time estimates.
    pub wh_now: Option<f64>,
    pub wh_full: Option<f64>,
    /// `charge_control_end_threshold`, %.
    pub limit: Option<u8>,
    /// Full capacity of the design capacity, %.
    pub health: Option<f64>,
    pub cycles: Option<u32>,
}

fn num(f: &Fields, k: &str) -> Option<f64> {
    f.get(k)?.parse().ok()
}

impl Battery {
    /// `None` unless `f` is a present system battery.
    pub fn from_fields(f: &Fields, limit: Option<u8>) -> Option<Battery> {
        if f.get("type").map(String::as_str) != Some("Battery")
            || f.get("scope").is_some_and(|s| s == "Device")
            || f.get("present").is_some_and(|p| p == "0")
        {
            return None;
        }
        let volts = num(f, "voltage_now")
            .map(|uv| uv / 1e6)
            .filter(|&v| v > 0.0);
        let wh = |e: &str, c: &str| {
            num(f, e)
                .map(|uwh| uwh / 1e6)
                .or_else(|| Some(num(f, c)? / 1e6 * volts?))
        };
        let wh_now = wh("energy_now", "charge_now");
        let wh_full = wh("energy_full", "charge_full");
        let wh_design = wh("energy_full_design", "charge_full_design");
        let percent = num(f, "capacity")
            .or_else(|| Some(wh_now? / wh_full.filter(|&w| w > 0.0)? * 100.0))?
            .clamp(0.0, 100.0);
        let watts = num(f, "power_now")
            .map(|uw| uw.abs() / 1e6)
            .or_else(|| Some(num(f, "current_now")?.abs() / 1e6 * volts?));
        Some(Battery {
            name: f.get("name").cloned().unwrap_or_default(),
            state: State::parse(f.get("status").map(String::as_str).unwrap_or("")),
            percent,
            watts,
            wh_now,
            wh_full,
            limit: limit.filter(|&l| l > 0 && l < 100),
            health: wh_full
                .zip(wh_design.filter(|&d| d > 0.0))
                .map(|(full, design)| full / design * 100.0),
            cycles: num(f, "cycle_count").map(|c| c as u32).filter(|&c| c > 0),
        })
    }

    /// Plugged in and not charging: nothing to watch.
    pub fn idle(&self) -> bool {
        matches!(self.state, State::Full | State::NotCharging)
            || (self.state != State::Discharging && self.watts.is_some_and(|w| w < 0.5))
    }
}

/// A charger is plugged in: any Mains or USB supply online.
pub fn on_ac(supplies: &[Fields]) -> bool {
    supplies.iter().any(|f| {
        f.get("type")
            .is_some_and(|t| t == "Mains" || t.starts_with("USB"))
            && f.get("online").is_some_and(|o| o == "1")
    })
}

/// The online USB-C charger's rating, W (`voltage_max` × `current_max`).
pub fn adapter_watts(supplies: &[Fields]) -> Option<f64> {
    supplies
        .iter()
        .filter(|f| f.get("type").is_some_and(|t| t.starts_with("USB")))
        .filter(|f| f.get("online").is_some_and(|o| o == "1"))
        .filter_map(|f| Some(num(f, "voltage_max")? / 1e6 * num(f, "current_max")? / 1e6))
        .filter(|&w| w > 0.0)
        .reduce(f64::max)
}

/// Seconds until empty (discharging) or until full or the charge limit (charging), at
/// `watts`; `None` when it can't be told or doesn't apply.
pub fn time_left(b: &Battery, watts: f64) -> Option<f64> {
    if watts < 0.1 {
        return None;
    }
    let now = b.wh_now?;
    let hours = match b.state {
        State::Discharging => now / watts,
        State::Charging => {
            let target = b.wh_full? * b.limit.unwrap_or(100) as f64 / 100.0;
            (target - now).max(0.0) / watts
        }
        _ => return None,
    };
    Some(hours * 3600.0)
}

/// Every supply's fields, and the system battery among them.
pub fn read(dir: &Path) -> (Vec<Fields>, Option<Battery>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (Vec::new(), None);
    };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    let mut all = Vec::new();
    let mut battery = None;
    for p in paths {
        let Ok(text) = std::fs::read_to_string(p.join("uevent")) else {
            continue;
        };
        let f = parse_uevent(&text);
        if battery.is_none() {
            let limit = std::fs::read_to_string(p.join("charge_control_end_threshold"))
                .ok()
                .and_then(|t| t.trim().parse().ok());
            battery = Battery::from_fields(&f, limit);
        }
        all.push(f);
    }
    (all, battery)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAT1: &str = "DEVTYPE=power_supply
POWER_SUPPLY_NAME=BAT1
POWER_SUPPLY_TYPE=Battery
POWER_SUPPLY_STATUS=Discharging
POWER_SUPPLY_PRESENT=1
POWER_SUPPLY_CYCLE_COUNT=3
POWER_SUPPLY_VOLTAGE_NOW=17915000
POWER_SUPPLY_CURRENT_NOW=700000
POWER_SUPPLY_CHARGE_FULL_DESIGN=4640000
POWER_SUPPLY_CHARGE_FULL=4775000
POWER_SUPPLY_CHARGE_NOW=2387500
POWER_SUPPLY_CAPACITY=50
";

    const MOUSE: &str = "POWER_SUPPLY_NAME=hidpp_battery_7
POWER_SUPPLY_TYPE=Battery
POWER_SUPPLY_STATUS=Discharging
POWER_SUPPLY_CAPACITY=50
POWER_SUPPLY_SCOPE=Device
";

    const USBC: &str = "POWER_SUPPLY_NAME=ucsi-source-psy-USBC000:004
POWER_SUPPLY_TYPE=USB
POWER_SUPPLY_ONLINE=1
POWER_SUPPLY_VOLTAGE_MAX=20000000
POWER_SUPPLY_CURRENT_MAX=4500000
";

    fn bat(text: &str) -> Option<Battery> {
        Battery::from_fields(&parse_uevent(text), None)
    }

    #[test]
    fn charge_based_battery() {
        let b = bat(BAT1).unwrap();
        assert_eq!(
            (b.name.as_str(), b.state, b.percent),
            ("BAT1", State::Discharging, 50.0)
        );
        assert!((b.watts.unwrap() - 12.54).abs() < 0.01, "{:?}", b.watts);
        assert!((b.wh_full.unwrap() - 85.54).abs() < 0.01);
        assert!((b.health.unwrap() - 102.9).abs() < 0.1);
        assert_eq!(b.cycles, Some(3));
        assert!(!b.idle());
    }

    #[test]
    fn energy_based_battery_without_capacity() {
        let text = "POWER_SUPPLY_TYPE=Battery
POWER_SUPPLY_STATUS=Charging
POWER_SUPPLY_ENERGY_NOW=30000000
POWER_SUPPLY_ENERGY_FULL=60000000
POWER_SUPPLY_POWER_NOW=-25000000
";
        let b = bat(text).unwrap();
        assert_eq!(
            (b.percent, b.watts, b.health, b.cycles),
            (50.0, Some(25.0), None, None)
        );
        assert_eq!(b.state, State::Charging);
    }

    #[test]
    fn missing_fields() {
        assert!(bat(MOUSE).is_none(), "a mouse isn't the system battery");
        assert!(bat(USBC).is_none());
        assert!(
            bat("POWER_SUPPLY_TYPE=Battery\nPOWER_SUPPLY_PRESENT=0\nPOWER_SUPPLY_CAPACITY=5\n")
                .is_none()
        );
        assert!(
            bat("POWER_SUPPLY_TYPE=Battery\n").is_none(),
            "no charge at all"
        );
        let b = bat(
            "POWER_SUPPLY_TYPE=Battery\nPOWER_SUPPLY_CAPACITY=80\nPOWER_SUPPLY_CURRENT_NOW=1000\n",
        )
        .unwrap();
        assert_eq!(
            (b.percent, b.watts, b.wh_now, b.state),
            (80.0, None, None, State::Unknown),
            "current without voltage"
        );
        assert_eq!(time_left(&b, 10.0), None);
        let b = Battery::from_fields(&parse_uevent(BAT1), Some(100)).unwrap();
        assert_eq!(b.limit, None, "100% is no limit");
    }

    #[test]
    fn idle_on_ac() {
        let full = BAT1
            .replace("Discharging", "Not charging")
            .replace("700000", "0");
        assert!(bat(&full).unwrap().idle());
        let trickle = BAT1
            .replace("Discharging", "Charging")
            .replace("700000", "10000");
        assert!(bat(&trickle).unwrap().idle(), "0.2 W: as good as full");
    }

    #[test]
    fn chargers() {
        let all = [parse_uevent(USBC), parse_uevent(MOUSE)];
        assert!(on_ac(&all));
        assert_eq!(adapter_watts(&all), Some(90.0));
        let offline = [parse_uevent(&USBC.replace("ONLINE=1", "ONLINE=0"))];
        assert!(!on_ac(&offline) && adapter_watts(&offline).is_none());
        assert!(on_ac(&[parse_uevent(
            "POWER_SUPPLY_TYPE=Mains\nPOWER_SUPPLY_ONLINE=1\n"
        )]));
    }

    #[test]
    fn time_left_estimates() {
        let mut b = Battery {
            state: State::Discharging,
            wh_now: Some(40.0),
            wh_full: Some(80.0),
            ..Battery::default()
        };
        assert_eq!(time_left(&b, 10.0), Some(4.0 * 3600.0));
        assert_eq!(time_left(&b, 0.0), None);
        b.state = State::Charging;
        assert_eq!(time_left(&b, 20.0), Some(2.0 * 3600.0), "to full");
        b.limit = Some(80);
        assert_eq!(time_left(&b, 12.0), Some(2.0 * 3600.0), "to the limit");
        b.wh_now = Some(70.0);
        assert_eq!(time_left(&b, 12.0), Some(0.0), "past the limit");
        b.state = State::Full;
        assert_eq!(time_left(&b, 12.0), None);
    }

    #[test]
    fn this_machine_reads() {
        let (all, _battery) = read(Path::new(DIR));
        let _ = on_ac(&all);
        assert!(read(Path::new("/nonexistent")).1.is_none());
    }
}
