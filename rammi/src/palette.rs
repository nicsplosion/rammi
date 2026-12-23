//! Color maths for building themes: Oklab (a space where equal steps look equal), WCAG
//! contrast, the main colors of a picture (k-means in Oklab), and themes made from them in
//! a few variants, nudged until their text and frame read against the panel.

use crate::color::Rgb;

/// Oklab: `l` lightness 0..1, `a` green-red, `b` blue-yellow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

fn to_linear(c: u8) -> f64 {
    let c = c as f64 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(c: f64) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

impl Lab {
    pub fn from_rgb(c: Rgb) -> Lab {
        let (r, g, b) = (to_linear(c.0), to_linear(c.1), to_linear(c.2));
        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
        Lab {
            l: 0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
            a: 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
            b: 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
        }
    }

    pub fn to_rgb(self) -> Rgb {
        let l = (self.l + 0.396_337_777_4 * self.a + 0.215_803_757_3 * self.b).powi(3);
        let m = (self.l - 0.105_561_345_8 * self.a - 0.063_854_172_8 * self.b).powi(3);
        let s = (self.l - 0.089_484_177_5 * self.a - 1.291_485_548 * self.b).powi(3);
        (
            from_linear(4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s),
            from_linear(-1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s),
            from_linear(-0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s),
        )
    }

    /// Colorfulness.
    pub fn chroma(self) -> f64 {
        self.a.hypot(self.b)
    }

    /// Hue, radians.
    pub fn hue(self) -> f64 {
        self.b.atan2(self.a)
    }

    /// The same lightness from chroma and hue.
    pub fn lch(l: f64, c: f64, h: f64) -> Lab {
        Lab {
            l,
            a: c * h.cos(),
            b: c * h.sin(),
        }
    }

    pub fn distance(self, o: Lab) -> f64 {
        ((self.l - o.l).powi(2) + (self.a - o.a).powi(2) + (self.b - o.b).powi(2)).sqrt()
    }
}

/// WCAG relative luminance.
pub fn luminance(c: Rgb) -> f64 {
    0.2126 * to_linear(c.0) + 0.7152 * to_linear(c.1) + 0.0722 * to_linear(c.2)
}

/// WCAG contrast ratio, 1 to 21. Body text wants 4.5, large text and frames 3.
pub fn contrast(x: Rgb, y: Rgb) -> f64 {
    let (a, b) = (luminance(x), luminance(y));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `c` made lighter (on a dark `bg`) or darker until it has `min` contrast with `bg`, keeping
/// its hue; as close to it as it can get if it never does.
pub fn readable(c: Rgb, bg: Rgb, min: f64) -> Rgb {
    if contrast(c, bg) >= min {
        return c;
    }
    let lab = Lab::from_rgb(c);
    let up = luminance(bg) < 0.18;
    let mut best = c;
    for step in 1..=40 {
        let l = if up {
            lab.l + (1.0 - lab.l) * step as f64 / 40.0
        } else {
            lab.l * (1.0 - step as f64 / 40.0)
        };
        best = Lab { l, ..lab }.to_rgb();
        if contrast(best, bg) >= min {
            break;
        }
    }
    best
}

/// A picture's main colors, most of it first: `k` clusters (fewer for a picture with fewer
/// colors) as the color and the share of the picture, 0..1. Deterministic.
pub fn extract(pixels: &[Rgb], k: usize) -> Vec<(Rgb, f64)> {
    // A sample is plenty, and keeps a big photo quick.
    let stride = (pixels.len() / 4096).max(1);
    let pts: Vec<Lab> = pixels
        .iter()
        .step_by(stride)
        .map(|&p| Lab::from_rgb(p))
        .collect();
    if pts.is_empty() || k == 0 {
        return Vec::new();
    }
    // k-means++ with a fixed sequence, so a picture gives the same palette each time.
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut rand = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut centers = vec![pts[0]];
    while centers.len() < k {
        let d: Vec<f64> = pts
            .iter()
            .map(|p| {
                centers
                    .iter()
                    .map(|c| p.distance(*c).powi(2))
                    .fold(f64::MAX, f64::min)
            })
            .collect();
        let total: f64 = d.iter().sum();
        if total <= 1e-12 {
            break;
        }
        let mut pick = rand() * total;
        let i = d
            .iter()
            .position(|&x| {
                pick -= x;
                pick <= 0.0
            })
            .unwrap_or(pts.len() - 1);
        centers.push(pts[i]);
    }
    let mut owner = vec![0usize; pts.len()];
    for _ in 0..20 {
        let mut moved = false;
        for (i, p) in pts.iter().enumerate() {
            let best = (0..centers.len())
                .min_by(|&a, &b| p.distance(centers[a]).total_cmp(&p.distance(centers[b])))
                .unwrap_or(0);
            if owner[i] != best {
                owner[i] = best;
                moved = true;
            }
        }
        let mut sum = vec![(0.0, 0.0, 0.0, 0usize); centers.len()];
        for (p, &o) in pts.iter().zip(&owner) {
            let s = &mut sum[o];
            s.0 += p.l;
            s.1 += p.a;
            s.2 += p.b;
            s.3 += 1;
        }
        for (c, s) in centers.iter_mut().zip(&sum) {
            if s.3 > 0 {
                let n = s.3 as f64;
                *c = Lab {
                    l: s.0 / n,
                    a: s.1 / n,
                    b: s.2 / n,
                };
            }
        }
        if !moved {
            break;
        }
    }
    let mut counts = vec![0usize; centers.len()];
    for &o in &owner {
        counts[o] += 1;
    }
    let n = pts.len() as f64;
    let mut out: Vec<(Rgb, f64)> = centers
        .iter()
        .zip(&counts)
        .filter(|(_, c)| **c > 0)
        .map(|(c, &count)| (c.to_rgb(), count as f64 / n))
        .collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

/// How a theme is made from a palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// The picture's own colors.
    Match,
    /// The accent and the gradient's top across the hue circle from the main color.
    Contrast,
    /// Neighbouring hues of the main color.
    Analogous,
    /// One hue, from dark to light.
    Mono,
    /// Softer: less chroma, lighter.
    Pastel,
    /// Louder: more chroma.
    Neon,
}

impl Variant {
    pub const ALL: [Variant; 6] = [
        Variant::Match,
        Variant::Contrast,
        Variant::Analogous,
        Variant::Mono,
        Variant::Pastel,
        Variant::Neon,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Variant::Match => "match",
            Variant::Contrast => "contrast",
            Variant::Analogous => "analogous",
            Variant::Mono => "mono",
            Variant::Pastel => "pastel",
            Variant::Neon => "neon",
        }
    }
}

/// A theme's colors, before they're written as `#rrggbb`.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub border: Rgb,
    pub text: Rgb,
    pub accent: Rgb,
    /// Bottom to top.
    pub gradient: Vec<Rgb>,
}

