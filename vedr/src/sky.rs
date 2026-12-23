//! Weather icons as shapes: what lies at a point of a 24×16 field and how bright it is, so
//! one drawing serves LED dots and braille dots at any grid size.

use crate::weather::Condition;

/// The field the shapes are laid out on.
pub const W: usize = 24;
pub const H: usize = 16;

/// What a dot shows; `icons::paint` gives it a color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Sun, moon and lightning.
    Light,
    Cloud,
    Rain,
    Snow,
    Fog,
}

/// A part and its brightness, 0-1.
type Lit = Option<(Part, f32)>;

fn dist(x: f32, y: f32, cx: f32, cy: f32) -> f32 {
    ((x - cx).powi(2) + (y - cy).powi(2)).sqrt()
}

/// A disc and eight rays, brightest in the middle. `r` is the disc's radius; the rays run
/// from `r + 1.4` for `ray` units.
fn sun(x: f32, y: f32, (cx, cy): (f32, f32), r: f32, ray: f32) -> Lit {
    let d = dist(x, y, cx, cy);
    if d <= r {
        return Some((Part::Light, 1.0 - 0.3 * (d / r).powi(2)));
    }
    let from = r + 1.4;
    if d < from || d > from + ray {
        return None;
    }
    let step = std::f32::consts::FRAC_PI_4;
    let angle = (y - cy).atan2(x - cx);
    let off = (angle - (angle / step).round() * step).abs() * d;
    (off <= 0.72).then_some((Part::Light, 0.75 - 0.3 * (d - from) / ray.max(0.1)))
}

/// A crescent, open to the upper right.
fn moon(x: f32, y: f32, (cx, cy): (f32, f32), r: f32) -> Lit {
    let d = dist(x, y, cx, cy);
    let bite = dist(x, y, cx + r * 0.55, cy - r * 0.35);
    (d <= r && bite > r * 0.82).then_some((Part::Light, 0.6 + 0.4 * (d / r)))
}

/// Three puffs on a flat base, `s` times 16 wide and 9 tall with its top left at `at`;
/// `grow` widens it all round.
fn in_cloud(x: f32, y: f32, at: (f32, f32), s: f32, grow: f32) -> bool {
    let (x, y) = ((x - at.0) / s, (y - at.1) / s);
    let g = grow / s;
    let puff = |cx: f32, cy: f32, r: f32| dist(x, y, cx, cy) <= r + g;
    let base = (3.0 - g..=13.0 + g).contains(&x) && (5.0..=9.0 + g).contains(&y);
    y <= 9.0 + g && (base || puff(3.2, 6.0, 3.0) || puff(7.4, 3.9, 3.9) || puff(12.4, 5.5, 3.5))
}

/// Lit from above: bright tops, a dim flat underside.
fn cloud(x: f32, y: f32, at: (f32, f32), s: f32) -> Lit {
    in_cloud(x, y, at, s, 0.0).then(|| {
        let down = ((y - at.1) / (9.0 * s)).clamp(0.0, 1.0);
        (Part::Cloud, 1.0 - 0.68 * down.powf(1.5))
    })
}

/// Rows of dots falling from a cloud, slanted by `slant` a row; one in every `every` columns.
fn falling(x: f32, y: f32, top: f32, every: i32, len: i32, slant: i32) -> bool {
    let (col, row) = (x.floor() as i32, (y - top).floor() as i32);
    if !(0..5).contains(&row) || !(4..=20).contains(&col) {
        return false;
    }
    let c = col + slant * row;
    let stagger = if c.div_euclid(every) % 2 == 0 { 0 } else { 2 };
    c.rem_euclid(every) == 0 && (row + stagger) % 4 < len
}

/// A lightning bolt below a cloud.
fn bolt(x: f32, y: f32) -> bool {
    let inside = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
        let side = |p: (f32, f32), q: (f32, f32)| (x - q.0) * (p.1 - q.1) - (p.0 - q.0) * (y - q.1);
        let (p, q, r) = (side(a, b), side(b, c), side(c, a));
        (p >= 0.0 && q >= 0.0 && r >= 0.0) || (p <= 0.0 && q <= 0.0 && r <= 0.0)
    };
    inside((13.5, 8.6), (9.2, 12.6), (13.4, 12.6))
        || inside((10.8, 11.6), (15.4, 11.6), (10.2, 16.0))
}

