//! The widgets' systemd user units (`rammi-<widget>.service`, written by rammi-setup), behind
//! `Systemctl` so tests use a fake; the running widgets, found in `/proc` whether a unit, a
//! panel started by hand or a pane runs them; and starting one.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The widgets rammi-setup knows (its WIDGETS), then a unit per systm box (its BOXES).
const WIDGETS: &[&str] = &[
    "omr", "timi", "vedr", "fregn", "stok", "verk", "blad", "timr", "proc", "kvik", "editor",
];
const BOXES: &[&str] = &["cpu", "mem", "net", "gpu", "disk", "battery", "info"];

/// Every widget name a unit can have: `omr`, …, `systm-cpu`, ….
pub fn known() -> Vec<String> {
    let mut v: Vec<String> = WIDGETS.iter().map(|w| w.to_string()).collect();
    v.extend(BOXES.iter().map(|b| format!("systm-{b}")));
    v
}

pub fn unit(widget: &str) -> String {
    format!("rammi-{widget}.service")
}

/// The widget's own config file under `config_home` (`~/.config`): systm's boxes have
/// one each.
pub fn config_file(config_home: &Path, widget: &str) -> PathBuf {
    match widget.strip_prefix("systm-") {
        Some(b) => config_home.join("systm").join(format!("{b}.toml")),
        None => config_home.join(widget).join("config.toml"),
    }
}

/// Instance `id`'s config file. The first is the widget's own; the others are numbered
/// beside it (`2.toml`; a systm box's, `<box>-2.toml`).
pub fn instance_file(config_home: &Path, widget: &str, id: u32) -> PathBuf {
    let main = config_file(config_home, widget);
    if id <= 1 {
        return main;
    }
    match widget.strip_prefix("systm-") {
        Some(b) => main.with_file_name(format!("{b}-{id}.toml")),
        None => main.with_file_name(format!("{id}.toml")),
    }
}

/// The instance of `widget` that `file` is the config of, if it is one's.
pub fn instance_of(config_home: &Path, widget: &str, file: &Path) -> Option<u32> {
    let main = config_file(config_home, widget);
    if file == main {
        return Some(1);
    }
    if file.parent() != main.parent() {
        return None;
    }
    let stem = file.file_name()?.to_str()?.strip_suffix(".toml")?;
    let n = match widget.strip_prefix("systm-") {
        Some(b) => stem.strip_prefix(b)?.strip_prefix('-')?,
        None => stem,
    };
    n.parse().ok().filter(|n| *n > 1)
}

/// The instances of `widget` that have a config file, in order.
pub fn instance_ids(config_home: &Path, widget: &str) -> Vec<u32> {
    let main = config_file(config_home, widget);
    let mut ids: Vec<u32> = main
        .parent()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| instance_of(config_home, widget, &e.path()))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// What the panel asks of systemd.
pub trait Systemctl {
    /// `systemctl --user show` of `PROPS` for `units`; `None` if it can't run.
    fn show(&self, units: &[String]) -> Option<String>;
    /// `start`, `stop` or `restart` a unit, without waiting for it.
    fn act(&self, verb: &str, unit: &str) -> Result<(), String>;
}

/// No units at all, and none to act on: for `--sample`, which shows only what the config
/// folder holds.
pub struct NoUnits;

impl Systemctl for NoUnits {
    fn show(&self, _: &[String]) -> Option<String> {
        None
    }

    fn act(&self, _: &str, unit: &str) -> Result<(), String> {
        Err(format!("{unit}: not with --sample"))
    }
}

pub const PROPS: &str = "Id,UnitFileState,ActiveState,ControlGroup,MainPID,ExecStart";

/// The real `systemctl --user` (`program` is `systemctl`, or a stand-in).
pub struct Real {
    pub program: PathBuf,
}

impl Systemctl for Real {
    fn show(&self, units: &[String]) -> Option<String> {
        let out = Command::new(&self.program)
            .args(["--user", "show", "-p", PROPS])
            .args(units)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    fn act(&self, verb: &str, unit: &str) -> Result<(), String> {
        let out = Command::new(&self.program)
            .args(["--user", "--no-block", verb, unit])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
}

/// One unit as `systemctl show` describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UnitState {
    pub id: String,
    /// `UnitFileState`: `enabled`, `disabled`, empty when there's no unit.
    pub file_state: String,
    /// `ActiveState`: `active`, `inactive`, `failed`, `activating`, …
    pub active: String,
    /// The unit's cgroup, e.g. `/user.slice/…/app.slice/rammi-omr.service`; empty when
    /// stopped.
    pub cgroup: String,
    pub main_pid: u32,
    /// The binary the unit runs (`ExecStart`'s `path=`).
    pub exec: Option<PathBuf>,
}

impl UnitState {
    /// Starts at login (`enabled`, or `enabled-runtime`).
    pub fn enabled(&self) -> bool {
        self.file_state.starts_with("enabled")
    }

