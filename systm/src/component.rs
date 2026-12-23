//! The boxes systm can show; each runs as its own widget, panel and config file.

use std::fmt;
use std::path::PathBuf;

use clap::ValueEnum;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Component {
    Cpu,
    Mem,
    Net,
    Gpu,
    Battery,
    Disk,
    Info,
}

impl Component {
    #[cfg(test)]
    pub const ALL: &[Component] = &[
        Component::Cpu,
        Component::Mem,
        Component::Net,
        Component::Gpu,
        Component::Battery,
        Component::Disk,
        Component::Info,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Component::Cpu => "cpu",
            Component::Mem => "mem",
            Component::Net => "net",
            Component::Gpu => "gpu",
            Component::Battery => "battery",
            Component::Disk => "disk",
            Component::Info => "info",
        }
    }

    /// kitty's app id for the panel, so window rules can tell the boxes apart.
    pub fn app_id(self) -> String {
        format!("systm-{}", self.name())
    }

    /// `$XDG_CONFIG_HOME/systm/<component>.toml`.
    pub fn config_path(self) -> PathBuf {
        rammi::config::default_path(crate::APP).with_file_name(format!("{}.toml", self.name()))
    }
}

impl fmt::Display for Component {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_component_has_its_own_file() {
        let paths: Vec<_> = Component::ALL.iter().map(|c| c.config_path()).collect();
        assert!(paths[0].ends_with("systm/cpu.toml"), "{:?}", paths[0]);
        assert!(paths[4].ends_with("systm/battery.toml"));
        assert_eq!(Component::Gpu.app_id(), "systm-gpu");
    }
}
