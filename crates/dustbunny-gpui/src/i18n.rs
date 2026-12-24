use gpui::{App, Global, SharedString};
use gpui_base::LayoutDirection;
use std::collections::HashMap;
use std::sync::LazyLock;

type Table = HashMap<String, SharedString>;

static EN: LazyLock<Table> = LazyLock::new(|| {
    table(include_str!("../../../src/i18n/locales/en.json")).expect("en.json is valid")
});
static AR: LazyLock<Table> = LazyLock::new(|| {
    table(include_str!("../../../src/i18n/locales/ar.json")).expect("ar.json is valid")
});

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
                out.insert(prefix.to_owned(), rtl_first(text).into());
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

/// Facts on one line, reading in the interface's direction.
pub fn joined<T: AsRef<str>>(parts: &[T]) -> SharedString {
    let parts: Vec<&str> = parts.iter().map(AsRef::as_ref).collect();
    rtl_first(parts.join(" · ")).into()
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
    interpolate(&t(cx, key), args).into()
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
    interpolate(&template, &args).into()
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
    fn locales_normalize_like_the_web_ui() {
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
            joined(&["Apple M1", "16 نواة"]),
            "\u{200f}Apple M1 · 16 نواة"
        );
        assert_eq!(joined(&["نواة", "Apple M1"]), "نواة · Apple M1");
        assert_eq!(joined(&["Apple M1", "16 cores"]), "Apple M1 · 16 cores");
        assert!(AR["home.freeOf"].starts_with('\u{200f}'));
        assert!(!EN["home.freeOf"].starts_with('\u{200f}'));
    }
}
