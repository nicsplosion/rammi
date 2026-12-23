//! Free, keyless sources: Yahoo's chart endpoint for stocks/ETFs/indices (unofficial: it
//! is the one Yahoo's own pages use, with no promise it stays), CoinGecko's simple/price
//! and market_chart for crypto. Both are rate-limited; fetch every few minutes at most.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Quote {
    /// What the box shows: AAPL, ^GSPC, BTC.
    pub label: String,
    pub price: f64,
    /// Percent change against the previous close (stocks) or 24 h ago (crypto).
    pub change_pct: Option<f64>,
    /// Prices over the last day, oldest first.
    #[serde(default)]
    pub series: Vec<f64>,
    /// Lowercase, e.g. `usd`; empty when the source doesn't say.
    #[serde(default)]
    pub currency: String,
}

/// Says what is asking, plainly.
const UA: &str = concat!("stok/", env!("CARGO_PKG_VERSION"));

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .user_agent(UA)
        .build()
        .into()
}

fn get_json(agent: &ureq::Agent, url: &str) -> Result<Value, String> {
    let body = agent
        .get(url)
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&body).map_err(|e| e.to_string())
}

/// `text` for one part of a URL's path or query: everything but letters, digits and
/// `-._~` percent-encoded.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn yahoo_url(symbol: &str) -> String {
    format!(
        "https://query1.finance.yahoo.com/v8/finance/chart/{}?range=1d&interval=15m",
        encoded(symbol)
    )
}

pub fn parse_yahoo(v: &Value) -> Result<Quote, String> {
    let r = v.pointer("/chart/result/0").ok_or("no chart result")?;
    let meta = r.get("meta").ok_or("no meta")?;
    let label = meta
        .get("symbol")
        .and_then(Value::as_str)
        .ok_or("no symbol")?
        .to_string();
    let price = meta
        .get("regularMarketPrice")
        .and_then(Value::as_f64)
        .ok_or("no price")?;
    let prev = meta.get("chartPreviousClose").and_then(Value::as_f64);
    let series = r
        .pointer("/indicators/quote/0/close")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    let currency = meta
        .get("currency")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_lowercase();
    Ok(Quote {
        label,
        price,
        change_pct: prev.filter(|p| *p != 0.0).map(|p| (price - p) / p * 100.0),
        series,
        currency,
    })
}

pub fn stock(agent: &ureq::Agent, symbol: &str) -> Result<Quote, String> {
    get_json(agent, &yahoo_url(symbol)).and_then(|v| parse_yahoo(&v))
}

pub fn coingecko_url(ids: &[String], vs: &str) -> String {
    format!(
        "https://api.coingecko.com/api/v3/simple/price?ids={}&vs_currencies={}&include_24hr_change=true",
        ids.iter()
            .map(|id| encoded(id))
            .collect::<Vec<_>>()
            .join(","),
        encoded(vs)
    )
}

pub fn market_chart_url(id: &str, vs: &str) -> String {
    format!(
        "https://api.coingecko.com/api/v3/coins/{}/market_chart?vs_currency={}&days=1",
        encoded(id),
        encoded(vs)
    )
}

/// Ticker-style labels for common CoinGecko ids; others are shown uppercased.
pub fn crypto_label(id: &str) -> String {
    let known = match id {
        "bitcoin" => "BTC",
        "ethereum" => "ETH",
        "solana" => "SOL",
        "dogecoin" => "DOGE",
        "cardano" => "ADA",
        "ripple" => "XRP",
        "litecoin" => "LTC",
        "monero" => "XMR",
        "polkadot" => "DOT",
        "chainlink" => "LINK",
        "tether" => "USDT",
        "usd-coin" => "USDC",
        "binancecoin" => "BNB",
        "avalanche-2" => "AVAX",
        "tron" => "TRX",
        "stellar" => "XLM",
        _ => return id.to_uppercase(),
    };
    known.into()
}

/// Quotes in the order of `ids`, each paired with its id; ids missing from the reply get an
/// error.
pub fn parse_coingecko(
    v: &Value,
    ids: &[String],
    vs: &str,
) -> Vec<(String, Result<Quote, String>)> {
    ids.iter()
        .map(|id| {
            let q = v
                .get(id)
                .and_then(|c| Some((c.get(vs)?.as_f64()?, c)))
                .map(|(price, c)| Quote {
                    label: crypto_label(id),
                    price,
                    change_pct: c.get(format!("{vs}_24h_change")).and_then(Value::as_f64),
                    series: Vec::new(),
                    currency: vs.to_string(),
                })
                .ok_or_else(|| "not in CoinGecko reply".to_string());
            (id.clone(), q)
        })
        .collect()
}

pub fn crypto(
    agent: &ureq::Agent,
    ids: &[String],
    vs: &str,
) -> Vec<(String, Result<Quote, String>)> {
    if ids.is_empty() {
        return Vec::new();
    }
    match get_json(agent, &coingecko_url(ids, vs)) {
        Ok(v) => parse_coingecko(&v, ids, vs),
        Err(e) => ids
            .iter()
            .map(|id| (id.clone(), Err(format!("CoinGecko: {e}"))))
            .collect(),
    }
}

/// `{"prices": [[ms, price], …]}`: the prices, oldest first.
pub fn parse_market_chart(v: &Value) -> Result<Vec<f64>, String> {
    let prices = v
        .get("prices")
        .and_then(Value::as_array)
        .ok_or("no prices")?;
    Ok(prices
        .iter()
        .filter_map(|p| p.get(1).and_then(Value::as_f64))
        .collect())
}

