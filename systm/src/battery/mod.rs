//! The battery box: charge (or watts) as a graph while charging or discharging, a single
//! quiet line when plugged in and full; `87% ↓ 12 W` in the top edge and the time left in
//! the bottom; `no battery` on desktops.

pub mod status;
pub mod supply;
pub mod widget;

use serde::{Deserialize, Serialize};

use crate::config::{Config, Part};

pub type BatteryConfig = Config<BatteryPart>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BatteryPart {
    pub battery: BatterySettings,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BatterySettings {
    pub shows: Shows,
    pub info: Info,
}

/// What the graph shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shows {
    /// Charge %, a sample a minute (the last hour or two across the box).
    #[default]
    Charge,
    /// Watts in or out, every sample, auto-scaled.
    Watts,
}

impl Shows {
    pub const ALL: &[Shows] = &[Shows::Charge, Shows::Watts];

    pub fn name(self) -> &'static str {
        match self {
            Shows::Charge => "charge",
            Shows::Watts => "watts",
        }
    }
}

/// The bottom edge's left: the charger's rating while plugged in, and the battery's
/// health (full of design capacity) and cycle count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    pub adapter: bool,
    pub health: bool,
}

impl Part for BatteryPart {
    /// medium, large, wide.
    const SIZES: [(u16, u16); 3] = [(46, 8), (60, 10), (80, 8)];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_table_round_trips_and_defaults() {
        let mut c = BatteryConfig::default();
        c.part.battery.shows = Shows::Watts;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(
            text.contains("[battery]") && text.contains("shows = \"watts\""),
            "{text}"
        );
        assert_eq!(toml::from_str::<BatteryConfig>(&text).unwrap(), c);
        let c: BatteryConfig = toml::from_str("[battery.info]\nhealth = true\n").unwrap();
        let b = &c.part.battery;
        assert_eq!(
            (b.shows, b.info.health, b.info.adapter),
            (Shows::Charge, true, false)
        );
        assert_eq!(c.panel_cells(), (46, 8));
    }
}