    pub fn running(&self) -> bool {
        matches!(self.active.as_str(), "active" | "activating" | "reloading")
    }
}

/// `systemctl show`'s output: blocks of `Key=value` lines, a blank line between units.
pub fn parse_show(text: &str) -> Vec<UnitState> {
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let mut u = UnitState::default();
        for line in block.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k {
                "Id" => u.id = v.into(),
                "UnitFileState" => u.file_state = v.into(),
                "ActiveState" => u.active = v.into(),
                "ControlGroup" => u.cgroup = v.into(),
                "MainPID" => u.main_pid = v.parse().unwrap_or(0),
                "ExecStart" => u.exec = exec_path(v),
                _ => {}
            }
        }
        if !u.id.is_empty() {
            out.push(u);
        }
    }
    out
}

/// The binary in `systemctl show`'s ExecStart: `{ path=/bin/omr ; argv[]=/bin/omr --panel ; … }`.
fn exec_path(v: &str) -> Option<PathBuf> {
    let rest = v.split_once("path=")?.1;
    let end = rest.find([' ', ';', '}']).unwrap_or(rest.len());
    (end > 0).then(|| PathBuf::from(&rest[..end]))
}

/// A widget, with its unit (`None`: it has none, or systemd couldn't be asked).
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub unit: Option<UnitState>,
}

/// Every known widget but `skip` (this program), each with its unit if it has one.
pub fn all(sc: &dyn Systemctl, skip: &str) -> Vec<Found> {
    let names: Vec<String> = known().into_iter().filter(|n| n != skip).collect();
    let units: Vec<String> = names.iter().map(|n| unit(n)).collect();
    let states = sc.show(&units).map(|t| parse_show(&t)).unwrap_or_default();
    names
        .into_iter()
        .map(|name| {
            let unit = states
                .iter()
                .find(|s| s.id == unit(&name) && !s.file_state.is_empty())
                .cloned();
            Found { name, unit }
        })
        .collect()
}

/// The program that runs `widget` (systm's boxes: `systm`), and the arguments that pick it.
pub fn program(widget: &str) -> (String, Vec<String>) {
    match widget.strip_prefix("systm-") {
        Some(b) => ("systm".to_string(), vec![b.to_string()]),
        None => (widget.to_string(), Vec::new()),
    }
}

/// What the editor asks of a running widget, by signal (rammi's `shell`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    /// Read its files again: colors, and a panel's look (`RELOAD_PANEL`, SIGUSR2).
    Reload,
    /// Start a move of its panel with draga (`ASK_MOVE`, then `OPEN_SETTINGS`).
    Move,
    /// Have its panel follow the pointer until a click drops it (`ASK_PLACE`).
    Place,
    /// End as if closed from its own panel (`ASK_CLOSE`): its launcher doesn't reopen it.
    Close,
    /// Start again where it is and read its whole config (`ASK_RELOAD`).
    Reread,
    /// Light its frame up for a moment, to show which one it is (`ASK_MARK`).
    Mark,
}

impl Ask {
    /// The signal the widget must catch for this, or it would end.
    fn needs(self) -> Option<i32> {
        match self {
            Ask::Reload => Some(rammi::shell::RELOAD_PANEL),
            Ask::Move | Ask::Place | Ask::Close | Ask::Reread | Ask::Mark => {
                Some(rammi::shell::OPEN_SETTINGS)
            }
        }
    }
}

/// Sends the signals, behind a trait so tests never signal a real process.
pub trait Signal {
    fn send(&self, pid: u32, ask: Ask) -> Result<(), String>;
    /// Leaves `word` for `pid` and has it read (`rammi::shell::ask_path`, `OPEN_SETTINGS`).
    fn word(&self, pid: u32, word: &str) -> Result<(), String>;
}

/// The real `kill`.
pub struct Kill;

