//! A widget's own settings rows, from the widget itself: `<binary> --settings-serve --config
//! <file>` (rammi's `shell::serve`) runs as a child while its rows are shown, answering one
//! JSON line per request.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use rammi::shell::serve::{Reply, ServedRow};

/// How long a widget may take to build itself and send its rows.
const START_WAIT: Duration = Duration::from_secs(3);
/// How long it may take to answer a request.
const ASK_WAIT: Duration = Duration::from_secs(2);

/// A request, by row index in the last reply.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Change(usize, i8),
    Press(usize),
    Text(usize, String),
}

impl Ask {
    fn line(&self) -> String {
        match self {
            Ask::Change(i, dir) => serde_json::json!({ "change": i, "dir": dir }),
            Ask::Press(i) => serde_json::json!({ "press": i }),
            Ask::Text(i, text) => serde_json::json!({ "text": i, "value": text }),
        }
        .to_string()
    }
}

/// The running `--settings-serve` child and its last rows. Dropping it ends the child.
pub struct Served {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    pub rows: Vec<ServedRow>,
}

impl Served {
    /// Starts `program args` and waits for its first rows.
    pub fn start(program: &Path, args: &[String]) -> Result<Served, String> {
        let spawn = || {
            Command::new(program)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
        };
        // A binary still being written (just installed or built) is busy for a moment.
        let mut tries = 0;
        let mut child = loop {
            match spawn() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 20 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(10));
                }
                other => break other.map_err(|e| format!("can't run it: {e}"))?,
            }
        };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err("can't run it".into());
        };
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut s = Served {
            child,
            stdin,
            lines,
            rows: Vec::new(),
        };
        match s.wait(START_WAIT) {
            Ok(r) => {
                s.rows = r.rows;
                Ok(s)
            }
            Err(e) => Err(s.why(e)),
        }
    }

    /// Sends `ask` and takes the rows it answers with.
    pub fn ask(&mut self, ask: &Ask) -> Result<Reply, String> {
        writeln!(self.stdin, "{}", ask.line())
            .and_then(|()| self.stdin.flush())
            .map_err(|_| "it stopped".to_string())?;
        let r = self.wait(ASK_WAIT)?;
        self.rows = r.rows.clone();
        Ok(r)
    }

    fn wait(&self, wait: Duration) -> Result<Reply, String> {
        match self.lines.recv_timeout(wait) {
            Ok(line) => serde_json::from_str(&line).map_err(|e| format!("bad reply: {e}")),
            Err(RecvTimeoutError::Timeout) => Err("no answer".into()),
            Err(RecvTimeoutError::Disconnected) => Err("it stopped".into()),
        }
    }

    /// Why the child sent no rows, from what it said on stderr once ended.
    fn why(&mut self, e: String) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let mut err = String::new();
        if let Some(mut s) = self.child.stderr.take() {
            let _ = s.read_to_string(&mut err);
        }
        if err.contains("--settings-serve") {
            // clap's "unexpected argument": built before rammi could serve its settings.
            return "rebuild it first".into();
        }
        err.lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .map_or(e, |l| l.trim().to_string())
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Where `program` is: the unit's own binary (`exec`, from its ExecStart), else beside this
/// program (installed together, or built in one workspace), else on `PATH`.
pub fn find(program: &str, exec: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = exec.filter(|p| p.is_file()) {
        return Some(p.to_path_buf());
    }
    let on_path = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|d| d.join(program));
    let beside = std::env::current_exe()
        .ok()
        .and_then(|e| Some(e.parent()?.join(program)));
    beside.into_iter().chain(on_path).find(|p| p.is_file())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::files::tests::scratch;

    /// A stand-in widget: a shell script that logs each request to `log` and answers with
    /// one value row counting them, a text row, a heading, a row only the widget can do,
    /// and (after a request) `"saved": true`.
    pub fn fake_widget(dir: &Path) -> PathBuf {
        let script = dir.join("fake-widget");
        let log = dir.join("requests.log");
        let rows = |n: &str| {
            format!(
                r#"{{"rows":[{{"label":"Count","indent":false,"kind":"value","value":"{n}","panel_only":false,"headless":true}},{{"label":"Name","indent":false,"kind":"text","value":"x","panel_only":false,"headless":true}},{{"label":"Feeds","indent":false,"kind":"heading","panel_only":false,"headless":true}},{{"label":"Custom","indent":true,"kind":"value","value":"on","panel_only":true,"headless":true}},{{"label":"Headline","indent":false,"kind":"action","value":"open","enabled":true,"panel_only":false,"headless":false}}]"#
            )
        };
        let text = format!(
            "#!/bin/sh\necho \"$*\" >> '{args}'\necho '{first}}}'\nn=0\nwhile read -r line; do\n  n=$((n+1))\n  echo \"$line\" >> '{log}'\n  echo '{reply}'\"$n\"'{rest},\"saved\":true}}'\ndone\n",
            args = dir.join("args").display(),
            first = rows("0"),
            log = log.display(),
            reply = rows("COUNT").split("COUNT").next().unwrap(),
            rest = rows("COUNT").split("COUNT").nth(1).unwrap(),
        );
        std::fs::write(&script, text).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    #[test]
    fn talks_to_the_widget_and_ends_it() {
        let dir = scratch("served");
        let script = fake_widget(&dir);
        let mut s = Served::start(&script, &["--settings-serve".into()]).unwrap();
        assert_eq!(s.rows.len(), 5);
        assert_eq!(s.rows[0].row().kind, rammi::list::Kind::Value("0".into()));
        let r = s.ask(&Ask::Change(0, -1)).unwrap();
        assert!(r.saved);
        assert_eq!(s.rows[0].row().kind, rammi::list::Kind::Value("1".into()));
        s.ask(&Ask::Text(1, "a \"quoted\" name".into())).unwrap();
        let pid = s.child.id();
        drop(s);
        assert!(
            !Path::new(&format!("/proc/{pid}")).exists()
                || std::fs::read_to_string(format!("/proc/{pid}/stat"))
                    .is_ok_and(|st| st.contains(") Z ")),
            "ended with the panel's rows"
        );
        let log = std::fs::read_to_string(dir.join("requests.log")).unwrap();
        assert_eq!(
            log,
            "{\"change\":0,\"dir\":-1}\n{\"text\":1,\"value\":\"a \\\"quoted\\\" name\"}\n"
        );
    }

    #[test]
    fn says_why_a_widget_sends_no_rows() {
        let dir = scratch("old");
        let old = dir.join("old-widget");
        std::fs::write(
            &old,
            "#!/bin/sh\necho \"error: unexpected argument '--settings-serve' found\" >&2\nexit 2\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            Served::start(&old, &[]).err().as_deref(),
            Some("rebuild it first")
        );
        let bad = dir.join("bad-config");
        std::fs::write(
            &bad,
            "#!/bin/sh\necho 'timi: config.toml: bad' >&2\nexit 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            Served::start(&bad, &[]).err().as_deref(),
            Some("timi: config.toml: bad")
        );
        assert!(Served::start(&dir.join("missing"), &[]).is_err());
    }

    #[test]
    fn finds_the_units_binary_first() {
        let dir = scratch("find");
        let bin = dir.join("omr");
        std::fs::write(&bin, "").unwrap();
        assert_eq!(find("omr", Some(&bin)), Some(bin.clone()));
        let gone = dir.join("gone");
        assert_ne!(find("no-such-rammi-widget", Some(&gone)), Some(gone));
    }
}
