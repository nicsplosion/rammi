//! The net box: one interface's download growing up from a centre line and upload down
//! from it (btop's net graph turned into a mirror), each auto-scaled with its scale in the
//! corner; `↓ 12 MB/s ↑ 0.4 MB/s` in the top edge; the interface, its address and the
//! Wi-Fi network in the bottom edge.

pub mod dev;
pub mod info;
pub mod route;
pub mod status;
pub mod widget;

use rammi::color::Rgb;
use serde::{Deserialize, Serialize};

use crate::config::{Config, Part};
use crate::graph::complement;

pub type NetConfig = Config<NetPart>;

/// `interface`'s value for following the default route.
pub const AUTO: &str = "auto";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetPart {
    pub net: NetSettings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetSettings {
    /// `auto`, or an interface name to stay on.
    pub interface: String,
    pub scale: ScaleMode,
    /// A logarithmic scale (1 KB/s to the peak), so small traffic shows its shape beside
    /// bursts; off, linear from zero.
    pub log: bool,
    pub upload: Upload,
    pub info: Info,
}

impl Default for NetSettings {
    fn default() -> Self {
        NetSettings {
            interface: AUTO.to_string(),
            scale: ScaleMode::default(),
            log: true,
            upload: Upload::default(),
            info: Info::default(),
        }
    }
}

impl NetSettings {
    pub fn pinned(&self) -> Option<&str> {
        (self.interface != AUTO && !self.interface.is_empty()).then_some(self.interface.as_str())
    }
}

/// Upload's color beside download's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Upload {
    /// Download's with the hue turned half way round.
    #[default]
    Contrast,
    /// The same, for a theme of one color.
    Match,
}

impl Upload {
    pub const ALL: &[Upload] = &[Upload::Contrast, Upload::Match];

    pub fn name(self) -> &'static str {
        match self {
            Upload::Contrast => "contrast",
            Upload::Match => "match",
        }
    }

    pub fn color(self, download: Rgb) -> Rgb {
        match self {
            Upload::Contrast => complement(download),
            Upload::Match => download,
        }
    }
}

/// How the two halves are scaled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScaleMode {
    /// Each half to its own peak, so a trickle of upload still shows.
    #[default]
    Separate,
    /// Both to the larger peak, so the halves compare.
    Shared,
}

impl ScaleMode {
    pub const ALL: &[ScaleMode] = &[ScaleMode::Separate, ScaleMode::Shared];

    pub fn name(self) -> &'static str {
        match self {
            ScaleMode::Separate => "separate",
            ScaleMode::Shared => "shared",
        }
    }
}

/// The bottom edge: the interface name and address at the left, the Wi-Fi network and
/// signal at the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    pub name: bool,
    pub ip: bool,
    pub wifi: bool,
}

impl Default for Info {
    fn default() -> Self {
        Info {
            name: true,
            ip: false,
            wifi: false,
        }
    }
}

impl Part for NetPart {
    /// medium, large, wide.
    const SIZES: [(u16, u16); 3] = [(46, 8), (60, 14), (80, 10)];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn net_table_round_trips_and_defaults() {
        let mut c = NetConfig::default();
        c.part.net.interface = "wlan0".into();
        c.part.net.info.ip = true;
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(
            text.contains("[net]") && text.contains("interface = \"wlan0\""),
            "{text}"
        );
        assert_eq!(toml::from_str::<NetConfig>(&text).unwrap(), c);
        assert_eq!(c.part.net.pinned(), Some("wlan0"));
        let c: NetConfig = toml::from_str("[net.info]\nwifi = true\n").unwrap();
        let net = &c.part.net;
        assert_eq!(
            (net.pinned(), net.scale, net.info.name, net.info.wifi),
            (None, ScaleMode::Separate, true, true)
        );
    }
}
