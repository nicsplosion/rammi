//! The system output volume (PipeWire, through wpctl), for players without a volume of
//! their own. Changes are watched with `pactl subscribe`, so nothing is polled.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::thread;

use crate::widget::Msg;
use rammi::shell::Tx;

const SINK: &str = "@DEFAULT_AUDIO_SINK@";

/// Send `Msg::SysVolume` now and whenever the default sink changes.
pub fn watch(tx: Tx<Msg>) {
    thread::spawn(move || {
        let mut last = read();
        if !tx.send(Msg::SysVolume(last)) {
            return;
        }
        let Ok(mut child) = Command::new("pactl")
            .arg("subscribe")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return;
        };
        let stdout = child.stdout.take().expect("stdout is piped");
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            // "Event 'change' on sink #57"; also "on server" when the default sink changes.
            if !(line.contains(" on sink #") || line.contains(" on server")) {
                continue;
            }
            let v = read();
            if v != last {
                last = v;
                if !tx.send(Msg::SysVolume(v)) {
                    break;
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    });
}

pub fn set(v: f64) {
    if let Ok(mut child) = Command::new("wpctl")
        .args(["set-volume", SINK, &format!("{v:.2}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        thread::spawn(move || child.wait());
    }
}

/// The system output volume now (`wpctl`).
pub fn read() -> Option<f64> {
    let out = Command::new("wpctl")
        .args(["get-volume", SINK])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    parse(&String::from_utf8_lossy(&out.stdout))
}

/// `Volume: 0.45` or `Volume: 0.45 [MUTED]`.
fn parse(s: &str) -> Option<f64> {
    s.trim()
        .strip_prefix("Volume:")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_output() {
        assert_eq!(parse("Volume: 0.50\n"), Some(0.5));
        assert_eq!(parse("Volume: 0.45 [MUTED]"), Some(0.45));
        assert_eq!(parse("error"), None);
    }
}
