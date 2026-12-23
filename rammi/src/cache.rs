//! An app's cache folder (`$XDG_CACHE_HOME/<app>`), for what `--status` shows without
//! waiting on the network, and the background refresh that keeps it fresh: `--status`
//! starts `<app> --refresh-cache --config <file>` when the cache is stale, and the lock
//! file stops several bars starting one each.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const LOCK: &str = "refresh.lock";

/// `$XDG_CACHE_HOME/<app>`, else `~/.cache/<app>`, else under the temp folder.
pub fn dir(app: &str) -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    base.join(app)
}

/// Unix seconds, for the time a cache was written.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Writes `name` in `dir` (made if missing) whole, then renames it into place, so a
/// reader never sees half a file. The temp file is named for this process: the widget and
/// a `--refresh-cache` run can write at once.
pub fn write(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let tmp = dir.join(format!("{name}.{}.tmp", std::process::id()));
    fs::create_dir_all(dir)?;
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, dir.join(name)).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Starts `<this program> --refresh-cache --config <config_path>` in the background, in
/// its own process group, unless one started less than `lock` ago.
pub fn refresh_in_background(app: &str, lock: Duration, config_path: &Path) {
    let file = dir(app).join(LOCK);
    let recent = fs::metadata(&file)
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|e| e < lock));
    if recent
        || fs::create_dir_all(dir(app))
            .and_then(|_| fs::write(&file, ""))
            .is_err()
    {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    use std::os::unix::process::CommandExt;
    let _ = Command::new(exe)
        .arg("--refresh-cache")
        .arg("--config")
        .arg(config_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
}

/// Ends a `--refresh-cache` run: the next stale `--status` may start another at once.
pub fn refresh_done(app: &str) {
    let _ = fs::remove_file(dir(app).join(LOCK));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_whole_files_and_reads_them_back() {
        let dir = std::env::temp_dir().join(format!("rammi-cache-test-{}", std::process::id()));
        write(&dir, "a.json", b"{}").unwrap();
        write(&dir, "a.json", b"[1]").unwrap();
        assert_eq!(fs::read(dir.join("a.json")).unwrap(), b"[1]");
        let left: Vec<_> = fs::read_dir(&dir).unwrap().collect();
        assert_eq!(left.len(), 1, "no temp files left");
        fs::remove_dir_all(&dir).unwrap();
    }
}
