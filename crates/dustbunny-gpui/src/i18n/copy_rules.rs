//! The copy standard in docs/i18n.md, checked on both catalogs.

use super::{AR, EN, Locale, Table};
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const SHARED: [(&str, &str); 5] = [
    (
        r"\.\.\.",
        "use an ellipsis character (…) instead of three dots",
    ),
    ("!", "no exclamation marks"),
    (r"^\s|\s$", "no leading or trailing whitespace"),
    (" {2,}", "no doubled spaces"),
    (r"^\s*$", "no empty strings"),
];
const ENGLISH: [(&str, &str); 7] = [
    (
        r"\bthis Mac\b",
        "say \"this computer\": only macOS-specific advice may name macOS",
    ),
    (r"\bcentre\b", "use American spelling (\"center\")"),
    (r"\bbackend\b", "no developer vocabulary"),
    (r"\bin this build\b", "no developer vocabulary"),
    (r"\bnetwork callers\b", "no developer vocabulary"),
    (r"\bguesswork\b", "no freeware vocabulary"),
    (r"\bsafety net\b", "no freeware vocabulary"),
];
const ARABIC: [(&str, &str); 2] = [
    (",", "use the Arabic comma (،)"),
    ("[٠-٩]", "use Western digits (0-9) consistently"),
];
/// Phrases reserved for another concept.
const ARABIC_FORBIDDEN: [&str; 16] = [
    "سلة التنظيف",
    "سلة المحذوفات",
    "وحدات تحميل متجاوزة",
    "صلاحية مرفوضة",
    "قياسات استخدام",
    "Dust Index",
    "ذاكرات التطبيقات المؤقتة",
    "ذاكرات التخزين المؤقت",
    "قابلة للاستعادة",
    "آخر مسح",
    "عمليات مسح",
    "قبل مسحك",
    "استرجعت",
    "لا يغادر شيء",
    "هذا الكمبيوتر",
    "المجلدات المزارة",
];
const SAME_IN_ARABIC: [&str; 9] = [
    "app.name",
    "runtimes.runtime.ollama",
    "runtimes.runtime.lm_studio",
    "runtimes.runtime.hugging_face",
    "runtimes.runtime.comfy_ui",
    "runtimes.runtime.docker",
    "runtimes.runtime.podman",
    "runtimes.runtime.xcode",
    "runtimes.kind.derived_data",
];

type Texts = BTreeMap<String, String>;

/// The catalog without the direction marks added on load.
fn texts(table: &Table) -> Texts {
    let text = |value: &str| value.replace(['\u{200f}', '\u{202a}', '\u{202b}', '\u{202c}'], "");
    table
        .iter()
        .map(|(key, value)| (key.clone(), text(value)))
        .collect()
}

fn plural_stem(key: &str) -> Option<&str> {
    let (stem, form) = key.rsplit_once('_')?;
    ["zero", "one", "two", "few", "many", "other"]
        .contains(&form)
        .then_some(stem)
}

fn plural_keys(locale: Locale, stem: &str) -> BTreeSet<String> {
    (0..=100)
        .map(|count| format!("{stem}_{}", locale.plural(count)))
        .collect()
}

fn placeholders(text: &str) -> Vec<&str> {
    let parts = text.split("{{").skip(1);
    let mut names: Vec<_> = parts
        .filter_map(|part| Some(part.split_once("}}")?.0.trim()))
        .collect();
    names.sort_unstable();
    names
}

fn parity(en: &Texts, ar: &Texts) -> Vec<String> {
    let mut problems = Vec::new();
    let mut expected = BTreeSet::new();
    let stems: BTreeSet<_> = en.keys().filter_map(|key| plural_stem(key)).collect();
    for (key, text) in en.iter().filter(|(key, _)| plural_stem(key).is_none()) {
        expected.insert(key.clone());
        match ar.get(key) {
            None => problems.push(format!("ar: missing key {key}")),
            Some(arabic) if placeholders(text) != placeholders(arabic) => {
                problems.push(format!("ar: placeholder mismatch for {key}"));
            }
            Some(_) => {}
        }
    }
    for stem in stems {
        for key in plural_keys(Locale::En, stem) {
            if !en.contains_key(&key) {
                problems.push(format!("en: missing plural form {key}"));
            }
        }
        let reference = en.get(&format!("{stem}_other"));
        let reference = reference.map_or(Vec::new(), |text| placeholders(text));
        for key in plural_keys(Locale::Ar, stem) {
            if let Some(text) = ar.get(&key) {
                let actual = placeholders(text);
                for name in actual.iter().filter(|name| !reference.contains(name)) {
                    problems.push(format!(
                        "ar: unexpected placeholder {{{{{name}}}}} in {key}"
                    ));
                }
                for name in &reference {
                    if !["count", "formatted"].contains(name) && !actual.contains(name) {
                        problems.push(format!("ar: missing placeholder {{{{{name}}}}} in {key}"));
                    }
                }
            } else {
                problems.push(format!("ar: missing plural form {key}"));
            }
            expected.insert(key);
        }
    }
    let extra = ar.keys().filter(|key| !expected.contains(*key));
    problems.extend(extra.map(|key| format!("ar: extra key {key}")));
    problems
}