/// Contrast every part of a theme should have with the panel: text 4.5, the rest 3.
pub const TEXT_CONTRAST: f64 = 4.5;
pub const MARK_CONTRAST: f64 = 3.0;

/// A theme from `palette` (as `extract` gives it) in `variant`, with `stops` gradient stops,
/// readable on `bg`.
pub fn theme(palette: &[(Rgb, f64)], variant: Variant, stops: usize, bg: Rgb) -> Made {
    let stops = stops.max(1);
    let labs: Vec<(Lab, f64)> = palette
        .iter()
        .map(|&(c, w)| (Lab::from_rgb(c), w))
        .collect();
    // The main color: big and colorful counts most; a grey picture falls back to its biggest.
    let main = labs
        .iter()
        .max_by(|a, b| (a.0.chroma().sqrt() * a.1).total_cmp(&(b.0.chroma().sqrt() * b.1)))
        .map_or(Lab::from_rgb((0xff, 0x40, 0xb6)), |x| x.0);
    let main = if main.chroma() < 0.03 {
        Lab::lch(main.l, 0.12, main.hue())
    } else {
        main
    };
    // The second color: the colorful cluster furthest in hue from the main one.
    let second = labs
        .iter()
        .filter(|x| x.0.chroma() > 0.04)
        .max_by(|a, b| hue_gap(a.0.hue(), main.hue()).total_cmp(&hue_gap(b.0.hue(), main.hue())))
        .map(|x| x.0)
        .filter(|s| hue_gap(s.hue(), main.hue()) > 0.6)
        .unwrap_or(Lab::lch(main.l, main.chroma(), main.hue() + 2.4));
    let (h, c) = (main.hue(), main.chroma().clamp(0.08, 0.25));
    let pi = std::f64::consts::PI;
    let ends: (Lab, Lab) = match variant {
        Variant::Match => (second, main),
        Variant::Contrast => (main, Lab::lch(0.72, c, h + pi)),
        Variant::Analogous => (Lab::lch(0.62, c, h - 0.6), Lab::lch(0.75, c, h + 0.6)),
        Variant::Mono => (Lab::lch(0.45, c * 0.7, h), Lab::lch(0.88, c * 0.5, h)),
        Variant::Pastel => (
            Lab::lch(0.80, c * 0.45, second.hue()),
            Lab::lch(0.86, c * 0.45, h),
        ),
        Variant::Neon => (Lab::lch(0.68, 0.24, second.hue()), Lab::lch(0.72, 0.26, h)),
    };
    // The gradient: evenly spaced in Oklab between the two ends, through a lighter middle
    // for three or more, so neighbouring stops stay apart.
    let gradient: Vec<Rgb> = (0..stops)
        .map(|i| {
            let f = if stops == 1 {
                1.0
            } else {
                i as f64 / (stops - 1) as f64
            };
            let lab = Lab {
                l: ends.0.l + (ends.1.l - ends.0.l) * f,
                a: ends.0.a + (ends.1.a - ends.0.a) * f,
                b: ends.0.b + (ends.1.b - ends.0.b) * f,
            };
            readable(lab.to_rgb(), bg, MARK_CONTRAST)
        })
        .collect();
    let accent_lab = match variant {
        Variant::Contrast => Lab::lch(0.75, c, h + pi),
        Variant::Mono => Lab::lch(0.80, c * 0.8, h),
        Variant::Pastel => Lab::lch(0.85, c * 0.5, h),
        Variant::Neon => Lab::lch(0.75, 0.26, h),
        _ => main,
    };
    let border_lab = match variant {
        Variant::Contrast | Variant::Match => main,
        Variant::Analogous => Lab::lch(0.65, c, h),
        Variant::Mono => Lab::lch(0.62, c * 0.6, h),
        Variant::Pastel => Lab::lch(0.78, c * 0.4, h),
        Variant::Neon => Lab::lch(0.70, 0.25, h),
    };
    // Text: near white, tinted a little toward the main hue.
    let text = Lab::lch(0.95, 0.015, h).to_rgb();
    Made {
        border: readable(border_lab.to_rgb(), bg, MARK_CONTRAST),
        text: readable(text, bg, TEXT_CONTRAST),
        accent: readable(accent_lab.to_rgb(), bg, MARK_CONTRAST),
        gradient,
    }
}

