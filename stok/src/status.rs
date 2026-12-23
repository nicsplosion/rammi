//! `stok --status`: the cached quotes in one line.

use rammi::status::{Level, Line};

use crate::board::{self, Board};
use crate::config::Config;
use crate::format;
use crate::widget::Moves;

const SPARK: usize = 8;

pub fn line(c: &Config, b: &Board, level: Level) -> Line {
    let colors = c.colors.resolve();
    let moves = Moves::new(c.change_colors, &colors);
    let mut l = Line::new();
    for e in board::ids(c).iter().filter_map(|id| b.get(id)) {
        if !l.is_empty() {
            l.push(" · ", Some(colors.border));
        }
        let q = &e.quote;
        l.push(q.label.clone(), Some(colors.text));
        if level != Level::Short {
            l.push(format!(" {}", format::price(q.price)), Some(colors.text));
        }
        let change = format::change(q.change_pct);
        if !change.is_empty() {
            l.push(
                format!(" {change}"),
                Some(moves.get(format::dir(q.change_pct))),
            );
        }
        if level == Level::Long {
            let spark = crate::quotes::sparkline(&q.series, SPARK);
            if !spark.is_empty() {
                l.push(format!(" {spark}"), Some(colors.accent));
            }
        }
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quotes::Quote;
    use rammi::status::Markup;

    #[test]
    fn levels() {
        let c = Config {
            stocks: vec!["AAPL".into()],
            crypto: vec!["bitcoin".into()],
            ..Config::default()
        };
        let mut b = Board::default();
        let q = |label: &str, price, ch| Quote {
            label: label.into(),
            price,
            change_pct: Some(ch),
            series: vec![1.0, 2.0, 3.0],
            currency: "usd".into(),
        };
        b.merge(
            vec![
                ("c:bitcoin".into(), Ok(q("BTC", 97012.0, -0.4))),
                ("s:AAPL".into(), Ok(q("AAPL", 195.2, 1.2))),
            ],
            1,
        );
        let text = |l| line(&c, &b, l).render(Markup::Plain, None);
        assert_eq!(text(Level::Short), "AAPL +1.20% · BTC -0.40%");
        assert_eq!(
            text(Level::Default),
            "AAPL 195.20 +1.20% · BTC 97,012 -0.40%"
        );
        assert_eq!(
            text(Level::Long),
            "AAPL 195.20 +1.20% ▁▅█ · BTC 97,012 -0.40% ▁▅█"
        );
        assert_eq!(
            line(&c, &Board::default(), Level::Long).render(Markup::Plain, None),
            ""
        );
    }
}
