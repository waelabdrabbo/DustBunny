#[cfg(test)]
mod copy_rules;

use gpui::{App, Global, SharedString};
use gpui_base::LayoutDirection;
use std::collections::HashMap;
use std::sync::LazyLock;

type Table = HashMap<String, SharedString>;

static EN: LazyLock<Table> =
    LazyLock::new(|| table(include_str!("../locales/en.json")).expect("en.json is valid"));
static AR: LazyLock<Table> =
    LazyLock::new(|| table(include_str!("../locales/ar.json")).expect("ar.json is valid"));

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Locale {
    #[default]
    En,
    Ar,
}

impl Global for Locale {}

impl Locale {
    pub fn normalize(input: &str) -> Self {
        if input.to_lowercase().starts_with("ar") {
            Self::Ar
        } else {
            Self::En
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ar => "ar",
        }
    }

    fn table(self) -> &'static Table {
        match self {
            Self::En => &EN,
            Self::Ar => &AR,
        }
    }

    fn lookup(self, key: &str) -> Option<SharedString> {
        self.table().get(key).or_else(|| EN.get(key)).cloned()
    }

    fn plural(self, count: u64) -> &'static str {
        match (self, count, count % 100) {
            (Self::En, 1, _) => "one",
            (Self::En, ..) => "other",
            (Self::Ar, 0, _) => "zero",
            (Self::Ar, 1, _) => "one",
            (Self::Ar, 2, _) => "two",
            (Self::Ar, _, 3..=10) => "few",
            (Self::Ar, _, 11..=99) => "many",
            (Self::Ar, ..) => "other",
        }
    }
}

fn table(json: &str) -> serde_json::Result<Table> {
    fn flatten(prefix: &str, value: serde_json::Value, out: &mut Table) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, value) in map {
                    let path = if prefix.is_empty() {
                        key
                    } else {
                        format!("{prefix}.{key}")
                    };
                    flatten(&path, value, out);
                }
            }
            serde_json::Value::String(text) => {
                out.insert(prefix.to_owned(), line(text).into());
            }
            _ => {}
        }
    }
    let mut out = Table::new();
    flatten("", serde_json::from_str(json)?, &mut out);
    Ok(out)
}

fn is_arabic(letter: char) -> bool {
    ('\u{600}'..='\u{6ff}').contains(&letter)
}

/// A line takes its direction from its first letter, so Arabic text that
/// starts with a name or a figure needs a mark to still run right to left.
fn rtl_first(text: String) -> String {
    let first = text.chars().find(|letter| letter.is_alphabetic());
    if text.contains(is_arabic) && !first.is_some_and(is_arabic) {
        format!("\u{200f}{text}")
    } else {
        text
    }
}

/// DirectWrite skips isolates and starts every line left to right, so on
/// Windows Arabic text asks for its order with embeddings. The marks around
/// each figure keep it from joining a figure or a name beside it.
fn embedded(text: String) -> String {
    if !cfg!(windows) || !text.contains(is_arabic) {
        return text;
    }
    let text = text
        .replace('\u{2066}', "\u{200f}\u{202a}")
        .replace('\u{2069}', "\u{202c}\u{200f}");
    format!("\u{202b}{text}\u{202c}")
}

/// The text without the marks that order it, to compare what a person typed.
pub fn unmarked(text: &str) -> &str {
    text.trim_start_matches(['\u{200f}', '\u{202a}', '\u{202b}', '\u{2066}'])
}

/// A line in the direction of its language, however it starts.
pub fn line(text: String) -> String {
    embedded(rtl_first(text))
}

/// Facts on one line, reading in the interface's direction.
pub fn joined<T: AsRef<str>>(parts: &[T]) -> SharedString {
    let parts: Vec<&str> = parts.iter().map(AsRef::as_ref).collect();
    line(parts.join(" · ")).into()
}

pub fn set_locale(saved: Option<&str>, cx: &mut App) {
    let locale = match saved {
        Some(code) => Locale::normalize(code),
        None => Locale::normalize(&sys_locale::get_locale().unwrap_or_default()),
    };
    cx.set_global(locale);
    LayoutDirection::from_locale(locale.code()).set_global(cx);
    gpui_component::set_locale(locale.code());
}

pub fn t(cx: &App, key: &str) -> SharedString {
    cx.global::<Locale>()
        .lookup(key)
        .unwrap_or_else(|| key.to_owned().into())
}

/// `t` for text the backend also words, e.g. a catalog entry.
pub fn t_or(cx: &App, key: &str, default: &str) -> SharedString {
    cx.global::<Locale>()
        .lookup(key)
        .unwrap_or_else(|| default.to_owned().into())
}

pub fn t_with(cx: &App, key: &str, args: &[(&str, &str)]) -> SharedString {
    fill(&t(cx, key), args)
}

