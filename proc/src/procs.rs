//! Processes from `/proc`. A sample reads every `/proc/<pid>/stat` and `/proc/stat`'s CPU
//! total; a process's owner and command line are read once (they don't change without an
//! exec, which changes its name too). CPU % is the time a process ran between two samples
//! over the time all CPUs had, as btop computes it: of the whole machine, or of one core
//! like top.
//!
//! The stat parsing and the reused-pid check started as a copy of systm's `procs.rs`.

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub const PROC: &str = "/proc";
pub const PASSWD: &str = "/etc/passwd";

/// One `/proc/<pid>/stat` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stat {
    pub comm: String,
    pub state: char,
    pub ppid: u32,
    /// utime + stime, jiffies.
    pub ticks: u64,
    pub threads: u32,
    /// Start time, jiffies after boot; tells a reused pid from the old process.
    pub start: u64,
    /// Resident set, pages.
    pub rss: u64,
}

/// The command can hold spaces and parentheses, so the fields are counted from the last
/// `)`: `rest[i]` is field `i + 3` of proc(5).
pub fn parse_stat(text: &str) -> Option<Stat> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?.to_string();
    let rest: Vec<&str> = text.get(close + 1..)?.split_ascii_whitespace().collect();
    let num = |i: usize| rest.get(i).and_then(|w| w.parse::<u64>().ok());
    Some(Stat {
        comm,
        state: rest.first()?.chars().next()?,
        ppid: num(1)? as u32,
        ticks: num(11)? + num(12)?,
        threads: num(17).unwrap_or(1) as u32,
        start: num(19)?,
        rss: num(21).unwrap_or(0),
    })
}