pub fn crypto_series(agent: &ureq::Agent, id: &str, vs: &str) -> Result<Vec<f64>, String> {
    get_json(agent, &market_chart_url(id, vs)).and_then(|v| parse_market_chart(&v))
}

pub const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// The series resampled to at most `width` points, each as a level 0..=7 between the
/// series' min and max.
pub fn spark_levels(series: &[f64], width: usize) -> Vec<usize> {
    if series.is_empty() || width == 0 {
        return Vec::new();
    }
    let pts: Vec<f64> = if series.len() <= width {
        series.to_vec()
    } else {
        (0..width)
            .map(|i| series[i * (series.len() - 1) / (width - 1).max(1)])
            .collect()
    };
    let (lo, hi) = pts
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), &p| (lo.min(p), hi.max(p)));
    pts.iter()
        .map(|&p| {
            let t = if hi > lo { (p - lo) / (hi - lo) } else { 0.5 };
            ((t * 7.0).round() as usize).min(7)
        })
        .collect()
}

/// A series of fewer than `n` points stretched to `n` by straight lines between them, so a
/// short day chart still fills its row; longer ones are returned as they are.
pub fn stretched(series: &[f64], n: usize) -> Vec<f64> {
    if series.len() < 2 || series.len() >= n {
        return series.to_vec();
    }
    let last = (series.len() - 1) as f64;
    (0..n)
        .map(|i| {
            let t = i as f64 * last / (n - 1) as f64;
            let (k, f) = (t.floor() as usize, t.fract());
            let next = series[(k + 1).min(series.len() - 1)];
            series[k] + (next - series[k]) * f
        })
        .collect()
}

/// One block character per point, scaled between the series' min and max.
pub fn sparkline(series: &[f64], width: usize) -> String {
    spark_levels(series, width)
        .into_iter()
        .map(|l| BARS[l])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yahoo_reply() {
        let v: Value = serde_json::from_str(
            r#"{"chart":{"result":[{"meta":{"symbol":"AAPL","currency":"USD","regularMarketPrice":110.0,"chartPreviousClose":100.0},
                "indicators":{"quote":[{"close":[100.0,null,105.0,110.0]}]}}],"error":null}}"#,
        )
        .unwrap();
        let q = parse_yahoo(&v).unwrap();
        assert_eq!(q.label, "AAPL");
        assert_eq!(q.currency, "usd");
        assert!((q.change_pct.unwrap() - 10.0).abs() < 1e-9);
        assert_eq!(q.series, [100.0, 105.0, 110.0]);
    }

    #[test]
    fn symbols_are_encoded_into_addresses() {
        assert!(yahoo_url("^GSPC").contains("/chart/%5EGSPC?range"));
        assert!(yahoo_url("BRK-B").contains("/chart/BRK-B?"));
        assert!(yahoo_url("A/../B?x=1&y").contains("/chart/A%2F..%2FB%3Fx%3D1%26y?range"));
        let ids = vec!["bitcoin".to_string(), "a b".to_string()];
        assert!(coingecko_url(&ids, "usd").contains("ids=bitcoin,a%20b&vs_currencies=usd&"));
        assert!(market_chart_url("x&y", "usd").contains("/coins/x%26y/market_chart?"));
    }

    #[test]
    fn coingecko_reply() {
        let v: Value =
            serde_json::from_str(r#"{"bitcoin":{"usd":46588,"usd_24h_change":-0.91}}"#).unwrap();
        let ids = vec!["bitcoin".to_string(), "dogecoin".to_string()];
        let r = parse_coingecko(&v, &ids, "usd");
        let q = r[0].1.as_ref().unwrap();
        assert_eq!((q.label.as_str(), q.price), ("BTC", 46588.0));
        assert_eq!(
            r[1],
            ("dogecoin".into(), Err("not in CoinGecko reply".into()))
        );
    }

    #[test]
    fn market_chart_reply() {
        let v: Value =
            serde_json::from_str(r#"{"prices":[[1,10.5],[2,11.0],[3]],"market_caps":[]}"#).unwrap();
        assert_eq!(parse_market_chart(&v).unwrap(), [10.5, 11.0]);
        assert!(parse_market_chart(&serde_json::json!({"error": "x"})).is_err());
    }

    #[test]
    fn labels() {
        assert_eq!(crypto_label("ethereum"), "ETH");
        assert_eq!(crypto_label("pepe"), "PEPE");
    }

    #[test]
    fn sparklines() {
        assert_eq!(sparkline(&[1.0, 2.0, 3.0], 10), "▁▅█");
        assert_eq!(sparkline(&[5.0, 5.0], 4), "▅▅");
        assert_eq!(
            sparkline(&(0..100).map(f64::from).collect::<Vec<_>>(), 8)
                .chars()
                .count(),
            8
        );
        assert_eq!(sparkline(&[], 8), "");
    }

    #[test]
    fn short_series_stretch_to_the_width() {
        assert_eq!(stretched(&[0.0, 10.0], 3), [0.0, 5.0, 10.0]);
        assert_eq!(
            stretched(&[1.0, 2.0, 3.0], 2),
            [1.0, 2.0, 3.0],
            "long enough"
        );
        assert_eq!(
            stretched(&[4.0], 5),
            [4.0],
            "one point: nothing to draw between"
        );
        let s = stretched(&[0.0, 3.0, 1.0], 9);
        assert_eq!((s.len(), s[0], s[4], s[8]), (9, 0.0, 3.0, 1.0));
    }
}
