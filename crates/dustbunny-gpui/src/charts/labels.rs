//! Fitting names into wedges and boxes.

use std::f64::consts::{PI, TAU};

/// The length of the arc a label sits on.
pub fn chord_width(span: f64, radius: f64) -> f64 {
    2. * radius * (span.clamp(0., PI) / 2.).sin()
}

/// Along the ring, flipped so a label never reads upside down. Angles run
/// clockwise from twelve o'clock.
pub fn label_angle(mid: f64) -> f64 {
    if mid >= 1.5 * PI {
        mid - TAU
    } else if mid > PI / 2. {
        mid - PI
    } else {
        mid
    }
}

pub struct Sector {
    pub mid: f64,
    pub span: f64,
    pub inner: f64,
    pub outer: f64,
}

/// Whether a level label centred in the sector stays inside it.
pub fn fits_level(sector: &Sector, width: f64, height: f64) -> bool {
    let radius = (sector.inner + sector.outer) / 2.;
    let (sin, cos) = sector.mid.sin_cos();
    let (center_x, center_y) = (sin * radius, -cos * radius);
    [-0.5, 0., 0.5].into_iter().all(|dx| {
        [-0.5, 0.5].into_iter().all(|dy| {
            let (x, y) = (center_x + dx * width, center_y + dy * height);
            let distance = x.hypot(y);
            let turn = (x.atan2(-y) - sector.mid + PI).rem_euclid(TAU) - PI;
            (sector.inner..=sector.outer).contains(&distance)
                && turn.abs() <= sector.span.max(0.) / 2.
        })
    })
}

/// Cuts a line to fit, ending it with an ellipsis when it does not.
pub fn ellipsize(measure: &mut dyn FnMut(&str) -> f64, text: &str, max: f64) -> String {
    if measure(text) <= max {
        return text.to_owned();
    }
    let ends: Vec<_> = text.char_indices().map(|(index, _)| index).collect();
    let fits = ends.partition_point(|end| measure(&format!("{}…", &text[..*end])) <= max);
    format!("{}…", &text[..ends[fits.saturating_sub(1)]])
}

fn is_separator(c: char) -> bool {
    matches!(c, '_' | '.' | '-' | '/')
}

/// Words with the separators around them, so a line can end at one without
/// losing or inventing any.
fn units(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut in_word, mut after) = (0, false, false);
    for (index, c) in text.char_indices() {
        let word = !is_separator(c) && !c.is_whitespace();
        if word && after {
            out.push(&text[start..index]);
            (start, after) = (index, false);
        } else if !word && in_word {
            after = true;
        }
        in_word = word;
    }
    if text.chars().any(|c| !is_separator(c) && !c.is_whitespace()) {
        out.push(&text[start..]);
    }
    out
}

/// Breaks a label into the fewest lines that fit; anything left over marks the
/// last line with an ellipsis.
pub fn wrap(
    measure: &mut dyn FnMut(&str) -> f64,
    text: &str,
    max: f64,
    max_lines: usize,
) -> Vec<String> {
    if max_lines == 0 || max < 8. {
        return Vec::new();
    }
    let mut lines: Vec<String> = Vec::new();
    for unit in units(text.trim()) {
        match lines.last_mut() {
            Some(line) if measure(format!("{line}{unit}").trim_end()) <= max => line.push_str(unit),
            _ => lines.push(unit.to_owned()),
        }
    }
    let more = lines.len() > max_lines;
    lines.truncate(max_lines);
    let last = lines.len().saturating_sub(1);
    lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let line = line.trim_end();
            if more && index == last {
                ellipsize(measure, &format!("{line}…"), max)
            } else {
                ellipsize(measure, line, max)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measure(text: &str) -> f64 {
        text.chars().count() as f64 * 6.
    }

    #[test]
    fn labels_follow_the_ring_without_turning_over() {
        assert_eq!(chord_width(PI, 50.), 100.);
        assert_eq!(chord_width(5., 50.), 100.);
        for step in 0..64 {
            let angle = label_angle(f64::from(step) / 64. * TAU);
            assert!((-PI / 2. ..=PI / 2.).contains(&angle));
        }
        let top = Sector {
            mid: 0.001,
            span: 1.2,
            inner: 60.,
            outer: 100.,
        };
        assert!(fits_level(&top, 60., 12.));
        assert!(!fits_level(
            &Sector {
                mid: PI / 2.,
                ..top
            },
            60.,
            12.
        ));
        assert!(!fits_level(&Sector { span: 0.3, ..top }, 60., 12.));
    }

    #[test]
    fn long_names_break_at_separators_then_shorten() {
        let mut m = measure;
        assert_eq!(ellipsize(&mut m, "short", 30.), "short");
        assert_eq!(ellipsize(&mut m, "much longer", 36.), "much …");
        assert_eq!(ellipsize(&mut m, "صور العائلة", 24.), "صور…");
        assert_eq!(ellipsize(&mut m, "", 24.), "");
        assert_eq!(wrap(&mut m, "node_modules", 48., 2), ["node_", "modules"]);
        assert_eq!(
            wrap(&mut m, "a very long name", 36., 2),
            ["a very", "long…"]
        );
        assert_eq!(wrap(&mut m, ".gitignore", 90., 1), [".gitignore"]);
        assert!(wrap(&mut m, "", 90., 1).is_empty());
        assert!(wrap(&mut m, "name", 7., 1).is_empty());
    }
}
