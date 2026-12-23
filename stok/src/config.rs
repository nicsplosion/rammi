//! Settings, stored as TOML in `$XDG_CONFIG_HOME/stok/config.toml`.

use std::path::Path;

use rammi::colors::Colors;
use rammi::frame::FrameMode;
use rammi::host::HostConfig;
use rammi::hud::FrameStyle;
use rammi::panel::Panel;
use serde::{Deserialize, Serialize};

pub const APP: &str = "stok";

/// Narrowest panel: the settings list needs this much.
const MIN_COLS: u16 = 44;
/// Lowest panel in rows mode, frame included, so the settings list has room.
const MIN_ROWS: u16 = 7;
/// The ticker panel: frame and three rows, the ticker in the middle one.
const TICKER_ROWS: u16 = 5;
const TICKER_COLS: u16 = 72;
/// A filling sparkline's columns at the default panel size.
const FILL_SPARK: u16 = 16;
pub const MARKET_UP: rammi::color::Rgb = (0x5f, 0xd7, 0x87);
pub const MARKET_DOWN: rammi::color::Rgb = (0xff, 0x5f, 0x5f);

/// The shortest refresh: both sources are free and rate-limited.
pub const MIN_REFRESH_MINUTES: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Yahoo symbols: stocks (AAPL), ETFs (VTI), indices (^GSPC).
    pub stocks: Vec<String>,
    /// CoinGecko ids (bitcoin, ethereum).
    pub crypto: Vec<String>,
    /// For crypto; stocks are in their exchange's currency.
    pub currency: String,
    pub refresh_minutes: u32,
    /// Sparkline columns: a number (0 hides them), or "fill" for the room the row has left.
    pub spark_width: SparkWidth,
    /// How the sparklines are drawn.
    pub graph: Graph,
    pub display: Display,
    pub change_colors: ChangeColors,
    /// Rows mode with more symbols than rows: seconds between steps up a row (0 is off).
    pub scroll_seconds: u32,
    #[serde(skip_serializing_if = "FrameMode::is_default")]
    pub frame: FrameMode,
    /// The frame's HUD details (the rows under Frame).
    #[serde(skip_serializing_if = "FrameStyle::is_default")]
    pub frame_style: FrameStyle,
    pub colors: Colors,
    pub panel: Panel,
    #[serde(skip_serializing_if = "HostConfig::is_default")]
    pub host: HostConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            stocks: vec!["^GSPC".into(), "AAPL".into(), "NVDA".into()],
            crypto: vec!["bitcoin".into(), "ethereum".into()],
            currency: "usd".into(),
            refresh_minutes: 5,
            spark_width: SparkWidth::Fill,
            graph: Graph::default(),
            display: Display::default(),
            change_colors: ChangeColors::default(),
            scroll_seconds: 4,
            frame: FrameMode::default(),
            frame_style: FrameStyle::default(),
            colors: Colors::default(),
            panel: Panel::default(),
            host: HostConfig::default(),
        }
    }
}

/// The sparkline width: the room left in the row, or a fixed number of columns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "SparkRepr", into = "SparkRepr")]
pub enum SparkWidth {
    #[default]
    Fill,
    /// 0 is off.
    Cols(usize),
}

/// In TOML: `spark_width = "fill"` or a number.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum SparkRepr {
    Cols(usize),
    Name(String),
}

impl TryFrom<SparkRepr> for SparkWidth {
    type Error = String;
    fn try_from(r: SparkRepr) -> Result<Self, String> {
        match r {
            SparkRepr::Cols(n) => Ok(SparkWidth::Cols(n)),
            SparkRepr::Name(s) if s.eq_ignore_ascii_case("fill") => Ok(SparkWidth::Fill),
            SparkRepr::Name(s) => Err(format!("spark_width: \"{s}\" (a number or \"fill\")")),
        }
    }
}

impl From<SparkWidth> for SparkRepr {
    fn from(w: SparkWidth) -> Self {
        match w {
            SparkWidth::Fill => SparkRepr::Name("fill".into()),
            SparkWidth::Cols(n) => SparkRepr::Cols(n),
        }
    }
}

impl SparkWidth {
    /// The most columns, within a row `room` wide.
    pub fn within(self, room: usize) -> usize {
        match self {
            SparkWidth::Fill => room,
            SparkWidth::Cols(n) => n.min(room),
        }
    }