fn wording(name: &str, texts: &Texts, rules: &[(&str, &str)]) -> Vec<String> {
    let mut problems = Vec::new();
    for (pattern, message) in SHARED.iter().chain(rules) {
        let pattern = Regex::new(pattern).unwrap();
        let broken = texts.iter().filter(|(_, text)| pattern.is_match(text));
        problems.extend(broken.map(|(key, _)| format!("{name}: {key}: {message}")));
    }
    problems
}

fn problems(en: &Texts, ar: &Texts) -> Vec<String> {
    let mut problems = parity(en, ar);
    problems.extend(wording("en", en, &ENGLISH));
    problems.extend(wording("ar", ar, &ARABIC));
    for (key, text) in ar {
        for phrase in ARABIC_FORBIDDEN {
            if text.contains(phrase) {
                problems.push(format!("ar: {key}: {phrase} is reserved"));
            }
        }
        if en.get(key) == Some(text) && !SAME_IN_ARABIC.contains(&key.as_str()) {
            problems.push(format!("ar: {key}: untranslated value"));
        }
    }
    problems
}

/// The literal keys passed to `t`, `t_with` and `t_count` outside the tests.
fn keys_in_code(folder: &Path, call: &Regex, keys: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            keys_in_code(&path, call, keys);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let source = std::fs::read_to_string(&path)
                .unwrap()
                .replace("\r\n", "\n");
            let code = source.split("#[cfg(test)]\nmod tests").next().unwrap();
            keys.extend(call.captures_iter(code).map(|found| found[1].to_owned()));
        }
    }
}

#[test]
fn the_catalogs_follow_the_copy_standard() {
    let problems = problems(&texts(&EN), &texts(&AR));
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_key_in_the_code_has_a_text() {
    let call = Regex::new(r#"\bt(?:_with|_count)?\(\s*&?\w+,\s*"([^"{]+)""#).unwrap();
    let mut keys = BTreeSet::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    keys_in_code(&source, &call, &mut keys);
    assert!(keys.len() > 800, "found only {} keys", keys.len());
    keys.retain(|key| !EN.contains_key(key) && !EN.contains_key(&format!("{key}_other")));
    assert!(keys.is_empty(), "missing in en: {keys:?}");
}

#[test]
fn broken_catalogs_are_reported() {
    let catalog = |entries: &[(&str, &str)]| -> Texts {
        let owned = |(key, text): &(&str, &str)| ((*key).to_owned(), (*text).to_owned());
        entries.iter().map(owned).collect()
    };
    let en = catalog(&[
        ("a", "Open {{name}}"),
        ("b", "Wait..."),
        ("c", "Same"),
        ("n_one", "{{count}} file in {{place}}"),
        ("n_other", "{{count}} files in {{place}}"),
    ]);
    let ar = catalog(&[
        ("a", "افتح"),
        ("c", "Same"),
        ("extra", "سلة المحذوفات"),
        ("n_zero", "لا شيء"),
        ("n_one", "{{place}}"),
        ("n_two", "{{place}} {{other}}"),
        ("n_few", "{{place}}"),
        ("n_many", "{{place}}"),
    ]);
    let found = problems(&en, &ar);
    for expected in [
        "ar: placeholder mismatch for a",
        "ar: missing key b",
        "ar: extra key extra",
        "ar: missing placeholder {{place}} in n_zero",
        "ar: unexpected placeholder {{other}} in n_two",
        "ar: missing plural form n_other",
        "en: b: use an ellipsis character (…) instead of three dots",
        "ar: extra: سلة المحذوفات is reserved",
        "ar: c: untranslated value",
    ] {
        assert!(
            found.iter().any(|problem| problem == expected),
            "{expected}"
        );
    }
    assert_eq!(found.len(), 9, "{found:?}");
}