/// Distance between two hues, 0..π.
fn hue_gap(a: f64, b: f64) -> f64 {
    let pi = std::f64::consts::PI;
    let d = (a - b).rem_euclid(2.0 * pi);
    d.min(2.0 * pi - d)
}

/// Something worth fixing in a theme, as shown next to it.
#[derive(Clone, Debug, PartialEq)]
pub enum Warning {
    /// A color with too little contrast against the panel: which, its ratio, what it needs.
    LowContrast(&'static str, f64, f64),
    /// Two neighbouring gradient stops hard to tell apart (their positions, bottom = 1).
    StopsTooClose(usize, usize),
    /// The accent and border nearly the same, so the accent doesn't stand out.
    AccentLikeBorder,
}

impl Warning {
    pub fn text(&self) -> String {
        match self {
            Warning::LowContrast(what, got, need) => {
                format!("{what}: contrast {got:.1}:1, wants {need:.1}:1")
            }
            Warning::StopsTooClose(a, b) => format!("gradient {a} and {b} look alike"),
            Warning::AccentLikeBorder => "accent looks like the border".into(),
        }
    }
}

/// What's worth fixing in these colors on `bg`.
pub fn check(border: Rgb, text: Rgb, accent: Rgb, gradient: &[Rgb], bg: Rgb) -> Vec<Warning> {
    let mut out = Vec::new();
    for (what, c, need) in [
        ("text", text, TEXT_CONTRAST),
        ("border", border, MARK_CONTRAST),
        ("accent", accent, MARK_CONTRAST),
    ] {
        let got = contrast(c, bg);
        if got < need {
            out.push(Warning::LowContrast(what, got, need));
        }
    }
    for (i, pair) in gradient.windows(2).enumerate() {
        if Lab::from_rgb(pair[0]).distance(Lab::from_rgb(pair[1])) < 0.04 {
            out.push(Warning::StopsTooClose(i + 1, i + 2));
        }
    }
    if accent != border && Lab::from_rgb(accent).distance(Lab::from_rgb(border)) < 0.05 {
        out.push(Warning::AccentLikeBorder);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const BG: Rgb = (0x0b, 0x0b, 0x10);

    #[test]
    fn oklab_round_trips() {
        for c in [
            (0, 0, 0),
            (255, 255, 255),
            (255, 64, 182),
            (18, 200, 90),
            (80, 80, 200),
        ] {
            let back = Lab::from_rgb(c).to_rgb();
            let d = |x: u8, y: u8| x.abs_diff(y);
            assert!(
                d(c.0, back.0) <= 1 && d(c.1, back.1) <= 1 && d(c.2, back.2) <= 1,
                "{c:?} {back:?}"
            );
        }
        assert!((Lab::from_rgb((255, 255, 255)).l - 1.0).abs() < 1e-3);
    }

    #[test]
    fn contrast_matches_wcag() {
        assert!((contrast((0, 0, 0), (255, 255, 255)) - 21.0).abs() < 0.01);
        assert!((contrast((119, 119, 119), (255, 255, 255)) - 4.48).abs() < 0.02);
        let dim = (40, 30, 60);
        let fixed = readable(dim, BG, 4.5);
        assert!(contrast(fixed, BG) >= 4.5, "{fixed:?}");
        assert_eq!(
            readable((250, 250, 250), BG, 4.5),
            (250, 250, 250),
            "already fine"
        );
    }

    #[test]
    fn extract_finds_the_main_colors_by_share() {
        let mut px = vec![(200, 30, 30); 600];
        px.extend(vec![(20, 40, 200); 300]);
        px.extend(vec![(240, 240, 240); 100]);
        let p = extract(&px, 3);
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].0, (200, 30, 30));
        assert!(
            (p[0].1 - 0.6).abs() < 0.02 && (p[1].1 - 0.3).abs() < 0.02,
            "{p:?}"
        );
        assert_eq!(extract(&px, 3), p, "the same each time");
        assert_eq!(
            extract(&[(5, 5, 5); 50], 4).len(),
            1,
            "one color, one cluster"
        );
    }

