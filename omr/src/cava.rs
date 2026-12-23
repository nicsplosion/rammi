//! Audio bars from cava's raw ASCII output.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use crate::widget::Msg;
use rammi::shell::Tx;

/// A running cava; stopped when dropped.
pub struct Cava {
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    child: Option<Child>,
    stopped: bool,
}

impl Drop for Cava {
    fn drop(&mut self) {
        let mut s = self.state.lock().expect("cava lock");
        s.stopped = true;
        if let Some(c) = s.child.as_mut() {
            let _ = c.kill();
        }
    }
}

/// Start cava with `bars` bars, each 0..=`range`, sending every frame as `Msg::Bars`.
/// If cava can't be started the app runs without bars.
pub fn start(bars: usize, range: usize, tx: Tx<Msg>) -> Cava {
    static STARTS: AtomicU32 = AtomicU32::new(0);
    let shared = Arc::new(Mutex::new(State::default()));
    let cava = Cava {
        state: shared.clone(),
    };
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    let n = STARTS.fetch_add(1, Ordering::Relaxed);
    let conf = format!("{dir}/omr-cava-{}-{n}.conf", std::process::id());
    let text = format!(
        "[general]\nframerate = 30\nbars = {bars}\nsleep_timer = 5\n\
         [input]\nmethod = pipewire\nsource = auto\n\
         [output]\nmethod = raw\nraw_target = /dev/stdout\ndata_format = ascii\nascii_max_range = {range}\n\
         bar_delimiter = 59\nframe_delimiter = 10\nchannels = mono\nmono_option = average\n\
         [smoothing]\nnoise_reduction = 77\n"
    );
    if std::fs::write(&conf, text).is_err() {
        return cava;
    }

    thread::spawn(move || {
        let Ok(mut child) = Command::new("cava")
            .args(["-p", &conf])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            let _ = std::fs::remove_file(&conf);
            return;
        };
        let out = BufReader::new(child.stdout.take().expect("stdout is piped"));
        {
            let mut s = shared.lock().expect("cava lock");
            if s.stopped {
                let _ = child.kill();
            }
            s.child = Some(child);
        }
        let mut conf_left = true;
        for line in out.lines() {
            let Ok(line) = line else { break };
            // cava has read its config by its first frame; a killed app can't clean up later.
            if std::mem::take(&mut conf_left) {
                let _ = std::fs::remove_file(&conf);
            }
            let vals = line
                .split(';')
                .filter_map(|v| v.trim().parse().ok())
                .collect();
            if !tx.send(Msg::Bars(vals)) {
                break;
            }
        }
        if let Some(mut c) = shared.lock().expect("cava lock").child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = std::fs::remove_file(&conf);
    });
    cava
}
