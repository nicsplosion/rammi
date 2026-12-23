//! Wakes the file watcher as soon as the todo file is written, replaced or
//! removed, by watching its folder with inotify. The caller still compares
//! file stamps, so a missed or stray event costs at most one slow poll.

use std::ffi::OsStr;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
use rustix::io::Errno;

/// The events that mean the file may have changed. Watching the folder, not
/// the file, catches editors that save by writing a new file and renaming it.
const EVENTS: WatchFlags = WatchFlags::CLOSE_WRITE
    .union(WatchFlags::MOVED_TO)
    .union(WatchFlags::MOVED_FROM)
    .union(WatchFlags::CREATE)
    .union(WatchFlags::DELETE);

pub struct Waker {
    fd: Option<OwnedFd>,
    /// The watched folder and its watch descriptor.
    watch: Option<(PathBuf, i32)>,
}

impl Waker {
    pub fn new() -> Self {
        Waker {
            fd: inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).ok(),
            watch: None,
        }
    }

    /// Blocks until something happens to `path`, or `timeout` passes. Falls
    /// back to sleeping when inotify is not available or the folder is gone.
    pub fn wait(&mut self, path: &Path, timeout: Duration) {
        let (dir, name) = split(path);
        if !self.watching(&dir) {
            thread::sleep(timeout);
            return;
        }
        let fd = self.fd.as_ref().expect("watching needs inotify");
        let wd = self.watch.as_ref().map(|w| w.1);
        let end = Instant::now() + timeout;
        let mut buf = [MaybeUninit::<u8>::uninit(); 4096];
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            let ts = Timespec::try_from(left).unwrap_or_default();
            let mut fds = [PollFd::new(fd, PollFlags::IN)];
            match poll(&mut fds, Some(&ts)) {
                Ok(0) => return,
                Ok(_) => {}
                Err(Errno::INTR) => continue,
                Err(_) => {
                    thread::sleep(left);
                    return;
                }
            }
            let mut hit = false;
            let mut gone = false;
            let mut events = inotify::Reader::new(fd, &mut buf);
            while let Ok(e) = events.next() {
                if e.events().contains(inotify::ReadFlags::IGNORED) && Some(e.wd()) == wd {
                    gone = true;
                }
                if e.file_name()
                    .is_some_and(|n| n.to_bytes() == name.as_bytes())
                {
                    hit = true;
                }
            }
            if gone {
                // The folder went away: watch it again next time, if it is back.
                self.watch = None;
                return;
            }
            if hit {
                return;
            }
        }
    }

    /// Makes sure `dir` is the watched folder; false if it can't be watched.
    fn watching(&mut self, dir: &Path) -> bool {
        let Some(fd) = &self.fd else {
            return false;
        };
        if self.watch.as_ref().is_some_and(|(d, _)| d == dir) {
            return true;
        }
        if let Some((_, wd)) = self.watch.take() {
            let _ = inotify::remove_watch(fd, wd);
        }
        match inotify::add_watch(fd, dir, EVENTS) {
            Ok(wd) => {
                self.watch = Some((dir.to_path_buf(), wd));
                true
            }
            Err(_) => false,
        }
    }
}

/// The folder to watch and the file name to wait for. A symlinked file is
/// followed, since edits land next to the real file.
fn split(path: &Path) -> (PathBuf, std::ffi::OsString) {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = match real.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let name = real.file_name().unwrap_or(OsStr::new("")).to_os_string();
    (dir, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("verk-watch-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Runs `f` on another thread after a moment, and times how long `wait` took.
    fn timed(path: &Path, f: impl FnOnce() + Send + 'static) -> Duration {
        let mut w = Waker::new();
        // Set the watch up before anything changes.
        w.wait(path, Duration::from_millis(1));
        let t = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            f();
        });
        let start = Instant::now();
        w.wait(path, Duration::from_secs(5));
        t.join().unwrap();
        start.elapsed()
    }

    #[test]
    fn a_write_wakes_it_early() {
        let d = scratch("write");
        let p = d.join("todo.txt");
        std::fs::write(&p, "a\n").unwrap();
        let q = p.clone();
        let took = timed(&p, move || std::fs::write(&q, "b\n").unwrap());
        assert!(took < Duration::from_secs(2), "took {took:?}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_rename_over_the_file_wakes_it() {
        let d = scratch("rename");
        let p = d.join("todo.txt");
        std::fs::write(&p, "a\n").unwrap();
        let (q, tmp) = (p.clone(), d.join(".todo.tmp"));
        let took = timed(&p, move || {
            std::fs::write(&tmp, "b\n").unwrap();
            std::fs::rename(&tmp, &q).unwrap();
        });
        assert!(took < Duration::from_secs(2), "took {took:?}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn other_files_in_the_folder_do_not_wake_it() {
        let d = scratch("other");
        let p = d.join("todo.txt");
        std::fs::write(&p, "a\n").unwrap();
        let mut w = Waker::new();
        w.wait(&p, Duration::from_millis(1));
        let other = d.join("notes.txt");
        let t = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            std::fs::write(other, "x\n").unwrap();
        });
        let start = Instant::now();
        w.wait(&p, Duration::from_millis(300));
        t.join().unwrap();
        assert!(start.elapsed() >= Duration::from_millis(290));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_missing_folder_falls_back_to_the_timeout() {
        let mut w = Waker::new();
        let start = Instant::now();
        w.wait(
            Path::new("/nonexistent-verk-dir/todo.txt"),
            Duration::from_millis(60),
        );
        assert!(start.elapsed() >= Duration::from_millis(55));
        assert!(w.watch.is_none());
    }
}
