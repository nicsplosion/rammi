//! Opens the todo file in the user's editor, somewhere it can run: a new tmux window, a
//! zellij floating pane, or (in a kitty panel or a plain terminal) a new terminal window.

use std::path::Path;
use std::process::{Command, Stdio};

/// What `env` says about where verk runs, read once so the choice can be tested.
pub struct Env {
    pub visual: Option<String>,
    pub editor: Option<String>,
    pub terminal: Option<String>,
    pub tmux: bool,
    pub zellij: bool,
}

impl Env {
    pub fn read() -> Env {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        Env {
            visual: var("VISUAL"),
            editor: var("EDITOR"),
            terminal: var("TERMINAL"),
            tmux: var("TMUX").is_some(),
            zellij: var("ZELLIJ").is_some(),
        }
    }
}

/// Editors tried when neither `$VISUAL` nor `$EDITOR` is set, friendliest first.
const EDITORS: &[&str] = &["nano", "micro", "vim", "vi"];
/// Terminals tried when `$TERMINAL` isn't set; kitty is there wherever the panels are.
const TERMINALS: &[&str] = &[
    "kitty",
    "ghostty",
    "foot",
    "alacritty",
    "wezterm",
    "konsole",
];

/// The command that opens `path`, or why there is none. `panel`: running in a kitty panel
/// (a multiplexer's variables don't count there); `found` says whether a program is on PATH.
pub fn command(
    path: &Path,
    env: &Env,
    panel: bool,
    found: impl Fn(&str) -> bool,
) -> Result<Vec<String>, String> {
    let editor: Vec<String> = match env.visual.as_ref().or(env.editor.as_ref()) {
        Some(e) => e.split_whitespace().map(String::from).collect(),
        None => vec![
            EDITORS
                .iter()
                .find(|e| found(e))
                .ok_or("no editor: set $EDITOR")?
                .to_string(),
        ],
    };
    let file = path.display().to_string();
    let mut run = editor;
    run.push(file);
    if !panel && env.tmux {
        return Ok([
            vec![
                "tmux".into(),
                "new-window".into(),
                "-n".into(),
                "todo".into(),
            ],
            run,
        ]
        .concat());
    }
    if !panel && env.zellij {
        let head = ["zellij", "run", "--floating", "--close-on-exit", "--"];
        return Ok([head.map(String::from).to_vec(), run].concat());
    }
    let term = match &env.terminal {
        Some(t) => t.clone(),
        None => TERMINALS
            .iter()
            .find(|t| found(t))
            .ok_or("no terminal: set $TERMINAL")?
            .to_string(),
    };
    // kitty takes the command as is; the others want `-e`.
    let flag: &[&str] = if term == "kitty" { &[] } else { &["-e"] };
    Ok([
        vec![term],
        flag.iter().map(|s| s.to_string()).collect(),
        run,
    ]
    .concat())
}

/// On PATH and executable.
pub fn on_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| {
        std::env::split_paths(&p).any(|d| {
            std::fs::metadata(d.join(name)).is_ok_and(|m| {
                use std::os::unix::fs::PermissionsExt;
                m.is_file() && m.permissions().mode() & 0o111 != 0
            })
        })
    })
}

/// Opens `path` in the editor and leaves it running on its own.
pub fn open(path: &Path, panel: bool) -> Result<(), String> {
    let cmd = command(path, &Env::read(), panel, on_path)?;
    use std::os::unix::process::CommandExt;
    Command::new(&cmd[0])
        .args(&cmd[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
        .map_err(|e| format!("{}: {e}", cmd[0]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Env {
        Env {
            visual: None,
            editor: None,
            terminal: None,
            tmux: false,
            zellij: false,
        }
    }

    fn cmd(env: &Env, panel: bool, have: &[&str]) -> Result<String, String> {
        command(Path::new("/t/todo.txt"), env, panel, |p| have.contains(&p)).map(|c| c.join(" "))
    }

    #[test]
    fn picks_the_editor_then_where_to_run_it() {
        let mut e = env();
        assert_eq!(
            cmd(&e, false, &["vim", "kitty"]).unwrap(),
            "kitty vim /t/todo.txt"
        );
        e.editor = Some("hx".into());
        e.visual = Some("code -w".into());
        assert_eq!(
            cmd(&e, false, &["foot"]).unwrap(),
            "foot -e code -w /t/todo.txt"
        );
        e.visual = None;
        e.tmux = true;
        assert_eq!(
            cmd(&e, false, &[]).unwrap(),
            "tmux new-window -n todo hx /t/todo.txt"
        );
        assert_eq!(
            cmd(&e, true, &["kitty"]).unwrap(),
            "kitty hx /t/todo.txt",
            "a panel opens a window even under tmux"
        );
        e.tmux = false;
        e.zellij = true;
        assert_eq!(
            cmd(&e, false, &[]).unwrap(),
            "zellij run --floating --close-on-exit -- hx /t/todo.txt"
        );
        e.zellij = false;
        e.terminal = Some("alacritty".into());
        assert_eq!(cmd(&e, true, &[]).unwrap(), "alacritty -e hx /t/todo.txt");
    }

    #[test]
    fn says_what_is_missing() {
        assert!(
            cmd(&env(), false, &["kitty"])
                .unwrap_err()
                .contains("$EDITOR")
        );
        assert!(
            cmd(&env(), false, &["nano"])
                .unwrap_err()
                .contains("$TERMINAL")
        );
    }
}
