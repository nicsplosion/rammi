//! Prices and changes as text, the rows' columns for a width, and the ticker's strip.

use crate::quotes::{Quote, spark_levels};

/// `97,012`, `6,032.38`, `0.1234`, `0.000012`.
pub fn price(p: f64) -> String {
    let a = p.abs();
    let text = if a >= 10_000.0 {
        format!("{p:.0}")
    } else if a >= 1.0 {
        format!("{p:.2}")
    } else if a >= 0.01 {
        format!("{p:.4}")
    } else {
        format!("{p:.6}")
    };
    group_thousands(&text)
}

fn group_thousands(text: &str) -> String {
    let (sign, rest) = text.strip_prefix('-').map_or(("", text), |r| ("-", r));
    let (int, frac) = rest
        .split_once('.')
        .map_or((rest, None), |(i, f)| (i, Some(f)));
    let mut out = String::new();
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    match frac {
        Some(f) => format!("{sign}{out}.{f}"),
        None => format!("{sign}{out}"),
    }
}

/// `+1.23%`, `-0.91%`; empty when unknown.
pub fn change(c: Option<f64>) -> String {
    c.map(|c| format!("{c:+.2}%")).unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Flat,
}

pub fn dir(c: Option<f64>) -> Dir {
    match c {
        Some(c) if c > 0.0 => Dir::Up,
        Some(c) if c < 0.0 => Dir::Down,
        _ => Dir::Flat,
    }
}

/// Column widths of the rows, within `width`: the sparkline shrinks first, then the change
/// goes, then the symbol is cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cols {
    pub sym: usize,
    pub price: usize,
    pub change: usize,
    pub spark: usize,
}

/// Narrowest sparkline worth drawing.
const MIN_SPARK: usize = 4;
const SPARK_GAP: usize = 2;

pub fn columns(width: usize, sym: usize, price: usize, change: usize, spark: usize) -> Cols {
    let mut c = Cols {
        sym,
        price,
        change: 0,
        spark: 0,
    };
    if sym + 1 + price > width {
        if width >= price + 2 {
            c.sym = width - price - 1;
        } else {
            c.sym = width;
            c.price = 0;
        }
        return c;
    }
    let mut used = sym + 1 + price;
    if change > 0 && used + 1 + change <= width {
        c.change = change;
        used += 1 + change;
    }
    let room = width.saturating_sub(used + SPARK_GAP);
    if room >= MIN_SPARK.min(spark) && spark > 0 {
        c.spark = spark.min(room);
    }
    c
}

impl Cols {
    /// Where the price, change and sparkline start in a row `width` wide; the room left
    /// over goes after the symbol.
    pub fn xs(&self, width: usize) -> (usize, usize, usize) {
        let spark_x = width - self.spark;
        let change_end = if self.spark > 0 {
            spark_x - SPARK_GAP
        } else {
            width
        };
        let change_x = change_end - self.change;
        let price_end = if self.change > 0 {
            change_x - 1
        } else {
            change_end
        };
        (price_end.saturating_sub(self.price), change_x, spark_x)
    }
}

/// What a cell of the ticker is, for its color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Symbol,
    Price,
    /// A price or change kept from before a failed fetch.
    Stale,
    Change(Dir),
    /// A sparkline bar, level 0..=7.
    Spark(usize),
    Gap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub part: Part,
}

const SEPARATOR: &str = "   ·   ";

/// One loop of the ticker: `AAPL 195.20 +1.20% ▁▃▅` for each quote, then a separator.
/// `None` quotes are symbols without a price yet.
pub fn strip(items: &[(String, Option<&Quote>, bool)], spark: usize) -> Vec<Cell> {
    let mut out = Vec::new();
    let push = |out: &mut Vec<Cell>, s: &str, part: Part| {
        out.extend(s.chars().map(|ch| Cell { ch, part }));
    };
    for (label, q, stale) in items {
        push(&mut out, label, Part::Symbol);
        push(&mut out, " ", Part::Gap);
        let Some(q) = q else {
            push(&mut out, "…", Part::Stale);
            push(&mut out, SEPARATOR, Part::Gap);
            continue;
        };
        let p = if *stale { Part::Stale } else { Part::Price };
        push(&mut out, &price(q.price), p);
        let c = change(q.change_pct);
        if !c.is_empty() {
            push(&mut out, " ", Part::Gap);
            let part = if *stale {
                Part::Stale
            } else {
                Part::Change(dir(q.change_pct))
            };
            push(&mut out, &c, part);
        }
        let levels = spark_levels(&q.series, spark);
        if !levels.is_empty() {
            push(&mut out, " ", Part::Gap);
            out.extend(levels.into_iter().map(|l| Cell {
                ch: crate::quotes::BARS[l],
                part: Part::Spark(l),
            }));
        }
        push(&mut out, SEPARATOR, Part::Gap);
    }
    out
}

