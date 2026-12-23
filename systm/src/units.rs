//! Numbers for the edges: memory in GB (binary, as free and btop count it), rates in
//! decimal units (as link speeds are given).

const GIB: f64 = (1u64 << 30) as f64;

/// `12.9/31 GB`: used with a decimal (none from 100 on), the total rounded.
pub fn gb_of(used: u64, total: u64) -> String {
    format!("{}/{:.0} GB", gb_num(used), total as f64 / GIB)
}

/// `6.1 GB`, `512 MB`.
pub fn bytes(b: u64) -> String {
    let g = b as f64 / GIB;
    if g >= 1.0 {
        format!("{} GB", gb_num(b))
    } else {
        format!("{:.0} MB", b as f64 / (1u64 << 20) as f64)
    }
}

fn gb_num(b: u64) -> String {
    let g = b as f64 / GIB;
    if g >= 99.95 {
        format!("{g:.0}")
    } else {
        format!("{g:.1}")
    }
}

/// `1.9T`, `89G`, `219M`: disk sizes, binary like df -h, a decimal below 10.
pub fn size_short(b: u64) -> String {
    let units = [
        ("T", 1u64 << 40),
        ("G", 1 << 30),
        ("M", 1 << 20),
        ("K", 1 << 10),
    ];
    for (name, size) in units {
        let v = b as f64 / size as f64;
        if v >= 0.95 {
            return if v < 9.95 {
                format!("{v:.1}{name}")
            } else {
                format!("{v:.0}{name}")
            };
        }
    }
    format!("{b}B")
}

const RATE_UNITS: [(&str, f64); 4] = [("B", 1.0), ("KB", 1e3), ("MB", 1e6), ("GB", 1e9)];

/// `12 MB/s`, `0.4 MB/s`, `56 KB/s`: the largest unit the rate is at least a tenth of,
/// one decimal below 10.
pub fn rate(bps: f64) -> String {
    let bps = bps.max(0.0);
    let (name, size) = RATE_UNITS
        .iter()
        .rev()
        .find(|(_, size)| bps >= size * 0.095)
        .copied()
        .unwrap_or(RATE_UNITS[0]);
    let v = bps / size;
    if v < 9.95 && size > 1.0 {
        format!("{v:.1} {name}/s")
    } else {
        format!("{v:.0} {name}/s")
    }
}

/// `12M`, `0.4M`, `56K`, `5B`: `rate` without the space and `B/s`, for tight rows.
pub fn rate_brief(bps: f64) -> String {
    let r = rate(bps);
    let r = r.trim_end_matches("/s").replace(' ', "");
    match r.strip_suffix('B') {
        Some(v) if v.ends_with(|c: char| c.is_ascii_alphabetic()) => v.to_string(),
        _ => r,
    }
}

/// `100M`, `5K`, `2G`: a round scale value, short.
pub fn rate_short(bps: f64) -> String {
    let (name, size) = RATE_UNITS
        .iter()
        .rev()
        .find(|(_, size)| bps >= *size)
        .copied()
        .unwrap_or(RATE_UNITS[0]);
    let name = name.trim_end_matches('B');
    let name = if name.is_empty() { "B" } else { name };
    format!("{}{name}", fmt_trim(bps / size))
}

fn fmt_trim(v: f64) -> String {
    if (v - v.round()).abs() < 0.05 {
        format!("{:.0}", v.round())
    } else {
        format!("{v:.1}")
    }
}

/// The smallest 1, 2 or 5 × 10ⁿ at or above `v` (`v` > 0).
pub fn nice_ceil(v: f64) -> f64 {
    if v <= 0.0 || !v.is_finite() {
        return 1.0;
    }
    let mag = 10f64.powf(v.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|m| m * mag)
        .find(|&s| s >= v * (1.0 - 1e-9))
        .unwrap_or(10.0 * mag)
}

/// `1.1 GHz`, `450 MHz`.
pub fn mhz(mhz: f64) -> String {
    if mhz < 999.5 {
        format!("{mhz:.0} MHz")
    } else {
        format!("{:.1} GHz", mhz / 1000.0)
    }
}

/// `2h 41m`, `12m`, `1d 3h` (whole minutes, rounded down).
pub fn duration(secs: f64) -> String {
    let m = (secs.max(0.0) / 60.0) as u64;
    let (d, h, m) = (m / 1440, m / 60 % 24, m % 60);
    match (d, h) {
        (0, 0) => format!("{m}m"),
        (0, h) => format!("{h}h {m}m"),
        (d, h) => format!("{d}d {h}h"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory() {
        let gib = 1u64 << 30;
        assert_eq!(gb_of(gib * 129 / 10, 32_383_420 * 1024), "12.9/31 GB");
        assert_eq!(gb_of(gib * 120, gib * 128), "120/128 GB");
        assert_eq!(bytes(gib * 61 / 10), "6.1 GB");
        assert_eq!(bytes(512 << 20), "512 MB");
    }

    #[test]
    fn rates() {
        assert_eq!(rate(12e6), "12 MB/s");
        assert_eq!(rate(4e5), "0.4 MB/s");
        assert_eq!(rate(56e3), "56 KB/s");
        assert_eq!(rate(120.0), "0.1 KB/s");
        assert_eq!(rate(5.0), "5 B/s");
        assert_eq!(rate(0.0), "0 B/s");
        assert_eq!(rate(-1.0), "0 B/s");
        assert_eq!(rate(2.5e9), "2.5 GB/s");
        assert_eq!(rate_short(1e8), "100M");
        assert_eq!(rate_short(5e3), "5K");
        assert_eq!(rate_short(2e9), "2G");
        assert_eq!(rate_short(500.0), "500B");
        assert_eq!(
            [
                rate_brief(12e6),
                rate_brief(4e5),
                rate_brief(56e3),
                rate_brief(5.0)
            ],
            ["12M", "0.4M", "56K", "5B"]
        );
    }

    #[test]
    fn nice_steps() {
        assert_eq!(nice_ceil(1.0), 1.0);
        assert_eq!(nice_ceil(1.2), 2.0);
        assert_eq!(nice_ceil(3.0), 5.0);
        assert_eq!(nice_ceil(7e6), 1e7);
        assert_eq!(nice_ceil(0.0), 1.0);
        assert!((nice_ceil(0.03) - 0.05).abs() < 1e-12);
    }

    #[test]
    fn clocks_and_durations() {
        assert_eq!(mhz(2150.0), "2.1 GHz");
        assert_eq!(mhz(450.0), "450 MHz");
        assert_eq!(duration(161.0 * 60.0), "2h 41m");
        assert_eq!(duration(12.0 * 60.0), "12m");
        assert_eq!(duration(27.0 * 3600.0), "1d 3h");
    }
}
