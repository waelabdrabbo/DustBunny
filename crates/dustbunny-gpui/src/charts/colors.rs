//! The chart's colour is a position, not a category: a cool gradient sampled
//! across the visible branches, from the brand blue to emerald.

pub type Rgb = [u8; 3];

pub const WHITE: Rgb = [255; 3];
pub const BLACK: Rgb = [0; 3];

/// Hue and chroma per stop.
const STOPS: [(f64, f64); 7] = [
    (256., 0.16),
    (242., 0.15),
    (226., 0.14),
    (208., 0.135),
    (190., 0.13),
    (172., 0.13),
    (154., 0.135),
];

/// Contrast against the card: the brightest allowed in light, the least in dark.
const LIGHT_TARGETS: [f64; 7] = [5.15, 5.05, 5.0, 4.95, 4.95, 4.95, 4.95];
const DARK_TARGETS: [f64; 7] = [7.0, 7.4, 7.6, 7.6, 7.4, 7.2, 7.0];

/// A remainder is dimmed so it still reads as a summary beside a shared hue.
pub const REMAINDER_ALPHA: f32 = 0.9;

pub const fn hex(value: u32) -> Rgb {
    let [_, r, g, b] = value.to_be_bytes();
    [r, g, b]
}

const fn pick(light: bool, light_hex: u32, dark_hex: u32) -> Rgb {
    hex(if light { light_hex } else { dark_hex })
}

/// The card the chart is painted on; seams close against it.
pub const fn surface(light: bool) -> Rgb {
    pick(light, 0xffffff, 0x0f1a2e)
}

/// A folded remainder.
pub const fn other_fill(light: bool) -> Rgb {
    pick(light, 0x626a78, 0x8e96a4)
}

/// Used space no file accounts for.
pub const fn hidden_fill(light: bool) -> Rgb {
    pick(light, 0x555d6b, 0x798291)
}

pub fn blend(top: Rgb, ground: Rgb, alpha: f64) -> Rgb {
    std::array::from_fn(|i| {
        (f64::from(top[i]) * alpha + f64::from(ground[i]) * (1. - alpha)).round() as u8
    })
}

/// A branch's hue at a depth: each ring steps toward white.
pub fn family_fill(base: Rgb, level: f64, light: bool) -> Rgb {
    if level <= 0. {
        return base;
    }
    let step = if light { 0.12 } else { 0.14 };
    blend(WHITE, base, (step * level).min(0.5))
}

pub fn brighten(color: Rgb) -> Rgb {
    color.map(|channel| (f64::from(channel) * 1.2).round().min(255.) as u8)
}

fn luminance(color: Rgb) -> f64 {
    let [r, g, b] = color.map(|channel| {
        let value = f64::from(channel) / 255.;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The label ink with the higher contrast on a fill.
pub fn ink_for(fill: Rgb) -> Rgb {
    if contrast(fill, BLACK) >= contrast(fill, WHITE) {
        BLACK
    } else {
        WHITE
    }
}

/// One colour per branch; the largest branch takes the blue end.
pub fn palette(light: bool, count: usize) -> Vec<Rgb> {
    let last = count.max(1) - 1;
    (0..=last)
        .map(|index| sample(light, index as f64 / last.max(1) as f64))
        .collect()
}

fn sample(light: bool, t: f64) -> Rgb {
    let position = t * (STOPS.len() - 1) as f64;
    let left = (position as usize).min(STOPS.len() - 2);
    let fraction = position - left as f64;
    let mix = |a: f64, b: f64| a + (b - a) * fraction;
    let targets = if light { LIGHT_TARGETS } else { DARK_TARGETS };
    fit_to_card(
        light,
        mix(STOPS[left].0, STOPS[left + 1].0),
        mix(STOPS[left].1, STOPS[left + 1].1),
        mix(targets[left], targets[left + 1]),
    )
}

/// Finds the lightness whose fill meets the card's contrast target, pulling
/// chroma back into gamut first.
fn fit_to_card(light: bool, hue: f64, mut chroma: f64, target: f64) -> Rgb {
    let card = surface(light);
    for _ in 0..24 {
        let (mut lower, mut upper) = (0.3, 0.95);
        for _ in 0..36 {
            let middle = (lower + upper) / 2.;
            let ratio = contrast(encode(oklch(middle, chroma, hue)), card);
            if if light {
                ratio > target
            } else {
                ratio < target
            } {
                lower = middle;
            } else {
                upper = middle;
            }
        }
        let linear = oklch(if light { lower } else { upper }, chroma, hue);
        if chroma <= 0.02 || linear.iter().all(|value| (-0.002..=1.002).contains(value)) {
            return encode(linear);
        }
        chroma -= 0.004;
    }
    encode(oklch(0.6, 0.02, hue))
}

/// Linear sRGB, possibly out of gamut.
fn oklch(lightness: f64, chroma: f64, hue: f64) -> [f64; 3] {
    let (sin, cos) = hue.to_radians().sin_cos();
    let (a, b) = (chroma * cos, chroma * sin);
    let l = (lightness + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (lightness - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (lightness - 0.0894841775 * a - 1.291485548 * b).powi(3);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
    ]
}

fn encode(linear: [f64; 3]) -> Rgb {
    linear.map(|value| {
        let value = value.clamp(0., 1.);
        let encoded = if value <= 0.0031308 {
            12.92 * value
        } else {
            1.055 * value.powf(1. / 2.4) - 0.055
        };
        (encoded * 255.).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_branch_has_its_own_readable_colour() {
        for light in [false, true] {
            for count in [1, 2, 7, 24, 48] {
                let colors = palette(light, count);
                assert_eq!(colors.len(), count);
                assert_eq!(colors.iter().collect::<HashSet<_>>().len(), count);
                assert_eq!(colors[0], palette(light, 2)[0]);
                for color in colors {
                    assert!(contrast(color, surface(light)) >= 4.5);
                    assert!(contrast(color, ink_for(color)) >= 4.5);
                }
            }
        }
        let [r, g, b] = palette(false, 9)[0];
        assert!(b > g && g > r);
        let [r, g, b] = palette(false, 9)[8];
        assert!(g > b && b > r);
    }

    #[test]
    fn a_family_lightens_outwards_and_stops_before_white() {
        let base = palette(false, 3)[1];
        let shades: Vec<_> = (0..8)
            .map(|level| luminance(family_fill(base, f64::from(level), false)))
            .collect();
        assert!(shades.windows(2).all(|pair| pair[0] <= pair[1]));
        assert_eq!(shades[6], shades[7]);
        assert_eq!(brighten([100, 250, 0]), [120, 255, 0]);
    }
}
