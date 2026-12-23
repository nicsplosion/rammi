//! The facts: read once (kernel, host, user, shell, distro), every minute (packages), or
//! each tick (uptime, memory). Each is `None` when it can't be read, and its row shows `–`.

use std::path::Path;

pub const OS_RELEASE: &[&str] = &["/etc/os-release", "/usr/lib/os-release"];
pub const PACMAN: &str = "/var/lib/pacman/local";
pub const DPKG: &str = "/var/lib/dpkg/status";

fn read_line(path: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_string())
}

/// `6.19.14-arch1-1`.
pub fn kernel() -> Option<String> {
    read_line("/proc/sys/kernel/osrelease")
}

pub fn host() -> Option<String> {
    read_line("/proc/sys/kernel/hostname")
}

pub fn user() -> Option<String> {
    ["USER", "LOGNAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
}

/// The login shell's name, `fish`: from the account (`$SHELL` is whatever shell started
/// the box, which needn't be the login shell), else `$SHELL`.
pub fn shell() -> Option<String> {
    let uid = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|t| uid_in(&t));
    let from_passwd = uid.and_then(|uid| {
        let text = std::fs::read_to_string("/etc/passwd").ok()?;
        login_shell(&text, uid)
    });
    let path = from_passwd.or_else(|| std::env::var("SHELL").ok())?;
    let name = Path::new(&path).file_name()?.to_str()?;
    (!name.is_empty()).then(|| name.to_string())
}

/// The real uid from `/proc/self/status`.
pub fn uid_in(status: &str) -> Option<u32> {
    let line = status.lines().find(|l| l.starts_with("Uid:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

/// The shell field of `uid`'s line in passwd text.
pub fn login_shell(passwd: &str, uid: u32) -> Option<String> {
    passwd.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() >= 7 && f[2].parse() == Ok(uid) && !f[6].is_empty()).then(|| f[6].to_string())
    })
}

/// `PRETTY_NAME` (else `NAME`) from os-release text.
pub fn distro_in(text: &str) -> Option<String> {
    let get = |key: &str| {
        text.lines().find_map(|l| {
            let v = l.strip_prefix(key)?.strip_prefix('=')?;
            let v = v.trim().trim_matches('"').trim();
            (!v.is_empty()).then(|| v.to_string())
        })
    };
    get("PRETTY_NAME").or_else(|| get("NAME"))
}

pub fn distro() -> Option<String> {
    OS_RELEASE
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| distro_in(&t))
}

/// Installed packages: pacman's database (a directory per package), else dpkg's status
/// file. Other package managers aren't counted.
pub fn packages() -> Option<usize> {
    pacman_count(Path::new(PACMAN)).or_else(|| {
        let text = std::fs::read_to_string(DPKG).ok()?;
        Some(dpkg_count(&text))
    })
}

pub fn pacman_count(dir: &Path) -> Option<usize> {
    let entries = std::fs::read_dir(dir).ok()?;
    Some(
        entries
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .count(),
    )
}

pub fn dpkg_count(status: &str) -> usize {
    status
        .lines()
        .filter(|l| l.starts_with("Status:") && l.ends_with(" installed"))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distro_from_os_release() {
        let text = "NAME=\"Arch Linux\"\nPRETTY_NAME=\"Arch Linux\"\nID=arch\n";
        assert_eq!(distro_in(text).as_deref(), Some("Arch Linux"));
        assert_eq!(distro_in("NAME=Debian\n").as_deref(), Some("Debian"));
        assert_eq!(
            distro_in("PRETTY_NAME=\"\"\nNAME=box\n").as_deref(),
            Some("box")
        );
        assert_eq!(distro_in("ID=x\n"), None);
    }

    #[test]
    fn login_shell_from_passwd() {
        let passwd =
            "root:x:0:0::/root:/bin/bash\nalex:x:1000:1000:Alex:/home/alex:/usr/bin/fish\n";
        assert_eq!(login_shell(passwd, 1000).as_deref(), Some("/usr/bin/fish"));
        assert_eq!(login_shell(passwd, 1001), None);
        assert_eq!(
            uid_in("Name:\tx\nUid:\t1000\t1000\t1000\t1000\n"),
            Some(1000)
        );
    }

    #[test]
    fn package_counts() {
        let dir = std::env::temp_dir().join(format!("systm-pacman-{}", std::process::id()));
        for p in ["bash-5.2-1", "fish-4.0-1"] {
            std::fs::create_dir_all(dir.join(p)).unwrap();
        }
        std::fs::write(dir.join("ALPM_DB_VERSION"), "9\n").unwrap();
        assert_eq!(pacman_count(&dir), Some(2), "directories only");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(pacman_count(Path::new("/nonexistent/pacman")), None);
        let status = "Package: a\nStatus: install ok installed\n\nPackage: b\nStatus: deinstall ok config-files\n";
        assert_eq!(dpkg_count(status), 1);
    }
}
