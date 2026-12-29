//! `rammi`: one command for the whole family. `rammi clock --panel` runs timi, `rammi cpu`
//! runs `systm cpu`, `rammi setup …` runs rammi-setup, and so on: each widget stays its own
//! program, and this one finds it (beside itself, on PATH, or in its checkout) and becomes it, passing the
//! rest of the line through.

use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// One subcommand: what the user types, the program it runs, arguments put before the
/// user's, and a line for `rammi help`.
struct Entry {
    name: &'static str,
    /// The program's own name works too (`rammi timi`), unless it's the same word.
    program: &'static str,
    args: &'static [&'static str],
    /// Arguments used when the user gives none.
    default_args: &'static [&'static str],
    about: &'static str,
    group: Group,
}

#[derive(Clone, Copy, PartialEq)]
enum Group {
    Widget,
    System,
    Tool,
}

const fn widget(name: &'static str, program: &'static str, about: &'static str) -> Entry {
    Entry {
        name,
        program,
        args: &[],
        default_args: &[],
        about,
        group: Group::Widget,
    }
}

const fn system(name: &'static str, args: &'static [&'static str], about: &'static str) -> Entry {
    Entry {
        name,
        program: "systm",
        args,
        default_args: &[],
        about,
        group: Group::System,
    }
}

const ENTRIES: &[Entry] = &[
    widget("clock", "timi", "a clock in big digits, with the date"),
    widget("weather", "vedr", "the weather now and ahead"),
    widget("music", "omr", "what's playing: title, art, bars, volume"),
    widget("news", "fregn", "headlines from RSS feeds"),
    widget("stocks", "stok", "stock and crypto prices with graphs"),
    widget("todo", "verk", "a todo.txt list"),
    widget("timer", "timr", "a focus (pomodoro) timer"),
    widget("notes", "blad", "a few Markdown notes in tabs"),
    widget("procs", "proc", "the process list"),
    widget("view", "kvik", "pictures and video in the panels' look"),
    system("cpu", &["cpu"], "processor load, temperature, frequency"),
    system("mem", &["mem"], "memory and swap"),
    system("net", &["net"], "network traffic"),
    system("gpu", &["gpu"], "graphics card load and memory"),
    system("disk", &["disk"], "disk space and activity"),
    system("battery", &["battery"], "battery charge and draw"),
    system("info", &["info"], "the machine at a glance"),
    Entry {
        name: "settings",
        program: "editor",
        args: &[],
        default_args: &[],
        about: "the editor: themes, shared settings, each panel (here, or --window)",
        group: Group::Tool,
    },
    Entry {
        name: "theme",
        program: "editor",
        args: &[],
        default_args: &["--window"],
        about: "the editor on its theme page, in its own window",
        group: Group::Tool,
    },
    Entry {
        name: "setup",
        program: "rammi-setup",
        args: &[],
        default_args: &["list"],
        about: "the shared config, and which panels open on the desktop at login",
        group: Group::Tool,
    },
];

/// The entry for `word`: its name, or its program's (`system`/`systm` take the box next).
fn entry(word: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.name == word).or_else(|| {
        ENTRIES
            .iter()
            .find(|e| e.program == word && e.group != Group::System)
    })
}

/// The program and its arguments for `rammi <args>`; `None` for an unknown subcommand.
fn resolve(args: &[OsString]) -> Option<(&'static str, &'static str, Vec<OsString>)> {
    let word = args.first()?.to_str()?;
    if matches!(word, "system" | "systm") {
        return Some(("system", "systm", args[1..].to_vec()));
    }
    let e = entry(word)?;
    let rest = &args[1..];
    let mut out: Vec<OsString> = e.args.iter().map(OsString::from).collect();
    if rest.is_empty() {
        out.extend(e.default_args.iter().map(OsString::from));
    } else {
        out.extend(rest.iter().cloned());
    }
    Some((e.name, e.program, out))
}

/// `program` in the install's `lib/rammi` (this one being in its `bin`), beside this one, on
/// PATH, or in `tools/` of a checkout this one was built in.
fn find(program: &str, exe: Option<&Path>, path: Option<&OsString>) -> Option<PathBuf> {
    let dir = exe.and_then(Path::parent);
    let installed = dir
        .and_then(Path::parent)
        .map(|d| d.join("lib/rammi").join(program));
    let beside = dir.map(|d| d.join(program));
    let checkout = exe
        .into_iter()
        .flat_map(Path::ancestors)
        .map(|d| d.join("rammi/tools").join(program));
    let on_path = path
        .into_iter()
        .flat_map(std::env::split_paths)
        .map(|d| d.join(program));
    installed
        .into_iter()
        .chain(beside)
        .chain(on_path)
        .chain(checkout)
        .find(|p| p.is_file())
}

