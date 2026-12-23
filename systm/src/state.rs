//! Small state files for `--status`, in `$XDG_RUNTIME_DIR/systm/`: a counter reading kept
//! from one call to the next, so a status bar can show the rate or load between its
//! refreshes.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// Older readings than this aren't "since the last call" any more.
pub const STALE: Duration = Duration::from_secs(60);

/// `$XDG_RUNTIME_DIR/systm/<name>`.
pub fn path(name: &str) -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("systm")
        .join(name)
}

/// The file's text and how long ago it was written; `None` when missing or stale.
pub fn load(path: &Path) -> Option<(String, Duration)> {
    let age = std::fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .elapsed()
        .ok()?;
    if age > STALE {
        return None;
    }
    Some((std::fs::read_to_string(path).ok()?, age))
}

pub fn save(path: &Path, text: &str) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_text_loads_back_fresh() {
        let p = std::env::temp_dir()
            .join(format!("systm-state-{}", std::process::id()))
            .join("x.stat");
        save(&p, "1 2\n");
        let (text, age) = load(&p).unwrap();
        assert_eq!(text, "1 2\n");
        assert!(age < STALE);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
        assert!(load(&p).is_none());
    }
}
