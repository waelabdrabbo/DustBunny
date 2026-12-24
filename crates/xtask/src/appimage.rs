//! The Linux desktop entry and AppStream metadata, and the check that a built
//! AppImage carries them.

use crate::{Result, VERSION, app, config, root, run, text};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use time::OffsetDateTime;

pub fn render_metadata(homepage: &str) -> Result {
    let built = match std::env::var("SOURCE_DATE_EPOCH") {
        Ok(epoch) => OffsetDateTime::from_unix_timestamp(epoch.parse()?)?,
        Err(_) => OffsetDateTime::now_utc(),
    };
    let write = |name: &str, values: &[(&str, &str)]| -> Result {
        let template = fs::read_to_string(app().join(format!("{name}.in")))?;
        let rendered = render(&template, values).map_err(|err| format!("{name}.in {err}"))?;
        Ok(fs::write(app().join(name), rendered)?)
    };
    write(
        "linux.desktop",
        &[
            ("@VERSION@", VERSION),
            ("@ARCH@", std::env::consts::ARCH),
            ("@HOMEPAGE@", homepage),
        ],
    )?;
    write(
        "linux.metainfo.xml",
        &[
            ("@VERSION@", VERSION),
            ("@HOMEPAGE@", homepage.trim_end_matches('/')),
            ("@DATE@", &built.date().to_string()),
        ],
    )
}

fn render(template: &str, values: &[(&str, &str)]) -> std::result::Result<String, String> {
    let mut rendered = template.to_owned();
    for (token, value) in values {
        if !rendered.contains(token) {
            return Err(format!("is missing {token}"));
        }
        rendered = rendered.replace(token, value);
    }
    Ok(rendered)
}

fn expect_field(file: &str, separator: char, key: &str, expected: &str) -> Result {
    let found = file
        .lines()
        .filter_map(|line| line.split_once(separator))
        .find(|(name, _)| name.trim() == key)
        .map(|(_, value)| value.trim());
    if found.is_some_and(|value| value.eq_ignore_ascii_case(expected)) {
        return Ok(());
    }
    let found = found.unwrap_or("nothing");
    Err(format!("expected {key} to be {expected}, found {found}").into())
}

pub fn verify() -> Result {
    let config = config()?;
    let product = text(&config, "productName")?;
    let homepage = text(&config, "homepage")?;
    let repository = homepage
        .strip_prefix("https://github.com/")
        .and_then(|path| path.trim_end_matches('/').split_once('/'));
    let Some((owner, repository)) = repository else {
        return Err(format!("homepage is not a GitHub repository: {homepage}").into());
    };

    let bundle = root().join("target").join("release").join("bundle");
    let name = format!("{product}_{VERSION}_amd64.AppImage");
    let image = bundle.join(&name);
    let contents =
        fs::read(&image).map_err(|err| format!("cannot read {}: {err}", image.display()))?;
    let update =
        format!("gh-releases-zsync|{owner}|{repository}|latest|{product}_*_amd64.AppImage.zsync");
    if !contents
        .windows(update.len())
        .any(|part| part == update.as_bytes())
    {
        return Err(format!("{name} has no update information, expected {update}").into());
    }

    let zsync = fs::read(bundle.join(format!("{name}.zsync")))
        .map_err(|err| format!("cannot read {name}.zsync: {err}"))?;
    let zsync = String::from_utf8_lossy(&zsync);
    let sum = Command::new("sha1sum").arg(&image).output()?;
    let sum = String::from_utf8(sum.stdout)?;
    let sum = sum.split_whitespace().next().ok_or("sha1sum failed")?;
    expect_field(&zsync, ':', "Filename", &name)?;
    expect_field(&zsync, ':', "URL", &name)?;
    expect_field(&zsync, ':', "Length", &contents.len().to_string())?;
    expect_field(&zsync, ':', "SHA-1", sum)?;

    let scratch = root().join("target").join("appimage-check");
    if scratch.exists() {
        fs::remove_dir_all(&scratch)?;
    }
    fs::create_dir_all(&scratch)?;
    run(Command::new(&image)
        .arg("--appimage-extract")
        .current_dir(&scratch)
        .stdout(Stdio::null()))?;
    let share = scratch.join("squashfs-root").join("usr").join("share");
    verify_metadata(&share, product, homepage)?;
    fs::remove_dir_all(&scratch)?;
    println!("Verified {name} and its zsync metadata");
    Ok(())
}

fn verify_metadata(share: &Path, product: &str, homepage: &str) -> Result {
    let desktop = share
        .join("applications")
        .join(format!("{product}.desktop"));
    let desktop = fs::read_to_string(&desktop)
        .map_err(|err| format!("cannot read {}: {err}", desktop.display()))?;
    for (key, expected) in [
        ("Name", product),
        ("Exec", "dustbunny"),
        ("Type", "Application"),
        ("X-AppImage-Name", product),
        ("X-AppImage-Homepage", homepage),
        ("X-AppImage-UpdateURL", homepage),
        ("X-AppImage-Version", VERSION),
        ("X-AppImage-Arch", "x86_64"),
    ] {
        expect_field(&desktop, '=', key, expected)?;
    }
    let metainfo = share
        .join("metainfo")
        .join(format!("{product}.metainfo.xml"));
    let metainfo = fs::read_to_string(&metainfo)
        .map_err(|err| format!("cannot read {}: {err}", metainfo.display()))?;
    for expected in [
        format!("<id>{product}.desktop</id>"),
        format!(r#"<launchable type="desktop-id">{product}.desktop</launchable>"#),
        format!(r#"<release version="{VERSION}""#),
    ] {
        if !metainfo.contains(&expected) {
            return Err(format!("the AppStream metadata has no {expected}").into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_templates_hold_every_value() {
        let read = |name: &str| fs::read_to_string(app().join(name)).unwrap();
        let desktop = render(
            &read("linux.desktop.in"),
            &[
                ("@VERSION@", "1"),
                ("@ARCH@", "x86_64"),
                ("@HOMEPAGE@", "h"),
            ],
        );
        assert!(!desktop.unwrap().contains('@'));
        let metainfo = [("@VERSION@", "1"), ("@HOMEPAGE@", "h"), ("@DATE@", "d")];
        let metainfo = render(&read("linux.metainfo.xml.in"), &metainfo).unwrap();
        assert!(metainfo.contains(r#"<release version="1""#));
        assert!(render("", &[("@VERSION@", "1")]).is_err());
    }

    #[test]
    fn a_field_must_match() {
        let file = "[Desktop Entry]\nName=DustBunny\n";
        assert!(expect_field(file, '=', "Name", "DustBunny").is_ok());
        assert!(expect_field(file, '=', "Name", "Other").is_err());
        assert!(expect_field(file, '=', "Exec", "dustbunny").is_err());
    }
}
