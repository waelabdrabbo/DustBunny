//! GitHub's generated release notes as the plain list the update panel shows.

use crate::Result;
use regex::Regex;

pub fn print() -> Result {
    print!("{}", plain(&std::io::read_to_string(std::io::stdin())?));
    Ok(())
}

fn plain(notes: &str) -> String {
    let credit = Regex::new(r"\s+by @\S+ in https?://\S+$").unwrap();
    let fix = Regex::new(r"(?i)^fix(\([^)]*\))?!?:\s+").unwrap();
    let kind = Regex::new(r"^[a-z]+(\([^)]*\))?!?:\s+").unwrap();
    let mut items = Vec::new();
    for line in notes.lines().map(str::trim) {
        if line.starts_with("## New Contributors") || line.starts_with("**Full Changelog**") {
            break;
        }
        let Some(item) = line.strip_prefix(['*', '-']) else {
            continue;
        };
        if !item.starts_with(char::is_whitespace) {
            continue;
        }
        let mut item = credit.replace(item.trim(), "").into_owned();
        if let Some(prefix) = fix.find(&item) {
            let rest = &item[prefix.end()..];
            if !rest.to_lowercase().starts_with("fix") {
                item = format!("fix {rest}");
            }
        }
        let item = kind.replace(&item, "");
        let mut letters = item.trim().chars();
        if let Some(first) = letters.next() {
            items.push(format!("• {}{}", first.to_uppercase(), letters.as_str()));
        }
    }
    items.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_lose_their_prefixes_and_credits() {
        let notes = "## What's Changed\r\n\
            * feat(ui)!: add a panel by @someone in https://github.com/a/b/pull/1\r\n\
            * fix: wrong totals by @someone in https://github.com/a/b/pull/2\r\n\
            - fix(core): fixes a crash\r\n\
            * Plain title\r\n\
            **bold** text\r\n\
            ## New Contributors\r\n\
            * @someone made their first contribution\r\n";
        assert_eq!(
            plain(notes),
            "• Add a panel\n• Fix wrong totals\n• Fixes a crash\n• Plain title"
        );
    }
}
