//! The disk box: a usage meter per mounted filesystem (`root ⣿⣿⣀⣀⣀  5% 89G/1.9T`) and, under
//! them, disk I/O (read + write) as a graph; `r 1.2 MB/s w 30 KB/s` in the top edge.

pub mod mounts;
pub mod status;
pub mod widget;

use serde::{Deserialize, Serialize};

use crate::config::{Config, Part};

pub type DiskConfig = Config<DiskPart>;

/// Space changes slowly and the I/O graph reads well at a second a sample.
pub fn defaults() -> DiskConfig {
    let mut c = DiskConfig::with_place(40, 1240);
    c.interval_ms = 1000;
    c
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiskPart {
    pub disk: DiskSettings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiskSettings {
    /// The I/O graph under the meters (where there's room for it).
    pub io: bool,
}

impl Default for DiskSettings {
    fn default() -> Self {
        DiskSettings { io: true }
    }
}

impl Part for DiskPart {
    /// medium, large, wide.
    const SIZES: [(u16, u16); 3] = [(46, 8), (60, 12), (80, 8)];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_table_round_trips_and_defaults() {
        let mut c = defaults();
        c.part.disk.io = false;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(
            text.contains("[disk]") && text.contains("io = false"),
            "{text}"
        );
        assert_eq!(toml::from_str::<DiskConfig>(&text).unwrap(), c);
        assert!(toml::from_str::<DiskConfig>("").unwrap().part.disk.io);
        assert_eq!((defaults().interval_ms, c.panel_cells()), (1000, (46, 8)));
    }
}