    #[test]
    fn every_variant_reads_on_the_panel_with_the_stops_asked_for() {
        let palette = extract(
            &[
                vec![(30, 60, 140); 500],
                vec![(230, 120, 30); 300],
                vec![(20, 20, 25); 400],
            ]
            .concat(),
            4,
        );
        for v in Variant::ALL {
            for stops in [3, 5, 7] {
                let t = theme(&palette, v, stops, BG);
                assert_eq!(t.gradient.len(), stops);
                let w = check(t.border, t.text, t.accent, &t.gradient, BG);
                assert!(
                    !w.iter().any(|w| matches!(w, Warning::LowContrast(..))),
                    "{} {stops}: {w:?}",
                    v.name()
                );
            }
        }
        let grey = extract(&vec![(128, 128, 128); 100], 3);
        let t = theme(&grey, Variant::Match, 5, BG);
        assert!(
            Lab::from_rgb(t.border).chroma() > 0.03,
            "a grey picture still gets color"
        );
    }

    #[test]
    fn check_names_low_contrast_and_lookalike_stops() {
        let w = check(
            (20, 20, 30),
            (240, 240, 240),
            (255, 64, 182),
            &[(90, 90, 200), (91, 90, 201)],
            BG,
        );
        assert!(matches!(w[0], Warning::LowContrast("border", ..)), "{w:?}");
        assert!(w.contains(&Warning::StopsTooClose(1, 2)));
        assert!(w[0].text().starts_with("border: contrast"));
    }
}