impl Signal for Kill {
    fn send(&self, pid: u32, ask: Ask) -> Result<(), String> {
        use rustix::process::{Pid, Signal, kill_process};
        let to = i32::try_from(pid)
            .ok()
            .and_then(Pid::from_raw)
            .ok_or("no such process")?;
        let word = match ask {
            Ask::Reload => return kill_process(to, Signal::USR2).map_err(|e| e.to_string()),
            Ask::Move => rammi::shell::ASK_MOVE,
            Ask::Place => rammi::shell::ASK_PLACE,
            Ask::Close => rammi::shell::ASK_CLOSE,
            Ask::Reread => rammi::shell::ASK_RELOAD,
            Ask::Mark => rammi::shell::ASK_MARK,
        };
        self.word(pid, word)
    }

    fn word(&self, pid: u32, word: &str) -> Result<(), String> {
        use rustix::process::{Pid, Signal, kill_process};
        let to = i32::try_from(pid)
            .ok()
            .and_then(Pid::from_raw)
            .ok_or("no such process")?;
        let path = rammi::shell::ask_path(pid);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, word).map_err(|e| e.to_string())?;
        kill_process(to, Signal::USR1).map_err(|e| e.to_string())
    }
}

/// A running widget: its own process, never its kitty or the launcher that opened a panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    pub pid: u32,
    /// Which instance it is, by its config file; `None` on a file that is no instance's
    /// (a test copy): not a widget the editor edits.
    pub id: Option<u32>,
    /// In a kitty panel (started `--in-panel`), else in a terminal or pane.
    pub panel: bool,
}

/// A process running one of the widgets' programs.
#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub pid: u32,
    /// The program's file name.
    pub name: String,
    /// Its arguments, without the program.
    pub args: Vec<String>,
}

/// The running copies of `widget` among `scan`: processes of its program (a systm box:
/// with the box's name among the arguments) that aren't opening a panel (`--panel`, which
/// waits on kitty) or serving settings rows, each with the instance its `--config` makes
/// it; `other` numbers a file that is no instance's own (`None`: left out of instances).
pub fn pick(
    scan: &[Process],
    widget: &str,
    config_home: &Path,
    other: &mut dyn FnMut(&Path) -> Option<u32>,
) -> Vec<Instance> {
    let (program, picks) = program(widget);
    scan.iter()
        .filter(|p| {
            let has = |word: &str| p.args.iter().any(|a| a == word);
            p.name == program
                && !has("--panel")
                && !has("--settings-serve")
                && picks.iter().all(|a| has(a))
        })
        .map(|p| {
            let given = p
                .args
                .iter()
                .position(|a| a == "--config")
                .and_then(|i| p.args.get(i + 1));
            Instance {
                pid: p.pid,
                id: match given {
                    Some(g) => instance_of(config_home, widget, Path::new(g))
                        .or_else(|| other(Path::new(g))),
                    None => Some(1),
                },
                panel: p.args.iter().any(|a| a == "--in-panel"),
            }
        })
        .collect()
}

/// Where processes are listed (`/proc`, or a test folder), whose count, and how they're
/// signalled.
pub struct Procs {
    pub proc: PathBuf,
    /// Only this user's processes (`None`: any, for tests).
    pub uid: Option<u32>,
    pub signal: Box<dyn Signal>,
}

impl Default for Procs {
    fn default() -> Self {
        Procs {
            proc: "/proc".into(),
            uid: Some(rustix::process::getuid().as_raw()),
            signal: Box::new(Kill),
        }
    }
}

impl Procs {
    /// This user's processes that run a widget's program (never this one), for `pick`.
    pub fn scan(&self) -> Vec<Process> {
        let programs: Vec<String> = known().iter().map(|w| program(w).0).collect();
        let own = std::process::id();
        let Ok(dir) = std::fs::read_dir(&self.proc) else {
            return Vec::new();
        };
        let mut out: Vec<Process> = dir
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
            .filter(|&pid| pid != own)
            .filter_map(|pid| {
                let base = self.proc.join(pid.to_string());
                let cmd = std::fs::read(base.join("cmdline")).ok()?;
                let mut args = cmd
                    .split(|&b| b == 0)
                    .filter(|a| !a.is_empty())
                    .map(|a| String::from_utf8_lossy(a).into_owned());
                let first = args.next()?;
                let name = first.rsplit('/').next()?.to_string();
                if !programs.contains(&name) {
                    return None;
                }
                if let Some(uid) = self.uid {
                    let status = std::fs::read_to_string(base.join("status")).ok()?;
                    if owner(&status) != Some(uid) {
                        return None;
                    }
                }
                Some(Process {
                    pid,
                    name,
                    args: args.collect(),
                })
            })
            .collect();
        out.sort_unstable_by_key(|p| p.pid);
        out
    }