/// `/proc/stat`'s `cpu` line summed (guest time is already in user and nice), and how many
/// `cpuN` lines follow it.
pub fn parse_cpu_total(text: &str) -> Option<(u64, usize)> {
    let mut lines = text.lines();
    let first = lines.next()?;
    let mut words = first.split_ascii_whitespace();
    if words.next()? != "cpu" {
        return None;
    }
    let total = words.take(8).filter_map(|w| w.parse::<u64>().ok()).sum();
    let cores = lines
        .take_while(|l| l.starts_with("cpu"))
        .filter(|l| l.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
        .count();
    Some((total, cores.max(1)))
}

/// User names by uid from passwd(5) lines.
pub fn parse_passwd(text: &str) -> HashMap<u32, String> {
    text.lines()
        .filter_map(|l| {
            let mut f = l.split(':');
            let name = f.next()?;
            let uid = f.nth(1)?.parse().ok()?;
            (!name.is_empty()).then(|| (uid, name.to_string()))
        })
        .collect()
}

/// `/proc/<pid>/cmdline`: arguments split by NULs, joined with spaces.
pub fn parse_cmdline(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    text.split('\0')
        .filter(|a| !a.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A process as the list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    /// The command line; a kernel thread's name in brackets, as ps shows it.
    pub cmd: String,
    pub user: String,
    /// The owner's uid: only one's own processes can be signalled.
    pub uid: u32,
    pub threads: u32,
    pub state: char,
    /// Resident memory, bytes.
    pub rss: u64,
    /// CPU % since the last sample (0 on the first).
    pub cpu: f64,
    /// Start time, jiffies after boot: a signal goes only to the process that was shown.
    pub start: u64,
}

/// What is read once per process.
struct Known {
    start: u64,
    comm: String,
    cmd: String,
    uid: u32,
}

/// Samples `/proc` and keeps what the next sample needs: each process's CPU time and the
/// machine's total.
pub struct Sampler {
    root: PathBuf,
    passwd: PathBuf,
    /// pid → (start, ticks) at the last sample.
    prev: HashMap<u32, (u64, u64)>,
    prev_total: Option<u64>,
    known: HashMap<u32, Known>,
    users: HashMap<u32, String>,
    page: u64,
}

impl Default for Sampler {
    fn default() -> Self {
        Sampler::new(Path::new(PROC), Path::new(PASSWD))
    }
}

impl Sampler {
    pub fn new(root: &Path, passwd: &Path) -> Sampler {
        Sampler {
            root: root.to_path_buf(),
            passwd: passwd.to_path_buf(),
            prev: HashMap::new(),
            prev_total: None,
            known: HashMap::new(),
            users: HashMap::new(),
            page: rustix::param::page_size() as u64,
        }
    }

    /// Every process now. `per_core`: CPU % of one core (up to 100 × cores) rather than of
    /// the whole machine.
    pub fn sample(&mut self, per_core: bool) -> Vec<Proc> {
        let cpu = std::fs::read_to_string(self.root.join("stat"))
            .ok()
            .and_then(|t| parse_cpu_total(&t));
        let Ok(dir) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let stats: Vec<(u32, Stat)> = dir
            .flatten()
            .filter_map(|e| {
                let pid: u32 = e.file_name().to_str()?.parse().ok()?;
                let text = std::fs::read_to_string(e.path().join("stat")).ok()?;
                Some((pid, parse_stat(&text)?))
            })
            .collect();

        // The jiffies one core had since the last sample.
        let elapsed = match (cpu, self.prev_total) {
            (Some((total, cores)), Some(prev)) if total > prev => {
                let all = (total - prev) as f64;
                Some(if per_core { all / cores as f64 } else { all })
            }
            _ => None,
        };
        let cap = match cpu {
            Some((_, cores)) if per_core => 100.0 * cores as f64,
            _ => 100.0,
        };
        self.known
            .retain(|pid, _| stats.iter().any(|(p, _)| p == pid));
        let mut out = Vec::with_capacity(stats.len());
        let mut next = HashMap::with_capacity(stats.len());
        for (pid, s) in stats {
            let cpu = match (elapsed, self.prev.get(&pid)) {
                (Some(e), Some(&(start, before))) if start == s.start => {
                    (s.ticks.saturating_sub(before) as f64 / e * 100.0).min(cap)
                }
                _ => 0.0,
            };
            next.insert(pid, (s.start, s.ticks));
            let (cmd, uid) = self.known_for(pid, &s);
            let user = self.user(uid);
            out.push(Proc {
                pid,
                ppid: s.ppid,
                name: s.comm,
                cmd,
                user,
                uid,
                threads: s.threads,
                state: s.state,
                rss: s.rss * self.page,
                cpu,
                start: s.start,
            });
        }
        self.prev = next;
        self.prev_total = cpu.map(|(t, _)| t);
        out
    }

    /// The command line and owner, read on the first sight of the process (or after an
    /// exec renamed it).
    fn known_for(&mut self, pid: u32, s: &Stat) -> (String, u32) {
        let fresh = |k: &Known| k.start == s.start && k.comm == s.comm;
        if let Some(k) = self.known.get(&pid).filter(|k| fresh(k)) {
            return (k.cmd.clone(), k.uid);
        }
        let dir = self.root.join(pid.to_string());
        let raw = std::fs::read(dir.join("cmdline")).unwrap_or_default();
        let cmd = match parse_cmdline(&raw) {
            c if c.is_empty() => format!("[{}]", s.comm),
            c => c,
        };
        let uid = std::fs::metadata(&dir).map(|m| m.uid()).unwrap_or(0);
        self.known.insert(
            pid,
            Known {
                start: s.start,
                comm: s.comm.clone(),
                cmd: cmd.clone(),
                uid,
            },
        );
        (cmd, uid)
    }

    /// The user's name; the passwd file is read again for a uid it didn't have.
    fn user(&mut self, uid: u32) -> String {
        if !self.users.contains_key(&uid) {
            let text = std::fs::read_to_string(&self.passwd).unwrap_or_default();
            self.users = parse_passwd(&text);
            // Remembered as a number so the file isn't read again for it.
            self.users.entry(uid).or_insert_with(|| uid.to_string());
        }
        self.users[&uid].clone()
    }
}

/// Made-up processes for `--sample`: a desktop at work, the same every time.
pub fn sample_list() -> Vec<Proc> {
    let p = |pid: u32, ppid: u32, name: &str, cmd: &str, threads: u32, cpu: f64, mb: u64| Proc {
        pid,
        ppid,
        name: name.into(),
        cmd: cmd.into(),
        user: if pid < 900 { "root" } else { "nicsplosion" }.into(),
        uid: if pid < 900 { 0 } else { 1000 },
        threads,
        state: if cpu > 20.0 { 'R' } else { 'S' },
        rss: mb << 20,
        cpu,
        start: u64::from(pid) * 10,
    };
    vec![
        p(
            1,
            0,
            "systemd",
            "/usr/lib/systemd/systemd --switched-root",
            1,
            0.0,
            14,
        ),
        p(
            412,
            1,
            "systemd-journal",
            "/usr/lib/systemd/systemd-journald",
            1,
            0.1,
            38,
        ),
        p(
            655,
            1,
            "NetworkManager",
            "/usr/bin/NetworkManager --no-daemon",
            4,
            0.0,
            22,
        ),
        p(1203, 1, "pipewire", "/usr/bin/pipewire", 3, 1.2, 31),
        p(
            1260,
            1,
            "kwin_wayland",
            "/usr/bin/kwin_wayland --wayland-fd 6",
            21,
            4.6,
            412,
        ),
        p(1577, 1, "kitty", "kitty", 7, 2.4, 116),
        p(1602, 1577, "fish", "fish", 1, 0.0, 9),
        p(4200, 1602, "cargo", "cargo build --release", 4, 12.0, 80),
        p(
            4310,
            4200,
            "rustc",
            "rustc --crate-name syn --edition=2021",
            9,
            48.2,
            1024,
        ),
        p(
            4311,
            4200,
            "rustc",
            "rustc --crate-name serde_derive",
            6,
            31.5,
            640,
        ),
        p(
            2210,
            1,
            "firefox",
            "/usr/lib/firefox/firefox",
            163,
            0.8,
            795,
        ),
        p(
            2388,
            2210,
            "Web Content",
            "/usr/lib/firefox/firefox -contentproc",
            28,
            3.1,
            344,
        ),
        p(3050, 1, "spotify", "/opt/spotify/spotify", 44, 1.9, 286),
        p(3320, 1, "btop", "btop", 2, 0.6, 12),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pid: u32, comm: &str, ppid: u32, ticks: u64, start: u64, rss: u64) -> String {
        format!(
            "{pid} ({comm}) S {ppid} 2 3 0 -1 4194304 100 0 0 0 {ticks} 0 0 0 20 0 7 0 {start} 1000 {rss}"
        )
    }

    #[test]
    fn parses_odd_command_names() {
        let s = parse_stat(&line(42, "Web Content (x) 1", 7, 150, 777, 50)).unwrap();
        assert_eq!(
            s,
            Stat {
                comm: "Web Content (x) 1".into(),
                state: 'S',
                ppid: 7,
                ticks: 150,
                threads: 7,
                start: 777,
                rss: 50,
            }
        );
        assert!(parse_stat("42 (short) R 1").is_none());
        assert!(parse_stat("").is_none());
    }

    #[test]
    fn parses_the_cpu_total_and_cores() {
        let text = "cpu  10 20 30 400 5 6 7 8 100 200\ncpu0 1 2 3 4 5 6 7 8 0 0\n\
                    cpu1 1 2 3 4 5 6 7 8 0 0\nintr 1 2 3\n";
        assert_eq!(parse_cpu_total(text), Some((486, 2)));
        assert_eq!(parse_cpu_total("intr 1\n"), None);
    }

    #[test]
    fn parses_passwd_and_cmdlines() {
        let users =
            parse_passwd("root:x:0:0::/root:/bin/bash\n# odd\nalex:x:1000:1000::/h:/bin/sh\n");
        assert_eq!(users.get(&0).map(String::as_str), Some("root"));
        assert_eq!(users.get(&1000).map(String::as_str), Some("alex"));
        assert_eq!(users.len(), 2);
        assert_eq!(
            parse_cmdline(b"/usr/bin/kitty\0--single-instance\0\0"),
            "/usr/bin/kitty --single-instance"
        );
        assert_eq!(parse_cmdline(b""), "");
    }

    /// A fake `/proc` under the temp folder.
    struct Fake(PathBuf);

    impl Fake {
        fn new(name: &str) -> Fake {
            let dir = std::env::temp_dir().join(format!("proc-test-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("passwd"), "root:x:0:0::/:/bin/sh\n").unwrap();
            Fake(dir)
        }

        fn total(&self, jiffies: u64) {
            let text = format!("cpu  {jiffies} 0 0 0 0 0 0 0\ncpu0 0\ncpu1 0\ncpu2 0\ncpu3 0\n");
            std::fs::write(self.0.join("stat"), text).unwrap();
        }

        fn process(&self, pid: u32, comm: &str, ticks: u64, start: u64, cmdline: &[u8]) {
            let dir = self.0.join(pid.to_string());
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("stat"), line(pid, comm, 1, ticks, start, 3)).unwrap();
            std::fs::write(dir.join("cmdline"), cmdline).unwrap();
        }

        fn sampler(&self) -> Sampler {
            Sampler::new(&self.0, &self.0.join("passwd"))
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn by_pid(procs: &[Proc], pid: u32) -> &Proc {
        procs.iter().find(|p| p.pid == pid).unwrap()
    }

    #[test]
    fn cpu_is_the_share_between_two_samples() {
        let f = Fake::new("cpu");
        f.total(1000);
        f.process(10, "make", 100, 5, b"make\0-j4\0");
        f.process(11, "kworker/0:1", 0, 5, b"");
        f.process(12, "old", 0, 5, b"old\0");
        let mut s = f.sampler();
        let first = s.sample(false);
        assert_eq!(first.len(), 3);
        assert!(
            first.iter().all(|p| p.cpu == 0.0),
            "no CPU % on the first sample"
        );
        assert_eq!(by_pid(&first, 10).cmd, "make -j4");
        assert_eq!(by_pid(&first, 11).cmd, "[kworker/0:1]");
        assert_eq!(by_pid(&first, 10).rss, 3 * s.page);

        // 400 jiffies over 4 cores passed; make ran 100 (a whole core), and pid 12 is a
        // new process now, so its time isn't counted against the old one.
        f.total(1400);
        f.process(10, "make", 200, 5, b"make\0-j4\0");
        f.process(12, "new", 90, 9, b"new\0");
        let all = s.sample(false);
        assert_eq!(by_pid(&all, 10).cpu, 25.0);
        assert_eq!(by_pid(&all, 12).cpu, 0.0);
        assert_eq!(by_pid(&all, 12).cmd, "new", "an exec is read again");

        f.total(1800);
        f.process(10, "make", 300, 5, b"make\0-j4\0");
        let one = s.sample(true);
        assert_eq!(by_pid(&one, 10).cpu, 100.0, "per core: a whole core is 100");
    }

    #[test]
    fn users_by_name_or_number() {
        let f = Fake::new("users");
        let mut s = f.sampler();
        assert_eq!(s.user(0), "root");
        assert_eq!(s.user(4242), "4242");
    }

    #[test]
    fn this_machine_samples() {
        let me = std::process::id();
        let procs = Sampler::default().sample(false);
        let p = procs.iter().find(|p| p.pid == me).expect("this test");
        assert!(
            p.rss > 0 && !p.user.is_empty() && !p.cmd.is_empty(),
            "{p:?}"
        );
    }
}
