//! A shell command that prints the weather as JSON (the `Weather` model).

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::Weather;

pub fn fetch(command: &str, timeout: Duration) -> Result<Weather, String> {
    if command.trim().is_empty() {
        return Err("no weather command set".into());
    }
    let mut child = Command::new("sh")
        .args(["-c", command])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("command: {e}"))?;
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let reader = thread::spawn(move || {
        let mut text = String::new();
        stdout.read_to_string(&mut text).map(|_| text)
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| format!("command: {e}"))? {
            break status;
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err("command: timed out".into());
        }
        thread::sleep(Duration::from_millis(50));
    };
    let text = reader
        .join()
        .map_err(|_| "command: reader failed".to_string())?
        .map_err(|e| format!("command: {e}"))?;
    if !status.success() {
        return Err(format!("command: exited with {status}"));
    }
    serde_json::from_str(&text).map_err(|e| format!("command output: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_json_and_reports_failures() {
        let ok = fetch(r#"echo '{"now": {"temp": 50}}'"#, Duration::from_secs(5)).unwrap();
        assert_eq!(ok.now.temp, 50.0);
        assert!(
            fetch("exit 3", Duration::from_secs(5))
                .unwrap_err()
                .contains("exited")
        );
        assert!(
            fetch("echo nope", Duration::from_secs(5))
                .unwrap_err()
                .contains("output")
        );
        assert!(
            fetch("sleep 5", Duration::from_millis(200))
                .unwrap_err()
                .contains("timed out")
        );
    }
}