    /// The running copies of `widget` (`pick` over a fresh `scan`).
    #[cfg(test)]
    pub fn instances(&self, widget: &str) -> Vec<Instance> {
        pick(&self.scan(), widget, Path::new("/nonexistent"), &mut |_| {
            None
        })
    }

    /// Asks each of `to` that can take it; how many were told. None running, or none
    /// built with the hook (the signal would end it), is an error.
    pub fn ask(&self, to: &[Instance], ask: Ask) -> Result<usize, String> {
        if to.is_empty() {
            return Err("not running".into());
        }
        let mut told = 0;
        let mut failed = None;
        for i in to
            .iter()
            .filter(|i| ask.needs().is_none_or(|s| self.catches(i.pid, s)))
        {
            match self.signal.send(i.pid, ask) {
                Ok(()) => told += 1,
                Err(e) => failed = Some(e),
            }
        }
        match (told, failed) {
            (0, Some(e)) => Err(e),
            (0, None) => Err("rebuild it first".into()),
            (n, _) => Ok(n),
        }
    }

    /// Leaves `word` (an `ASK_ROW` request) for each of `to` that can take it; how many
    /// were told.
    pub fn tell(&self, to: &[Instance], word: &str) -> usize {
        to.iter()
            .filter(|i| self.catches(i.pid, rammi::shell::OPEN_SETTINGS))
            .filter(|i| self.signal.word(i.pid, word).is_ok())
            .count()
    }

    /// Whether `pid` has a handler for `sig` (`SigCgt` in its status).
    fn catches(&self, pid: u32, sig: i32) -> bool {
        let status = std::fs::read_to_string(self.proc.join(pid.to_string()).join("status"))
            .unwrap_or_default();
        status
            .lines()
            .find_map(|l| l.strip_prefix("SigCgt:"))
            .and_then(|m| u64::from_str_radix(m.trim(), 16).ok())
            .is_some_and(|mask| sig > 0 && mask & (1 << (sig - 1)) != 0)
    }
}

fn owner(status: &str) -> Option<u32> {
    status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// Starts widgets that no unit runs, behind a trait so tests start nothing.
pub trait Launch {
    /// `program args… --panel`, detached: a desktop panel that outlives the editor.
    fn panel(&self, program: &Path, args: &[String]) -> Result<(), String>;
    /// `program args…` in a new pane beside this one (tmux, zellij).
    fn beside(&self, mux: Mux, program: &Path, args: &[String]) -> Result<(), String>;
}

/// Starts nothing: for `--sample`.
pub struct NoLaunch;

impl Launch for NoLaunch {
    fn panel(&self, _: &Path, _: &[String]) -> Result<(), String> {
        Err("not with --sample".into())
    }

    fn beside(&self, _: Mux, _: &Path, _: &[String]) -> Result<(), String> {
        Err("not with --sample".into())
    }
}

/// The multiplexer this editor runs in, for opening a widget beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mux {
    Tmux,
    Zellij,
}

impl Mux {
    pub fn here() -> Option<Mux> {
        if std::env::var_os("TMUX").is_some() {
            Some(Mux::Tmux)
        } else if std::env::var_os("ZELLIJ").is_some() {
            Some(Mux::Zellij)
        } else {
            None
        }
    }
}

pub struct Spawn;

impl Launch for Spawn {
    fn panel(&self, program: &Path, args: &[String]) -> Result<(), String> {
        use std::os::unix::process::CommandExt;
        Command::new(program)
            .args(args)
            .arg("--panel")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map(|mut child| {
                // It outlives the editor or not; either way it isn't left a zombie here.
                std::thread::spawn(move || child.wait());
            })
            .map_err(|e| format!("{}: {e}", program.display()))
    }

