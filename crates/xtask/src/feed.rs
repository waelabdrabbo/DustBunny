//! The latest.json that installed copies read.

use crate::{Result, names};
use serde_json::{Map, json};
use std::fs;
use std::path::Path;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

const PACKAGES: [(&str, &[&str]); 4] = [
    (
        ".app.tar.gz",
        &[
            "darwin-aarch64",
            "darwin-aarch64-app",
            "darwin-x86_64",
            "darwin-x86_64-app",
            "darwin-universal",
            "darwin-universal-app",
        ],
    ),
    (".AppImage", &["linux-x86_64", "linux-x86_64-appimage"]),
    (".deb", &["linux-x86_64-deb"]),
    ("-setup.exe", &["windows-x86_64", "windows-x86_64-nsis"]),
];

pub fn write(folder: &Path, version: &str, url: &str) -> Result {
    let names = names(folder)?;
    let mut platforms = Map::new();
    for (suffix, keys) in PACKAGES {
        let found: Vec<&str> = names
            .iter()
            .filter_map(|name| name.strip_suffix(".sig"))
            .filter(|name| name.contains(&format!("_{version}_")) && name.ends_with(suffix))
            .collect();
        let [package] = found[..] else {
            let count = found.len();
            let folder = folder.display();
            return Err(format!(
                "expected one *_{version}_*{suffix}.sig in {folder}, found {count}"
            )
            .into());
        };
        let signature = fs::read_to_string(folder.join(format!("{package}.sig")))?;
        for key in keys {
            let entry = json!({ "signature": signature.trim(), "url": format!("{url}/{package}") });
            platforms.insert((*key).to_owned(), entry);
        }
    }
    let feed = json!({
        "version": version,
        "notes": std::env::var("NOTES").unwrap_or_default(),
        "pub_date": OffsetDateTime::now_utc().format(&Rfc3339)?,
        "platforms": platforms,
    });
    fs::write(
        folder.join("latest.json"),
        serde_json::to_string_pretty(&feed)?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_feed_names_every_platform_or_is_not_written() {
        let folder = tempfile::tempdir().unwrap();
        let sign = |name: &str| {
            fs::write(
                folder.path().join(format!("{name}.sig")),
                format!("{name}\n"),
            )
            .unwrap();
        };
        sign("DustBunny_1.2.3_universal.app.tar.gz");
        sign("DustBunny_1.2.3_amd64.AppImage");
        sign("DustBunny_1.2.3_amd64.deb");
        sign("DustBunny_1.2.2_x64-setup.exe");
        let feed = folder.path().join("latest.json");
        assert!(write(folder.path(), "1.2.3", "https://example.test").is_err());
        assert!(!feed.exists());

        sign("DustBunny_1.2.3_x64-setup.exe");
        write(folder.path(), "1.2.3", "https://example.test").unwrap();
        let feed: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(feed).unwrap()).unwrap();
        assert_eq!(feed["version"], "1.2.3");
        assert_eq!(feed["platforms"].as_object().unwrap().len(), 11);
        let windows = &feed["platforms"]["windows-x86_64"];
        assert_eq!(windows["signature"], "DustBunny_1.2.3_x64-setup.exe");
        assert_eq!(
            windows["url"],
            "https://example.test/DustBunny_1.2.3_x64-setup.exe"
        );
    }
}
