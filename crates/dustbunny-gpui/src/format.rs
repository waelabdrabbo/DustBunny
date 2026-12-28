//! Figures, times and paths as the interface writes them.

use crate::i18n::Locale;
use chrono::{DateTime, Datelike as _, Local, Timelike as _};
use gpui::App;

/// Keeps a figure or path left to right inside a right-to-left sentence.
pub fn ltr(text: impl std::fmt::Display) -> String {
    format!("\u{2066}{text}\u{2069}")
}

/// A number rounded to at most `digits` decimals, with thousands grouped.
pub fn number(value: f64, digits: usize) -> String {
    let scale = 10f64.powi(digits as i32);
    let text = format!("{:.digits$}", (value * scale).round() / scale);
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let mut out = String::new();
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && digit.is_ascii_digit() && (whole.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    let fraction = fraction.trim_end_matches('0');
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

pub fn bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    loop {
        let digits = match value {
            _ if value >= 100. || unit == 0 => 0,
            _ if value >= 10. => 1,
            _ => 2,
        };
        let scale = 10f64.powi(digits);
        // Rounding can reach the next unit, so a size never reads "1,000 KB".
        if (value * scale).round() / scale < 1000. || unit == UNITS.len() - 1 {
            return ltr(format_args!(
                "{} {}",
                number(value, digits as usize),
                UNITS[unit]
            ));
        }
        value /= 1000.;
        unit += 1;
    }
}

pub fn count(value: u64) -> String {
    ltr(number(value as f64, 0))
}

pub fn percent(fraction: f64, digits: usize) -> String {
    if !fraction.is_finite() {
        return "0%".into();
    }
    ltr(format_args!("{}%", number(fraction * 100., digits)))
}

/// Memory, in the units its hardware is sold in.
pub fn memory(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1024f64.powi(2);
    if megabytes.round() < 1000. {
        ltr(format_args!("{} MB", number(megabytes, 0)))
    } else {
        ltr(format_args!("{} GB", number(megabytes / 1024., 1)))
    }
}

/// A transfer rate; a trickle reads as "<1 KB/s" instead of flickering.
pub fn rate(per_second: f64) -> String {
    if !per_second.is_finite() || per_second <= 0. {
        ltr("0 KB/s")
    } else if per_second < 1000. {
        ltr("<1 KB/s")
    } else {
        ltr(format_args!("{}/s", bytes(per_second as u64)))
    }
}

pub fn celsius(degrees: f32) -> String {
    ltr(format_args!("{}°C", number(f64::from(degrees), 0)))
}

/// The two largest units of a running time, e.g. "5 days, 7 hours".
pub fn uptime(seconds: u64, cx: &App) -> String {
    crate::i18n::line(running(seconds, *cx.global::<Locale>()))
}

fn running(seconds: u64, locale: Locale) -> String {
    const DAY: (&str, [&str; 4]) = ("day", ["يوم", "يومان", "أيام", "يومًا"]);
    const HOUR: (&str, [&str; 4]) = ("hour", ["ساعة", "ساعتان", "ساعات", "ساعة"]);
    const MINUTE: (&str, [&str; 4]) = ("minute", ["دقيقة", "دقيقتان", "دقائق", "دقيقة"]);
    let minutes = seconds / 60;
    let (days, hours) = (minutes / 1440, minutes % 1440 / 60);
    let mut parts = if days > 0 {
        vec![(days, DAY), (hours, HOUR)]
    } else {
        vec![(hours, HOUR), (minutes % 60, MINUTE)]
    };
    parts.retain(|(value, _)| *value > 0);
    if parts.is_empty() {
        parts.push((0, MINUTE));
    }
    let words = parts
        .into_iter()
        .map(|(value, (unit, arabic))| match locale {
            Locale::En => {
                let plural = if value == 1 { "" } else { "s" };
                format!("{} {unit}{plural}", number(value as f64, 0))
            }
            Locale::Ar => match (value, value % 100) {
                (1, _) => arabic[0].to_owned(),
                (2, _) => arabic[1].to_owned(),
                (_, 3..=10) => format!("{value} {}", arabic[2]),
                (_, 11..=99) => format!("{value} {}", arabic[3]),
                _ => format!("{} {}", number(value as f64, 0), arabic[0]),
            },
        });
    words.collect::<Vec<_>>().join(match locale {
        Locale::En => ", ",
        Locale::Ar => " و",
    })
}

/// Seconds since the epoch of a stored time.
pub fn epoch(iso: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(iso)
        .ok()
        .map(|time| time.timestamp())
}

const MONTHS_AR: [&str; 12] = [
    "يناير",
    "فبراير",
    "مارس",
    "أبريل",
    "مايو",
    "يونيو",
    "يوليو",
    "أغسطس",
    "سبتمبر",
    "أكتوبر",
    "نوفمبر",
    "ديسمبر",
];

/// A time in this computer's zone, written with one chrono pattern a language.
fn written(epoch: i64, en: &str, ar: &str, cx: &App) -> String {
    let Some(time) = DateTime::from_timestamp(epoch, 0) else {
        return "—".into();
    };
    let time = time.with_timezone(&Local);
    match cx.global::<Locale>() {
        Locale::En => time.format(en).to_string(),
        Locale::Ar => {
            let half = if time.hour() < 12 { "ص" } else { "م" };
            let pattern = ar
                .replace("{month}", MONTHS_AR[time.month0() as usize])
                .replace("{half}", half);
            crate::i18n::line(time.format(&pattern).to_string())
        }
    }
}

pub fn day(epoch: i64, cx: &App) -> String {
    written(epoch, "%b %-d, %Y", "%-d {month}، %Y", cx)
}

pub fn month_day(epoch: i64, cx: &App) -> String {
    written(epoch, "%b %-d", "%-d {month}", cx)
}

pub fn clock(epoch: i64, cx: &App) -> String {
    written(epoch, "%I:%M %p", "%I:%M {half}", cx)
}

/// A day and its time.
pub fn date(epoch: i64, cx: &App) -> String {
    written(
        epoch,
        "%b %-d, %Y at %I:%M %p",
        "%-d {month}، %Y، %I:%M {half}",
        cx,
    )
}

pub fn date_of(iso: &str, cx: &App) -> String {
    epoch(iso).map_or_else(|| iso.to_owned(), |epoch| date(epoch, cx))
}

/// How long ago a time was, in the largest unit that fits.
pub fn ago(epoch: i64, cx: &App) -> String {
    if epoch <= 0 {
        return "—".into();
    }
    relative(epoch - Local::now().timestamp(), *cx.global::<Locale>())
}

pub fn ago_of(iso: &str, cx: &App) -> String {
    epoch(iso).map_or_else(|| iso.to_owned(), |epoch| ago(epoch, cx))
}

fn relative(seconds: i64, locale: Locale) -> String {
    const UNITS: [(i64, i64, &str, [&str; 4]); 6] = [
        (60, 1, "second", ["ثانية", "ثانيتين", "ثوانٍ", "ثانية"]),
        (3_600, 60, "minute", ["دقيقة", "دقيقتين", "دقائق", "دقيقة"]),
        (86_400, 3_600, "hour", ["ساعة", "ساعتين", "ساعات", "ساعة"]),
        (86_400 * 30, 86_400, "day", ["يوم", "يومين", "أيام", "يومًا"]),
        (
            86_400 * 365,
            86_400 * 30,
            "month",
            ["شهر", "شهرين", "أشهر", "شهرًا"],
        ),
        (
            i64::MAX,
            86_400 * 365,
            "year",
            ["سنة", "سنتين", "سنوات", "سنة"],
        ),
    ];
    let abs = seconds.abs();
    let (_, size, unit, arabic) = UNITS
        .into_iter()
        .find(|(limit, ..)| abs < *limit)
        .unwrap_or(UNITS[5]);
    let count = (abs as f64 / size as f64).round() as i64;
    let past = seconds < 0;
    match locale {
        Locale::En => match (unit, count, past) {
            ("second", 0, _) => "now".into(),
            ("day", 1, true) => "yesterday".into(),
            ("day", 1, false) => "tomorrow".into(),
            ("month" | "year", 1, true) => format!("last {unit}"),
            ("month" | "year", 1, false) => format!("next {unit}"),
            _ => {
                let plural = if count == 1 { "" } else { "s" };
                if past {
                    format!("{count} {unit}{plural} ago")
                } else {
                    format!("in {count} {unit}{plural}")
                }
            }
        },
        Locale::Ar => match (unit, count, past) {
            ("second", 0, _) => "الآن".into(),
            ("day", 1, true) => "أمس".into(),
            ("day", 1, false) => "غدًا".into(),
            ("day", 2, true) => "أول أمس".into(),
            ("month", 1, true) => "الشهر الماضي".into(),
            ("year", 1, true) => "السنة الماضية".into(),
            _ => {
                let words = match (count, count % 100) {
                    (1, _) => arabic[0].to_owned(),
                    (2, _) => arabic[1].to_owned(),
                    (_, 3..=10) => format!("{count} {}", arabic[2]),
                    (_, 11..=99) => format!("{count} {}", arabic[3]),
                    _ => format!("{count} {}", arabic[0]),
                };
                format!("{} {words}", if past { "قبل" } else { "خلال" })
            }
        },
    }
}

pub fn duration(ms: u64) -> String {
    if ms < 1_000 {
        return ltr(format_args!("{ms} ms"));
    }
    // The unit follows the rounded value, so 59.96 s reads as 1m 00s.
    let tenths = (ms + 50) / 100;
    if tenths < 600 {
        return ltr(format_args!("{}.{} s", tenths / 10, tenths % 10));
    }
    let seconds = (ms + 500) / 1_000;
    ltr(format_args!("{}m {:02}s", seconds / 60, seconds % 60))
}

/// A change with its sign, or a dash when nothing changed.
pub fn signed(change: i64, figure: impl Fn(u64) -> String) -> String {
    let sign = match change {
        0 => return "—".into(),
        1.. => "+",
        _ => "−",
    };
    let figure = figure(change.unsigned_abs());
    ltr(format_args!(
        "{sign}{}",
        figure.trim_matches(['\u{2066}', '\u{2069}'])
    ))
}

fn is_separator(c: char) -> bool {
    matches!(c, '/' | '\\')
}

pub fn short_name(path: &str) -> &str {
    path.rsplit(is_separator)
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

pub fn parent_path(path: &str) -> &str {
    let clean = path.trim_end_matches(is_separator);
    match clean.rfind(is_separator) {
        None => "",
        Some(0) => &clean[..1],
        Some(index) => &clean[..index],
    }
}

pub fn compact_path(path: &str, max: usize) -> String {
    let parts: Vec<_> = path
        .split(is_separator)
        .filter(|part| !part.is_empty())
        .collect();
    let [first, .., above, last] = parts.as_slice() else {
        return path.into();
    };
    if path.encode_utf16().count() <= max {
        return path.into();
    }
    let root = if path.starts_with(is_separator) {
        "/"
    } else {
        ""
    };
    format!("{root}{first}/…/{above}/{last}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_are_written_in_their_units() {
        assert_eq!(memory(512 << 20), ltr("512 MB"));
        assert_eq!(memory(36 << 30), ltr("36 GB"));
        assert_eq!(rate(0.), ltr("0 KB/s"));
        assert_eq!(rate(12.), ltr("<1 KB/s"));
        assert_eq!(celsius(61.6), ltr("62°C"));
        let time = (5 * 24 * 60 + 7 * 60 + 9) * 60;
        assert_eq!(running(time, Locale::En), "5 days, 7 hours");
        assert_eq!(running(time, Locale::Ar), "5 أيام و7 ساعات");
        assert_eq!(running(3_660, Locale::En), "1 hour, 1 minute");
        assert_eq!(running(20, Locale::En), "0 minutes");
    }

    #[test]
    fn figures_read_like_the_web_interface() {
        for (value, text) in [
            (0, "0 B"),
            (999, "999 B"),
            (1_234, "1.23 KB"),
            (1_500_000, "1.5 MB"),
            (12_340_000, "12.3 MB"),
            (999_999, "1 MB"),
            (123_456_789_000, "123 GB"),
            (2_500_000_000_000_000_000, "2,500 PB"),
        ] {
            assert_eq!(bytes(value), ltr(text));
        }
        assert_eq!(count(1_234_567), ltr("1,234,567"));
        assert_eq!(percent(0.125, 1), ltr("12.5%"));
        assert_eq!(percent(f64::NAN, 1), "0%");
    }

    #[test]
    fn times_read_in_the_largest_unit_that_fits() {
        for (seconds, en, ar) in [
            (0, "now", "الآن"),
            (-5, "5 seconds ago", "قبل 5 ثوانٍ"),
            (-60, "1 minute ago", "قبل دقيقة"),
            (-7_200, "2 hours ago", "قبل ساعتين"),
            (-86_400, "yesterday", "أمس"),
            (-86_400 * 12, "12 days ago", "قبل 12 يومًا"),
            (-86_400 * 30, "last month", "الشهر الماضي"),
            (-86_400 * 800, "2 years ago", "قبل سنتين"),
            (180, "in 3 minutes", "خلال 3 دقائق"),
        ] {
            assert_eq!(relative(seconds, Locale::En), en);
            assert_eq!(relative(seconds, Locale::Ar), ar);
        }
        assert_eq!(duration(999), ltr("999 ms"));
        assert_eq!(duration(59_960), ltr("1m 00s"));
        assert_eq!(duration(4_250), ltr("4.3 s"));
        assert_eq!(signed(-1_500_000, bytes), ltr("−1.5 MB"));
        assert_eq!(signed(0, bytes), "—");
        assert_eq!(signed(1_200, count), ltr("+1,200"));
    }

    #[test]
    fn paths_shorten_from_either_separator() {
        assert_eq!(short_name("/Users/me/Movies/"), "Movies");
        assert_eq!(short_name("/"), "/");
        assert_eq!(parent_path(r"C:\Users\me"), r"C:\Users");
        assert_eq!(parent_path("/tmp"), "/");
        assert_eq!(parent_path("file"), "");
        assert_eq!(compact_path("/a/b", 1), "/a/b");
        assert_eq!(compact_path("/Users/me/x/y/z", 5), "/Users/…/y/z");
        assert_eq!(compact_path("/Users/me/x/y/z", 56), "/Users/me/x/y/z");
    }
}