    fn beside(&self, mux: Mux, program: &Path, args: &[String]) -> Result<(), String> {
        let mut cmd = match mux {
            Mux::Tmux => {
                let mut c = Command::new("tmux");
                c.args(["split-window", "-h", "-d", "--"]);
                c
            }
            Mux::Zellij => {
                let mut c = Command::new("zellij");
                c.args(["run", "--direction", "right", "--close-on-exit", "--"]);
                c
            }
        };
        let out = cmd
            .arg(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::files::tests::scratch;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// What a `Fake` was asked to do: (verb, unit).
    pub type Log = Rc<RefCell<Vec<(String, String)>>>;

    /// The signals a `Sent` was asked to send.
    pub type SentLog = Rc<RefCell<Vec<(u32, Ask)>>>;

    /// Records signals instead of sending them.
    #[derive(Default)]
    pub struct Sent(pub SentLog);

    impl Signal for Sent {
        fn send(&self, pid: u32, ask: Ask) -> Result<(), String> {
            self.0.borrow_mut().push((pid, ask));
            Ok(())
        }
        fn word(&self, pid: u32, word: &str) -> Result<(), String> {
            WORDS.with_borrow_mut(|w| w.push((pid, word.to_string())));
            Ok(())
        }
    }

    thread_local! {
        /// The words `Sent` was given, in this test's thread.
        pub static WORDS: RefCell<Vec<(u32, String)>> = const { RefCell::new(Vec::new()) };
    }

    /// Procs over `root`'s fake `proc` folder, recording signals.
    pub fn fake_procs(root: &Path) -> (Procs, SentLog) {
        let sent = SentLog::default();
        let procs = Procs {
            proc: root.join("proc"),
            uid: None,
            signal: Box::new(Sent(sent.clone())),
        };
        (procs, sent)
    }

    /// A process in the fake `/proc`.
    pub fn process(procs: &Procs, pid: u32, args: &[&str], sigcgt: &str) {
        let dir = procs.proc.join(pid.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("cmdline"), args.join("\0") + "\0").unwrap();
        std::fs::write(
            dir.join("status"),
            format!("Name:\tx\nSigBlk:\t0000000000000000\nSigCgt:\t{sigcgt}\n"),
        )
        .unwrap();
    }

    /// What a `Started` was asked to start: (how, program, arguments).
    pub type StartLog = Rc<RefCell<Vec<(String, PathBuf, Vec<String>)>>>;

    /// Records starts instead of running anything.
    #[derive(Default)]
    pub struct Started(pub StartLog);

    impl Launch for Started {
        fn panel(&self, program: &Path, args: &[String]) -> Result<(), String> {
            let entry = ("panel".to_string(), program.to_path_buf(), args.to_vec());
            self.0.borrow_mut().push(entry);
            Ok(())
        }

        fn beside(&self, _: Mux, program: &Path, args: &[String]) -> Result<(), String> {
            let entry = ("beside".to_string(), program.to_path_buf(), args.to_vec());
            self.0.borrow_mut().push(entry);
            Ok(())
        }
    }

    /// systemctl as a script: `show` prints `units` (`None`: systemctl missing), `act`
    /// records what was asked.
    #[derive(Default)]
    pub struct Fake {
        pub units: Option<Vec<UnitState>>,
        pub acts: Log,
    }

    impl Fake {
        pub fn with(units: &[(&str, &str, &str)]) -> Fake {
            Fake {
                units: Some(
                    units
                        .iter()
                        .map(|(w, file, active)| UnitState {
                            id: unit(w),
                            file_state: file.to_string(),
                            active: active.to_string(),
                            cgroup: String::new(),
                            main_pid: if *active == "active" { 100 } else { 0 },
                            exec: None,
                        })
                        .collect(),
                ),
                acts: Rc::default(),
            }
        }
    }

    impl Systemctl for Fake {
        fn show(&self, units: &[String]) -> Option<String> {
            let known = self.units.as_ref()?;
            let blocks: Vec<String> = units
                .iter()
                .map(|id| {
                    let u = known
                        .iter()
                        .find(|u| &u.id == id)
                        .cloned()
                        .unwrap_or(UnitState {
                            id: id.clone(),
                            active: "inactive".into(),
                            ..UnitState::default()
                        });
                    format!(
                        "Id={}\nActiveState={}\nUnitFileState={}\nControlGroup={}\nMainPID={}\n",
                        u.id, u.active, u.file_state, u.cgroup, u.main_pid
                    )
                })
                .collect();
            Some(blocks.join("\n"))
        }

        fn act(&self, verb: &str, unit: &str) -> Result<(), String> {
            self.acts.borrow_mut().push((verb.into(), unit.into()));
            Ok(())
        }
    }

    #[test]
    fn knows_the_widgets_rammi_setup_knows() {
        let setup = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rammi/tools/rammi-setup");
        let Ok(text) = std::fs::read_to_string(&setup) else {
            return;
        };
        let list = |var: &str| -> Vec<String> {
            let line = text
                .lines()
                .find_map(|l| l.strip_prefix(&format!("{var}=\"")))
                .unwrap_or_else(|| panic!("{var} in rammi-setup"));
            line.trim_end_matches('"')
                .split_whitespace()
                .map(str::to_string)
                .collect()
        };
        let mut theirs = list("WIDGETS");
        theirs.extend(list("BOXES").iter().map(|b| format!("systm-{b}")));
        assert_eq!(known(), theirs);
        assert!(known().contains(&"kvik".to_string()));
        assert_eq!(
            config_file(Path::new("/c"), "kvik"),
            Path::new("/c/kvik/config.toml")
        );
    }

    #[test]
    fn parses_systemctl_show() {
        let text = "Id=rammi-omr.service\nActiveState=active\nUnitFileState=enabled\n\
                    ControlGroup=/user.slice/app.slice/rammi-omr.service\nMainPID=42\n\
                    ExecStart={ path=/opt/rammi/omr ; argv[]=/opt/rammi/omr --panel ; ignore_errors=no }\n\n\
                    Id=rammi-stok.service\nActiveState=inactive\nUnitFileState=\nControlGroup=\nMainPID=0\n";
        let u = parse_show(text);
        assert_eq!(u.len(), 2);
        assert!(u[0].enabled() && u[0].running());
        assert_eq!(u[0].main_pid, 42);
        assert_eq!(u[0].cgroup, "/user.slice/app.slice/rammi-omr.service");
        assert_eq!(u[0].exec, Some(PathBuf::from("/opt/rammi/omr")));
        assert_eq!(u[1].exec, None);
        assert!(!u[1].enabled() && !u[1].running());
    }

    #[test]
    fn lists_every_widget_with_the_unit_it_has() {
        let fake = Fake::with(&[
            ("omr", "enabled", "active"),
            ("stok", "disabled", "inactive"),
        ]);
        let found = all(&fake, "editor");
        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names[..3], ["omr", "timi", "vedr"]);
        assert!(!names.contains(&"editor") && names.contains(&"systm-cpu"));
        assert!(found[0].unit.as_ref().unwrap().running());
        assert_eq!(found[1].unit, None, "no unit file");
        let stok = found.iter().find(|f| f.name == "stok").unwrap();
        assert!(stok.unit.as_ref().is_some_and(|u| !u.enabled()));
        assert!(
            all(&Fake::default(), "editor")
                .iter()
                .all(|f| f.unit.is_none())
        );
    }

    #[test]
    fn finds_the_widget_in_its_panel_or_pane_not_kitty() {
        let root = scratch("procs");
        let (procs, sent) = fake_procs(&root);
        // The launcher waits on kitty; kitty catches SIGUSR1 too (to reload its config).
        process(&procs, 10, &["/bin/timi", "--panel"], "0000000000004000");
        let kitty = [
            "kitty",
            "+kitten",
            "panel",
            "--app-id=timi",
            "/bin/timi",
            "--in-panel",
        ];
        process(&procs, 11, &kitty, "0000000000004200");
        // SIGUSR1 is bit 9 (signal 10): built with that hook only.
        let panel = ["/bin/timi", "--in-panel", "--x", "3"];
        process(&procs, 12, &panel, "0000000180000200");
        process(
            &procs,
            13,
            &["timi", "--settings-serve"],
            "0000000000000a00",
        );
        process(&procs, 14, &["systm", "cpu"], "0000000000000a00");
        let found = procs.instances("timi");
        assert_eq!(
            found,
            [Instance {
                id: Some(1),
                pid: 12,
                panel: true
            }]
        );
        assert_eq!(
            procs.ask(&found, Ask::Reload),
            Err("rebuild it first".into()),
            "an old build would die of the signal"
        );
        // SIGUSR2 is bit 11 (signal 12); and a copy in a pane.
        process(&procs, 12, &panel, "0000000180000a00");
        process(&procs, 15, &["timi"], "0000000000000a00");
        let found = procs.instances("timi");
        assert_eq!(found.len(), 2);
        assert!(!found[1].panel);
        assert_eq!(procs.ask(&found, Ask::Reload), Ok(2));
        assert_eq!(*sent.borrow(), [(12, Ask::Reload), (15, Ask::Reload)]);
        assert_eq!(
            procs.instances("systm-cpu"),
            [Instance {
                id: Some(1),
                pid: 14,
                panel: false
            }]
        );
        assert!(procs.instances("systm-mem").is_empty());
        assert_eq!(procs.ask(&[], Ask::Move), Err("not running".into()));
    }
}