fn help() -> String {
    let mut out = String::from(
        "rammi: desktop and terminal panels\n\n\
         Usage: rammi <COMMAND> [OPTIONS]\n\n\
         Every panel runs in the terminal (tmux and zellij panes too), or with --panel on\n\
         the desktop in kitty. `rammi <COMMAND> --help` lists a command's own options.\n",
    );
    for (group, title) in [
        (Group::Widget, "Panels"),
        (Group::System, "System (one box each)"),
        (Group::Tool, "Tools"),
    ] {
        out.push_str(&format!("\n{title}:\n"));
        for e in ENTRIES.iter().filter(|e| e.group == group) {
            let also = if group == Group::System || e.program == "rammi-setup" {
                String::new()
            } else {
                format!(" ({})", e.program)
            };
            out.push_str(&format!("  {:<9} {}{also}\n", e.name, e.about));
        }
    }
    out.push_str(
        "\nA panel's program name works as well (`rammi timi` is `rammi clock`), and so does\n\
         `rammi system <box>`.\n",
    );
    out
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match args.first().and_then(|a| a.to_str()) {
        None | Some("help" | "-h" | "--help") => {
            print!("{}", help());
            return ExitCode::SUCCESS;
        }
        Some("-V" | "--version" | "version") => {
            println!("rammi {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let Some((name, program, rest)) = resolve(&args) else {
        let word = args[0].to_string_lossy();
        eprintln!("rammi: no command `{word}`; `rammi help` lists them");
        return ExitCode::from(2);
    };
    let exe = std::env::current_exe().ok();
    let Some(found) = find(program, exe.as_deref(), std::env::var_os("PATH").as_ref()) else {
        eprintln!(
            "rammi: `{program}` (for `rammi {name}`) isn't installed beside rammi or on PATH"
        );
        return ExitCode::from(127);
    };
    // The widget names itself after how it was called, so its --help reads `rammi clock`.
    let err = Command::new(&found)
        .arg0(format!("rammi {name}"))
        .args(rest)
        .exec();
    eprintln!("rammi: {}: {err}", found.display());
    ExitCode::from(126)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    fn resolved(words: &[&str]) -> Option<(&'static str, Vec<String>)> {
        resolve(&line(words)).map(|(_, p, a)| {
            (
                p,
                a.iter().map(|s| s.to_string_lossy().into_owned()).collect(),
            )
        })
    }

    #[test]
    fn friendly_names_and_program_names_both_work() {
        assert_eq!(
            resolved(&["clock", "--panel"]),
            Some(("timi", vec!["--panel".into()]))
        );
        assert_eq!(
            resolved(&["timi", "--panel"]),
            Some(("timi", vec!["--panel".into()]))
        );
        assert_eq!(resolved(&["procs"]), Some(("proc", vec![])));
        assert_eq!(resolved(&["nope"]), None);
    }

    #[test]
    fn system_boxes_are_commands_of_their_own() {
        assert_eq!(
            resolved(&["cpu", "--panel"]),
            Some(("systm", vec!["cpu".into(), "--panel".into()]))
        );
        assert_eq!(
            resolved(&["system", "gpu"]),
            Some(("systm", vec!["gpu".into()]))
        );
        assert_eq!(
            resolved(&["systm", "mem", "--status"]).unwrap().1,
            ["mem", "--status"]
        );
    }

    #[test]
    fn defaults_apply_only_without_arguments() {
        assert_eq!(
            resolved(&["theme"]),
            Some(("editor", vec!["--window".into()]))
        );
        assert_eq!(
            resolved(&["theme", "--panel"]),
            Some(("editor", vec!["--panel".into()]))
        );
        assert_eq!(
            resolved(&["setup"]),
            Some(("rammi-setup", vec!["list".into()]))
        );
        assert_eq!(
            resolved(&["setup", "enable", "omr"]).unwrap().1,
            ["enable", "omr"]
        );
    }

    #[test]
    fn the_names_are_the_librarys() {
        for (program, name) in rammi::names::PURPOSES {
            let e = ENTRIES.iter().find(|e| e.name == *name);
            assert_eq!(e.map(|e| e.program), Some(*program), "{name}");
        }
    }

    #[test]
    fn every_name_is_unique_and_listed() {
        let help = help();
        for (i, e) in ENTRIES.iter().enumerate() {
            assert!(ENTRIES[..i].iter().all(|o| o.name != e.name), "{}", e.name);
            assert!(
                help.contains(&format!("  {} ", e.name)),
                "{} in help",
                e.name
            );
        }
    }

    #[test]
    fn programs_are_found_beside_rammi_before_path() {
        let d = std::env::temp_dir().join(format!("rammi-find-{}", std::process::id()));
        let (bin, other) = (d.join("bin"), d.join("other"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(bin.join("timi"), "").unwrap();
        std::fs::write(other.join("timi"), "").unwrap();
        std::fs::write(other.join("omr"), "").unwrap();
        let exe = bin.join("rammi");
        let path = Some(OsString::from(&other));
        assert_eq!(
            find("timi", Some(&exe), path.as_ref()),
            Some(bin.join("timi"))
        );
        assert_eq!(
            find("omr", Some(&exe), path.as_ref()),
            Some(other.join("omr"))
        );
        assert_eq!(find("vedr", Some(&exe), path.as_ref()), None);
        let lib = d.join("lib/rammi");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("timi"), "").unwrap();
        assert_eq!(
            find("timi", Some(&exe), path.as_ref()),
            Some(lib.join("timi"))
        );
        std::fs::remove_dir_all(d).unwrap();
    }
}