pub fn t_count(cx: &App, key: &str, count: u64, args: &[(&str, &str)]) -> SharedString {
    let locale = *cx.global::<Locale>();
    let template = locale
        .table()
        .get(&format!("{key}_{}", locale.plural(count)))
        .cloned()
        .or_else(|| {
            EN.get(&format!("{key}_{}", Locale::En.plural(count)))
                .cloned()
        })
        .unwrap_or_else(|| t(cx, key));
    let count = count.to_string();
    let mut args = args.to_vec();
    args.push(("count", &count));
    fill(&template, &args)
}

fn fill(template: &str, args: &[(&str, &str)]) -> SharedString {
    let text = interpolate(template, args);
    if template.contains(is_arabic) {
        embedded(text).into()
    } else {
        text.into()
    }
}

fn interpolate(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        let Some(len) = rest[start..].find("}}") else {
            break;
        };
        let name = rest[start + 2..start + len].trim();
        out.push_str(&rest[..start]);
        if let Some((_, value)) = args.iter().find(|(key, _)| *key == name) {
            out.push_str(value);
        }
        rest = &rest[start + len + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[test]
    fn both_catalogs_load_every_key() {
        assert!(EN.len() > 2000 && AR.len() >= EN.len());
        let missing: Vec<_> = EN.keys().filter(|key| !AR.contains_key(*key)).collect();
        assert!(missing.is_empty(), "missing in ar: {missing:?}");
    }

    #[test]
    fn locale_codes_normalize() {
        assert_eq!(Locale::normalize("ar_EG"), Locale::Ar);
        assert_eq!(Locale::normalize("en-GB"), Locale::En);
        assert_eq!(Locale::normalize("fr-FR"), Locale::En);
    }

    #[test]
    fn arabic_uses_all_six_plural_forms() {
        let forms = [0, 1, 2, 3, 10, 11, 99, 100, 102, 103].map(|n| Locale::Ar.plural(n));
        assert_eq!(
            forms,
            [
                "zero", "one", "two", "few", "few", "many", "many", "other", "other", "few"
            ]
        );
    }

    #[test]
    fn values_are_not_interpolated_twice() {
        let text = interpolate("{{a}} of {{ b }}{{gone}}", &[("a", "{{b}}"), ("b", "2")]);
        assert_eq!(text, "{{b}} of 2");
    }

    #[gpui::test]
    fn a_locale_change_switches_text_and_direction(cx: &mut TestAppContext) {
        cx.update(|cx| {
            set_locale(Some("ar"), cx);
            assert!(LayoutDirection::global(cx).is_rtl());
            assert_ne!(t(cx, "nav.scan"), "Scan");
            set_locale(Some("en"), cx);
            assert!(!LayoutDirection::global(cx).is_rtl());
            assert_eq!(t(cx, "nav.scan"), "Scan");
            assert_eq!(t(cx, "no.such.key"), "no.such.key");
        });
    }

    #[test]
    fn arabic_lines_run_right_to_left_whatever_they_start_with() {
        assert_eq!(
            rtl_first("Apple M1 · 16 نواة".to_owned()),
            "\u{200f}Apple M1 · 16 نواة"
        );
        assert_eq!(rtl_first("نواة · Apple M1".to_owned()), "نواة · Apple M1");
        assert_eq!(joined(&["Apple M1", "16 cores"]), "Apple M1 · 16 cores");
        assert!(AR["home.freeOf"].contains('\u{200f}'));
        assert!(!EN["home.freeOf"].contains('\u{200f}'));
    }

    /// Glyphs as they are drawn from left to right, each Arabic word as "ع".
    #[cfg(windows)]
    fn drawn<'a>(text: &str, glyphs: impl Iterator<Item = &'a gpui::ShapedGlyph>) -> String {
        let mut seen = std::collections::HashSet::new();
        let mut out = String::new();
        for glyph in glyphs {
            if !seen.insert(glyph.index) {
                continue;
            }
            match text[glyph.index..].chars().next() {
                Some(letter) if is_arabic(letter) => {
                    if !out.ends_with('ع') {
                        out.push('ع');
                    }
                }
                None | Some('\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') => {}
                Some(letter) => out.push(letter),
            }
        }
        out
    }

    /// Fails if the patched `gpui` is no longer in use.
    #[cfg(windows)]
    #[test]
    fn wrapped_arabic_fills_its_rows_in_reading_order() {
        use gpui::{TextRun, TextSystem, WindowTextSystem, px};

        let fonts = gpui_platform::current_platform(false).text_system();
        let fonts = WindowTextSystem::new(std::sync::Arc::new(TextSystem::new(fonts)));
        let rows = |text: &str, width: f32| {
            let run = TextRun {
                len: text.len(),
                font: gpui::font("Segoe UI"),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let text = SharedString::from(text.to_owned());
            let lines = fonts
                .shape_text(text, px(16.), &[run], Some(px(width)), None)
                .unwrap();
            let [line] = lines.as_slice() else {
                panic!("one paragraph");
            };
            let mut rows = vec![Vec::new()];
            let mut starts = Vec::new();
            for (run_ix, run) in line.runs().iter().enumerate() {
                for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
                    if line
                        .wrap_boundaries()
                        .contains(&gpui::WrapBoundary { run_ix, glyph_ix })
                    {
                        rows.push(Vec::new());
                        starts.push(glyph.position.x);
                    }
                    rows.last_mut().unwrap().push(glyph.clone());
                }
            }
            starts.insert(0, px(0.));
            starts.push(line.unwrapped_layout.width);
            for row in starts.windows(2) {
                assert!(row[1] - row[0] <= px(width), "{starts:?} in {width}");
            }
            rows
        };

        let sentence = "افحص مجلدًا لترى ما يشغل المساحة ثم احذف ما لا تحتاج إليه";
        let mixed = "يعرض DustBunny ما يشغل \u{2066}12.3 GB\u{2069} على القرص ثم يحذف ما لا تحتاج";
        for text in [sentence.to_owned(), line(mixed.to_owned())] {
            let rows = rows(&text, 140.);
            assert!(rows.len() > 2, "{text}");
            let words = |row: &Vec<gpui::ShapedGlyph>| {
                let ink = row.iter().map(|glyph| glyph.index);
                let ink = ink.filter(|ix| text[*ix..].starts_with(char::is_alphanumeric));
                (ink.clone().min().unwrap(), ink.max().unwrap())
            };
            for pair in rows.windows(2) {
                assert!(words(&pair[0]).1 < words(&pair[1]).0, "{text}");
            }
        }

        let cores = format!("{} أنوية", crate::format::count(8));
        let text = joined(&["AMD Ryzen 7 9800X3D 8-Core Processor", &cores]);
        let rows: Vec<_> = rows(&text, 230.)
            .iter()
            .map(|row| drawn(&text, row.iter()).trim().to_owned())
            .collect();
        assert_eq!(rows, ["AMD Ryzen 7 9800X3D 8-Core", "ع 8 · Processor"]);
    }

    #[cfg(windows)]
    #[gpui::test]
    fn arabic_lines_are_drawn_from_right_to_left(cx: &mut TestAppContext) {
        use crate::format::{bytes, count, ltr, memory, rate, uptime};

        let fonts = gpui_platform::current_platform(false).text_system();
        let font_id = fonts.font_id(&gpui::font("Segoe UI")).unwrap();
        let drawn = |text: &str| {
            let len = text.len();
            let line = fonts.layout_line(text, gpui::px(16.), &[gpui::FontRun { len, font_id }]);
            drawn(text, line.runs.iter().flat_map(|run| run.glyphs.iter()))
        };
        cx.update(|cx| {
            set_locale(Some("ar"), cx);
            let (used, total) = (memory(12_595 << 20), memory(32_358 << 20));
            let amounts = [("used", used.as_str()), ("total", &total)];
            let memory_used = t_with(cx, "status.memoryUsed", &amounts);
            let swap = t_with(cx, "status.memorySwap", &[("swap", &memory(2 << 30))]);
            let written = rate(5_000.);
            let written = [("rate", written.as_str())];
            let life = t_with(cx, "status.driveLifeLeft", &[("percent", "97")]);
            let written_size = t_with(cx, "status.driveWritten", &[("size", &bytes(1))]);
            let health = joined(&[t(cx, "home.healthVerified"), written_size]);
            let speed = t_with(cx, "status.rpm", &[("speed", &count(1_270))]);
            let fan = line(format!("{speed} / {}", count(3_000)));
            for (text, order) in [
                (memory_used.clone(), "31.6 GB ع ع 12.3 GB"),
                (joined(&[memory_used, swap]), "ع 2 GB · 31.6 GB ع ع 12.3 GB"),
                (
                    t_with(cx, "status.networkCaption", &written),
                    "5 KB/s ع · ع",
                ),
                (
                    t_with(cx, "status.diskActivityCaption", &written),
                    "5 KB/s ع · ع",
                ),
                (joined(&["الأسرع: CPU Fan"]), "CPU Fan :ع"),
                (joined(&["Apple M1", "نواة"]), "ع · Apple M1"),
                (
                    joined(&["نواة".to_owned(), bytes(1), bytes(2), ltr(r"C:\")]),
                    r"C:\ · 2 B · 1 B · ع",
                ),
                (uptime(5 * 86_400 + 7 * 3_600, cx).into(), "ع 7ع ع 5"),
                (life, "ع ع ع 97%"),
                (health, "1 B ع · ع"),
                (fan.into(), "3,000 / ع/ع 1,270"),
            ] {
                assert_eq!(drawn(&text), order, "{text:?}");
            }
            let mut cut = t(cx, "nav.scan").trim_end_matches('\u{202c}').to_owned();
            assert!(unmarked(&cut).starts_with(is_arabic));
            cut.push('…');
            assert_eq!(drawn(&cut), "…ع");

            set_locale(Some("en"), cx);
            let memory_used = t_with(cx, "status.memoryUsed", &amounts);
            assert_eq!(memory_used, format!("{used} of {total} used"));
            assert_eq!(drawn(&memory_used), "12.3 GB of 31.6 GB used");
        });
    }
}
