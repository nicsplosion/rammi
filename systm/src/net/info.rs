//! The info text: the interface's IPv4 address (`ip -o -4 addr`) and, on Wi-Fi, the network
//! and signal (`iw dev <if> link`); both run as the user, no root needed. Each is run
//! only while shown, at most every `EVERY`, and on a thread of its own (`Lookup`): either
//! can take a while, and the panel must not wait for them.

use std::process::Command;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

pub const EVERY: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wifi {
    pub ssid: String,
    pub dbm: Option<i32>,
}

/// The first `inet a.b.c.d/nn` in `ip -o -4 addr show dev <if>`.
pub fn parse_ip(text: &str) -> Option<String> {
    let mut words = text.split_whitespace();
    words.find(|&w| w == "inet")?;
    let addr = words.next()?;
    Some(addr.split('/').next()?.to_string())
}

pub fn parse_iw(text: &str) -> Option<Wifi> {
    let mut ssid = None;
    let mut dbm = None;
    for line in text.lines().map(str::trim) {
        if let Some(s) = line.strip_prefix("SSID: ") {
            ssid = Some(s.to_string());
        } else if let Some(s) = line.strip_prefix("signal: ") {
            dbm = s.split_whitespace().next().and_then(|v| v.parse().ok());
        }
    }
    Some(Wifi { ssid: ssid?, dbm })
}

/// TCP connections in the established state in a `/proc/net/tcp` or `tcp6` table (state
/// `01`, the fourth column).
pub fn parse_tcp(text: &str) -> usize {
    text.lines()
        .skip(1)
        .filter(|l| l.split_whitespace().nth(3) == Some("01"))
        .count()
}

/// Established TCP connections, IPv4 and IPv6; `None` when neither table reads.
pub fn tcp_established() -> Option<usize> {
    let counts: Vec<usize> = ["/proc/net/tcp", "/proc/net/tcp6"]
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .map(|t| parse_tcp(&t))
        .collect();
    (!counts.is_empty()).then(|| counts.iter().sum())
}

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn ip(iface: &str) -> Option<String> {
    parse_ip(&run("ip", &["-o", "-4", "addr", "show", "dev", iface])?)
}

pub fn wifi(iface: &str) -> Option<Wifi> {
    parse_iw(&run("iw", &["dev", iface, "link"])?)
}

/// What a `Lookup` found: the address and the Wi-Fi link, each `None` when not asked
/// for or not there.
pub type Found = (Option<String>, Option<Wifi>);

/// One run of `ip` and `iw` for an interface, off the caller's thread.
pub struct Lookup(Receiver<Found>);

impl Lookup {
    pub fn start(iface: &str, want_ip: bool, want_wifi: bool) -> Lookup {
        let (tx, rx) = mpsc::channel();
        let iface = iface.to_string();
        std::thread::spawn(move || {
            let ip = want_ip.then(|| ip(&iface)).flatten();
            let wifi = want_wifi.then(|| wifi(&iface)).flatten();
            let _ = tx.send((ip, wifi));
        });
        Lookup(rx)
    }

    /// The answer once it is in, waiting up to `wait` for it. A lookup that died counts as
    /// one that found nothing.
    pub fn poll(&self, wait: Duration) -> Option<Found> {
        match self.0.recv_timeout(wait) {
            Ok(found) => Some(found),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some((None, None)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lookup_answers_off_thread_even_for_no_interface() {
        let l = Lookup::start("no-such-interface0", true, true);
        assert_eq!(l.poll(Duration::from_secs(10)), Some((None, None)));
    }

    #[test]
    fn parses_ip() {
        let line = "3: wlan0    inet 203.0.113.227/24 brd 203.0.113.255 scope global dynamic noprefixroute wlan0\\       valid_lft 78183sec preferred_lft 78183sec";
        assert_eq!(parse_ip(line).as_deref(), Some("203.0.113.227"));
        assert_eq!(parse_ip(""), None);
    }

    #[test]
    fn counts_established_tcp() {
        let text = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 3500007F:0035 00000000:0000 0A 00000000:00000000 00:00000000 00000000   193        0 7781 1 0000000000000000 100 0 0 10 0
   1: E37100CB:A3B2 0A6433C6:01BB 01 00000000:00000000 02:0000068E 00000000  1000        0 91212 2 0000000000000000 20 4 30 10 -1
   2: E37100CB:B110 146433C6:01BB 01 00000000:00000000 02:00000A2C 00000000  1000        0 91300 2 0000000000000000 21 4 28 10 -1
   3: E37100CB:C001 146433C6:01BB 06 00000000:00000000 03:00000A2C 00000000     0        0 0 3 0000000000000000
";
        assert_eq!(parse_tcp(text), 2, "listening and time-wait aren't");
        assert_eq!(parse_tcp(""), 0);
        let _ = tcp_established();
    }

    #[test]
    fn parses_iw() {
        let text = "Connected to 84:78:48:de:78:d3 (on wlan0)
\tSSID: Some Network
\tfreq: 6135.0
\tsignal: -43 dBm
\trx bitrate: 2593.5 MBit/s 160MHz EHT-MCS 12 EHT-NSS 2 EHT-GI 0
";
        assert_eq!(
            parse_iw(text),
            Some(Wifi {
                ssid: "Some Network".into(),
                dbm: Some(-43)
            })
        );
        assert_eq!(parse_iw("Not connected.\n"), None);
    }
}
