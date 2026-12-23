//! Signals to a process, like btop's: only to one's own processes, never escalated, and
//! only to the process that was shown: its start time is checked again just before
//! sending, so a pid the kernel handed to a new process is left alone.
//!
//! The system calls sit behind `Signaller`, so tests use a fake and signal nothing.

use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rustix::process::{Pid, Signal};

use crate::procs::{PROC, parse_stat};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sig {
    Term,
    Kill,
    Int,
    Hup,
    Stop,
    Cont,
    Usr1,
    Usr2,
}

/// The signals the list offers, in its order.
pub const SIGNALS: &[Sig] = &[
    Sig::Term,
    Sig::Kill,
    Sig::Int,
    Sig::Hup,
    Sig::Stop,
    Sig::Cont,
    Sig::Usr1,
    Sig::Usr2,
];

impl Sig {
    pub fn name(self) -> &'static str {
        match self {
            Sig::Term => "TERM",
            Sig::Kill => "KILL",
            Sig::Int => "INT",
            Sig::Hup => "HUP",
            Sig::Stop => "STOP",
            Sig::Cont => "CONT",
            Sig::Usr1 => "USR1",
            Sig::Usr2 => "USR2",
        }
    }

    fn raw(self) -> Signal {
        match self {
            Sig::Term => Signal::TERM,
            Sig::Kill => Signal::KILL,
            Sig::Int => Signal::INT,
            Sig::Hup => Signal::HUP,
            Sig::Stop => Signal::STOP,
            Sig::Cont => Signal::CONT,
            Sig::Usr1 => Signal::USR1,
            Sig::Usr2 => Signal::USR2,
        }
    }
}

/// A process as it was selected.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub pid: u32,
    pub start: u64,
    pub uid: u32,
    pub name: String,
}

/// What sending needs from the system.
pub trait Signaller {
    /// This user's uid (effective, as kill(2) checks).
    fn me(&self) -> u32;
    /// The process's start time and owner now; `None` if it's gone.
    fn look(&self, pid: u32) -> Option<(u64, u32)>;
    fn send(&mut self, pid: u32, sig: Sig) -> Result<(), String>;
}

/// For made-up processes (`--sample`): there is nothing to look at or signal.
pub struct Nobody;

impl Signaller for Nobody {
    fn me(&self) -> u32 {
        1000
    }

    fn look(&self, _: u32) -> Option<(u64, u32)> {
        None
    }

    fn send(&mut self, _: u32, _: Sig) -> Result<(), String> {
        Err("a sample process".into())
    }
}

/// The real thing: `/proc` and kill(2).
pub struct System;

impl Signaller for System {
    fn me(&self) -> u32 {
        rustix::process::geteuid().as_raw()
    }

    fn look(&self, pid: u32) -> Option<(u64, u32)> {
        let dir = Path::new(PROC).join(pid.to_string());
        let stat = parse_stat(&std::fs::read_to_string(dir.join("stat")).ok()?)?;
        let uid = std::fs::metadata(&dir).ok()?.uid();
        Some((stat.start, uid))
    }

    fn send(&mut self, pid: u32, sig: Sig) -> Result<(), String> {
        let pid = i32::try_from(pid)
            .ok()
            .and_then(Pid::from_raw)
            .ok_or("no such process")?;
        rustix::process::kill_process(pid, sig.raw()).map_err(|e| match e {
            rustix::io::Errno::SRCH => "no such process".to_string(),
            rustix::io::Errno::PERM => "not permitted".to_string(),
            e => e.to_string(),
        })
    }
}

/// Whether `t` may be signalled at all: one's own processes only.
pub fn allowed(sys: &dyn Signaller, t: &Target) -> bool {
    t.uid == sys.me()
}

/// Sends `sig` to `t` if it is still the same process and still this user's; the result
/// as the bottom edge shows it.
pub fn send(sys: &mut dyn Signaller, t: &Target, sig: Sig) -> String {
    let pid = t.pid;
    match sys.look(pid) {
        None => "no such process".into(),
        Some((start, _)) if start != t.start => format!("{pid} is a new process, not sent"),
        Some((_, uid)) if uid != sys.me() => "not yours".into(),
        Some(_) => match sys.send(pid, sig) {
            Ok(()) => format!("sent {} to {pid}", sig.name()),
            Err(e) => e,
        },
    }
}

#[cfg(test)]
pub mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use super::*;

    /// Processes by pid (start, uid), and what was sent; shared so a test can look after
    /// handing it to the widget.
    #[derive(Clone, Default)]
    pub struct Fake {
        pub procs: Rc<RefCell<HashMap<u32, (u64, u32)>>>,
        pub sent: Rc<RefCell<Vec<(u32, Sig)>>>,
    }

    pub const ME: u32 = 1000;

    impl Signaller for Fake {
        fn me(&self) -> u32 {
            ME
        }

        fn look(&self, pid: u32) -> Option<(u64, u32)> {
            self.procs.borrow().get(&pid).copied()
        }

        fn send(&mut self, pid: u32, sig: Sig) -> Result<(), String> {
            if self.procs.borrow().contains_key(&pid) {
                self.sent.borrow_mut().push((pid, sig));
                Ok(())
            } else {
                Err("no such process".into())
            }
        }
    }

    fn target(pid: u32, start: u64, uid: u32) -> Target {
        Target {
            pid,
            start,
            uid,
            name: "sleep".into(),
        }
    }

    #[test]
    fn sends_only_to_the_same_own_process() {
        let mut f = Fake::default();
        f.procs.borrow_mut().insert(500, (77, ME));
        f.procs.borrow_mut().insert(1, (1, 0));
        assert!(allowed(&f, &target(500, 77, ME)));
        assert!(!allowed(&f, &target(1, 1, 0)));
        assert_eq!(
            send(&mut f, &target(500, 77, ME), Sig::Term),
            "sent TERM to 500"
        );
        assert_eq!(
            send(&mut f, &target(500, 70, ME), Sig::Kill),
            "500 is a new process, not sent"
        );
        assert_eq!(send(&mut f, &target(1, 1, ME), Sig::Kill), "not yours");
        assert_eq!(
            send(&mut f, &target(9, 1, ME), Sig::Kill),
            "no such process"
        );
        assert_eq!(*f.sent.borrow(), [(500, Sig::Term)]);
    }

    #[test]
    fn the_list_names_each_signal() {
        let names: Vec<&str> = SIGNALS.iter().map(|s| s.name()).collect();
        assert_eq!(
            names,
            ["TERM", "KILL", "INT", "HUP", "STOP", "CONT", "USR1", "USR2"]
        );
        let raw: Vec<i32> = SIGNALS.iter().map(|s| s.raw().as_raw()).collect();
        assert_eq!(raw, [15, 9, 2, 1, 19, 18, 10, 12]);
    }
}