    pub fn name(self) -> String {
        match self {
            SparkWidth::Fill => "fill".into(),
            SparkWidth::Cols(0) => "off".into(),
            SparkWidth::Cols(n) => format!("{n} cols"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Graph {
    /// Braille dots, two points a cell, filled from the bottom (like systm's graphs).
    #[default]
    Dots,
    /// Block bars, one point a cell.
    Bars,
}

impl Graph {
    pub fn name(self) -> &'static str {
        match self {
            Graph::Dots => "dots",
            Graph::Bars => "bars",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Display {
    /// One row per symbol: symbol, price, change, sparkline.
    #[default]
    Rows,
    /// One line scrolling right to left.
    Ticker,
}

impl Display {
    pub fn name(self) -> &'static str {
        match self {
            Display::Rows => "rows",
            Display::Ticker => "ticker",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeColors {
    /// The gradient's top for gains, its bottom for losses.
    #[default]
    Theme,
    /// Green and red.
    Market,
}

impl ChangeColors {
    pub fn name(self) -> &'static str {
        match self {
            ChangeColors::Theme => "theme",
            ChangeColors::Market => "green/red",
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Config, String> {
        let mut c: Config = rammi::config::load(path)?;
        c.colors.normalize();
        c.refresh_minutes = c.refresh_minutes.clamp(MIN_REFRESH_MINUTES, 60);
        c.currency = c.currency.trim().to_lowercase();
        if c.currency.is_empty() {
            c.currency = "usd".into();
        }
        (c.panel.width, c.panel.height) = c.panel_px();
        Ok(c)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        rammi::config::save(path, self)
    }

    pub fn symbol_count(&self) -> usize {
        self.stocks.len() + self.crypto.len()
    }

    /// Panel size in cells, frame included.
    pub fn panel_cells(&self) -> (u16, u16) {
        match self.display {
            Display::Rows => {
                // Symbol, price, change and the sparkline, with gaps and padding. A filling
                // sparkline starts at FILL_SPARK columns and grows with the panel.
                let spark = match self.spark_width {
                    SparkWidth::Fill => FILL_SPARK,
                    SparkWidth::Cols(n) => n.min(60) as u16,
                };
                let cols = 2 + 2 + 8 + 1 + 11 + 1 + 7 + if spark > 0 { 2 + spark } else { 0 };
                let rows = (self.symbol_count() as u16 + 2).max(MIN_ROWS);
                (cols.max(MIN_COLS), rows)
            }
            Display::Ticker => (TICKER_COLS, TICKER_ROWS),
        }
    }

    /// The smallest the panel can be resized to (draga), and the steps it snaps to: cells.
    pub fn resize(&self) -> rammi::panel::Resize {
        let min = rammi::panel::cells_px(self.panel.font_size, MIN_COLS, TICKER_ROWS);
        rammi::panel::Resize {
            min,
            step: Some(rammi::panel::cell_size(self.panel.font_size)),
        }
    }

    /// Panel size in logical px: the cells, rounded up so kitty fits them all.
    pub fn panel_px(&self) -> (u32, u32) {
        let (cols, rows) = self.panel_cells();
        rammi::panel::cells_px(self.panel.font_size, cols, rows)
    }
}

/// Symbols typed in settings: separated by commas or spaces, without repeats.
pub fn parse_symbols(text: &str, upper: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in text.split(|c: char| c == ',' || c.is_whitespace()) {
        let s = if upper {
            s.to_uppercase()
        } else {
            s.to_lowercase()
        };
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_config_loads_back_the_same() {
        let c = Config {
            display: Display::Ticker,
            change_colors: ChangeColors::Market,
            ..Config::default()
        };
        let text = toml::to_string_pretty(&c).unwrap();
        assert!(text.contains("display = \"ticker\""), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back, c);
        assert!(text.contains("spark_width = \"fill\""), "{text}");
    }

    #[test]
    fn spark_width_is_a_number_or_fill() {
        let c: Config = toml::from_str("spark_width = 12\n").unwrap();
        assert_eq!(c.spark_width, SparkWidth::Cols(12));
        let c: Config = toml::from_str("spark_width = \"Fill\"\n").unwrap();
        assert_eq!(c.spark_width, SparkWidth::Fill);
        assert!(toml::from_str::<Config>("spark_width = \"wide\"\n").is_err());
        let c = Config {
            spark_width: SparkWidth::Cols(8),
            graph: Graph::Bars,
            ..Config::default()
        };
        let text = toml::to_string_pretty(&c).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), c);
    }

    #[test]
    fn reads_the_starters_config() {
        let c: Config = toml::from_str("stocks = [\"VTI\"]\nrefresh_minutes = 10\n").unwrap();
        assert_eq!(c.stocks, ["VTI"]);
        assert_eq!(c.crypto, ["bitcoin", "ethereum"]);
        assert_eq!(c.display, Display::Rows);
    }

    #[test]
    fn panel_size_follows_the_symbols_and_mode() {
        let mut c = Config::default();
        assert_eq!(c.panel_cells(), (50, 7));
        c.stocks.extend(["A".into(), "B".into(), "C".into()]);
        assert_eq!(c.panel_cells().1, 10);
        c.spark_width = SparkWidth::Cols(0);
        assert_eq!(c.panel_cells().0, 44);
        c.display = Display::Ticker;
        assert_eq!(c.panel_cells(), (72, 5));
    }

    #[test]
    fn typed_symbols() {
        assert_eq!(
            parse_symbols(" aapl, ^gspc  nvda,,AAPL", true),
            ["AAPL", "^GSPC", "NVDA"]
        );
        assert_eq!(
            parse_symbols("Bitcoin ethereum", false),
            ["bitcoin", "ethereum"]
        );
        assert!(parse_symbols("  , ", true).is_empty());
    }
}