/// What's at `x`, `y` (0-24 by 0-16) in the icon for `c`.
pub fn at(c: Condition, day: bool, x: f32, y: f32) -> Lit {
    let high = (3.6, 0.6);
    match c {
        Condition::Clear if day => sun(x, y, (12.0, 8.0), 4.1, 2.2),
        Condition::Clear => moon(x, y, (12.0, 8.0), 6.9).or_else(|| {
            let star = [(17.5, 3.5), (20.5, 7.5)]
                .iter()
                .any(|s| (x - s.0).abs() < 0.6 && (y - s.1).abs() < 0.6);
            star.then_some((Part::Light, 0.7))
        }),
        Condition::PartlyCloudy => {
            let at = (6.6, 6.0);
            cloud(x, y, at, 1.05).or_else(|| {
                // A dark gap keeps the cloud's edge clear of what's behind it.
                if in_cloud(x, y, at, 1.05, 1.1) {
                    None
                } else if day {
                    sun(x, y, (8.0, 6.5), 3.6, 1.6)
                } else {
                    moon(x, y, (7.5, 6.5), 5.2)
                }
            })
        }
        Condition::Cloudy => {
            let front = (1.6, 4.4);
            cloud(x, y, front, 1.1).or_else(|| {
                if in_cloud(x, y, front, 1.1, 1.1) {
                    return None;
                }
                cloud(x, y, (10.0, 1.4), 0.85).map(|(p, l)| (p, 0.25 + 0.3 * l))
            })
        }
        Condition::Fog => {
            let row = (y / 3.0).floor() as i32;
            let shift = if row % 2 == 0 { 0.0 } else { 4.0 };
            let line = (y - row as f32 * 3.0) < 1.0 && (1.0 + shift..=19.0 + shift).contains(&x);
            line.then_some((Part::Fog, 1.0 - 0.13 * row as f32))
        }
        Condition::Drizzle => cloud(x, y, high, 1.0)
            .or_else(|| falling(x, y, 11.0, 5, 1, 0).then_some((Part::Rain, 0.85))),
        Condition::Rain => cloud(x, y, high, 1.0)
            .or_else(|| falling(x, y, 11.0, 3, 3, 1).then_some((Part::Rain, 1.0))),
        Condition::Snow => cloud(x, y, high, 1.0)
            .or_else(|| falling(x, y, 11.0, 4, 1, 0).then_some((Part::Snow, 1.0))),
        Condition::Sleet => cloud(x, y, high, 1.0).or_else(|| {
            falling(x, y, 11.0, 4, 2, 1).then_some(match (x as i32 / 4) % 2 {
                0 => (Part::Rain, 1.0),
                _ => (Part::Snow, 1.0),
            })
        }),
        Condition::Thunder => {
            if bolt(x, y) {
                return Some((Part::Light, 1.0));
            }
            cloud(x, y, high, 1.0).map(|(p, l)| (p, l * 0.75))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prints with `--nocapture`: `#` bright, `+` dim.
    #[test]
    fn every_icon_fills_its_field_and_none_look_alike() {
        use Condition::*;
        let all = [
            Clear,
            PartlyCloudy,
            Cloudy,
            Fog,
            Drizzle,
            Rain,
            Sleet,
            Snow,
            Thunder,
        ];
        let mut seen: Vec<String> = Vec::new();
        for c in all {
            for day in [true, false] {
                let mut text = String::new();
                for y in 0..H {
                    for x in 0..W {
                        let lit = at(c, day, x as f32 + 0.5, y as f32 + 0.5);
                        assert!(lit.is_none_or(|(_, l)| (0.2..=1.0).contains(&l)), "{c:?}");
                        text.push(match lit {
                            Some((Part::Cloud, l)) if l < 0.6 => '+',
                            Some((Part::Cloud, _)) => '#',
                            Some((Part::Light, _)) => 'o',
                            Some(_) => '*',
                            None => ' ',
                        });
                    }
                    text.push('\n');
                }
                println!("{c:?} {day}\n{text}");
                let lit = text.chars().filter(|c| !c.is_whitespace()).count();
                assert!(lit > 50, "{c:?}: {lit} dots");
                if !seen.contains(&text) {
                    seen.push(text);
                }
            }
        }
        assert_eq!(
            seen.len(),
            11,
            "day and night differ only for clear and partly"
        );
    }
}
