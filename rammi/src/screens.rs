//! The screens that are connected and on, read from the kernel (`/sys/class/drm`), so it
//! works under any compositor. Connector names (`DP-1`, `DP-2`) can swap between boots,
//! so a place can name a screen by its native resolution instead.

use std::fs;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// Connector name, e.g. `DP-1`, `eDP-1`: what kitty's `--output-name` takes.
    pub name: String,
    /// Native resolution in device px: the largest mode it offers. The mode listed first
    /// (the preferred one) can be lower, e.g. 5120x1440 for a 7680x2160 screen on a dock.
    pub mode: (u32, u32),
}

impl Screen {
    /// The laptop's own panel.
    pub fn builtin(&self) -> bool {
        ["eDP", "LVDS", "DSI"]
            .iter()
            .any(|p| self.name.starts_with(p))
    }

    /// `spec` is `builtin`, a resolution like `7680x2160`, or a connector name.
    pub fn matches(&self, spec: &str) -> bool {
        let spec = spec.trim();
        if spec.eq_ignore_ascii_case("builtin") {
            return self.builtin();
        }
        match parse_mode(spec) {
            Some(mode) => mode == self.mode,
            None => spec == self.name,
        }
    }
}

fn parse_mode(s: &str) -> Option<(u32, u32)> {
    let (w, h) = s.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// Connected screens that are on, in connector order.
pub fn connected() -> Vec<Screen> {
    read(Path::new("/sys/class/drm"))
}

fn read(root: &Path) -> Vec<Screen> {
    let Ok(dir) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<Screen> = dir
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().into_string().ok()?;
            // `card1-DP-1`; plain `card1` and render nodes have no connector part.
            let (_, name) = file.split_once('-')?;
            let path = e.path();
            let get = |f: &str| fs::read_to_string(path.join(f)).unwrap_or_default();
            if get("status").trim() != "connected" || get("enabled").trim() != "enabled" {
                return None;
            }
            let mode = get("modes")
                .lines()
                .filter_map(|l| parse_mode(l.trim()))
                .max_by_key(|&(w, h)| w as u64 * h as u64)?;
            Some(Screen {
                name: name.to_string(),
                mode,
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(name: &str, mode: (u32, u32)) -> Screen {
        Screen {
            name: name.into(),
            mode,
        }
    }

    #[test]
    fn specs_match_by_kind_resolution_or_name() {
        let laptop = screen("eDP-1", (2880, 1920));
        let g9 = screen("DP-2", (7680, 2160));
        assert!(laptop.matches("builtin") && !g9.matches("builtin"));
        assert!(g9.matches("7680x2160") && !laptop.matches("7680x2160"));
        assert!(g9.matches("DP-2") && !g9.matches("DP-1"));
    }

    #[test]
    fn reads_connected_screens_that_are_on() {
        let root = std::env::temp_dir().join(format!("rammi-drm-{}", std::process::id()));
        let conn = |name: &str, status: &str, enabled: &str, modes: &str| {
            let d = root.join(name);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("status"), status).unwrap();
            fs::write(d.join("enabled"), enabled).unwrap();
            fs::write(d.join("modes"), modes).unwrap();
        };
        conn("card1-eDP-1", "connected\n", "disabled\n", "2880x1920\n");
        conn(
            "card1-DP-2",
            "connected\n",
            "enabled\n",
            "5120x1440\n3840x2160\n7680x2160\n1920x1080\n",
        );
        conn("card1-DP-1", "disconnected\n", "disabled\n", "");
        fs::create_dir_all(root.join("card1")).unwrap();
        assert_eq!(read(&root), vec![screen("DP-2", (7680, 2160))]);
        fs::remove_dir_all(&root).unwrap();
    }
}