/// `width` cells of the strip from `offset`, wrapping around; a strip that fits is shown
/// whole, without its last separator, and doesn't move.
pub fn window(strip: &[Cell], offset: usize, width: usize) -> Vec<Cell> {
    let fits = strip.len().saturating_sub(SEPARATOR.chars().count());
    if strip.is_empty() {
        return Vec::new();
    }
    if fits <= width {
        return strip[..fits].to_vec();
    }
    (0..width)
        .map(|i| strip[(offset + i) % strip.len()])
        .collect()
}

/// Whether the strip has to scroll in `width`.
pub fn scrolls(strip: &[Cell], width: usize) -> bool {
    strip.len().saturating_sub(SEPARATOR.chars().count()) > width
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices() {
        assert_eq!(price(97012.4), "97,012");
        assert_eq!(price(6032.375), "6,032.38");
        assert_eq!(price(195.2), "195.20");
        assert_eq!(price(0.12345), "0.1235");
        assert_eq!(price(0.0000123), "0.000012");
        assert_eq!(price(-1234.5), "-1,234.50");
        assert_eq!(price(1_234_567.0), "1,234,567");
    }

    #[test]
    fn changes() {
        assert_eq!(change(Some(1.234)), "+1.23%");
        assert_eq!(change(Some(-0.905)), "-0.91%");
        assert_eq!(change(None), "");
        assert_eq!(dir(Some(0.0)), Dir::Flat);
        assert_eq!(dir(Some(-2.0)), Dir::Down);
    }

    #[test]
    fn columns_give_way_in_order() {
        let full = columns(48, 5, 8, 6, 16);
        assert_eq!(
            full,
            Cols {
                sym: 5,
                price: 8,
                change: 6,
                spark: 16
            }
        );
        assert_eq!(full.xs(48), (15, 24, 32));
        assert_eq!(columns(30, 5, 8, 6, 16).spark, 7, "spark shrinks");
        assert_eq!(
            columns(22, 5, 8, 6, 16),
            Cols {
                sym: 5,
                price: 8,
                change: 6,
                spark: 0
            }
        );
        assert_eq!(
            columns(16, 5, 8, 6, 16),
            Cols {
                sym: 5,
                price: 8,
                change: 0,
                spark: 0
            }
        );
        assert_eq!(
            columns(12, 5, 8, 6, 16),
            Cols {
                sym: 3,
                price: 8,
                change: 0,
                spark: 0
            }
        );
        assert_eq!(
            columns(5, 5, 8, 6, 16),
            Cols {
                sym: 5,
                price: 0,
                change: 0,
                spark: 0
            }
        );
        let c = columns(21, 5, 8, 6, 0);
        assert_eq!((c.spark, c.xs(21)), (0, (6, 15, 21)));
    }

    fn q(p: f64, c: f64) -> Quote {
        Quote {
            label: String::new(),
            price: p,
            change_pct: Some(c),
            series: vec![1.0, 2.0, 3.0],
            currency: "usd".into(),
        }
    }

    fn text(cells: &[Cell]) -> String {
        cells.iter().map(|c| c.ch).collect()
    }

    #[test]
    fn ticker_strip_and_scrolling() {
        let (a, b) = (q(195.2, 1.2), q(97012.0, -0.4));
        let items = vec![
            ("AAPL".to_string(), Some(&a), false),
            ("BTC".to_string(), Some(&b), true),
            ("NEW".to_string(), None, false),
        ];
        let s = strip(&items, 3);
        assert_eq!(
            text(&s),
            "AAPL 195.20 +1.20% ▁▅█   ·   BTC 97,012 -0.40% ▁▅█   ·   NEW …   ·   "
        );
        assert_eq!(s[12].part, Part::Change(Dir::Up));
        let btc_price = text(&s).chars().position(|c| c == ',').unwrap();
        assert_eq!(s[btc_price].part, Part::Stale);

        assert_eq!(
            text(&window(&s, 0, 200)),
            text(&s).trim_end_matches(SEPARATOR)
        );
        assert!(!scrolls(&s, 200));
        assert!(scrolls(&s, 20));
        assert_eq!(text(&window(&s, 0, 4)), "AAPL");
        assert_eq!(text(&window(&s, 5, 6)), "195.20");
        let len = s.len();
        assert_eq!(
            text(&window(&s, len - 3, 7)),
            "   AAPL",
            "wraps to the start"
        );
        assert_eq!(window(&s, len, 4), window(&s, 0, 4));
        assert!(window(&[], 3, 10).is_empty());
    }
}
