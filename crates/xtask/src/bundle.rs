//! Packages the app with cargo-packager. The file names and signatures are the
//! ones installed copies, the cask and WinGet expect.

use crate::{Result, VERSION, app, appimage, config, names, root, run, text};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const PACKAGER: &str = "https://github.com/crabnebula-dev/cargo-packager";
// shortcut: an unreleased commit, move to the first release after 0.11.8
const PACKAGER_REV: &str = "45928aa4282cb03ed3ac9d7cee97266ca4c19a70";

const MAC: bool = cfg!(target_os = "macos");
pub const DEFAULT_FORMATS: &str = if MAC {
    "app,dmg"
} else if cfg!(windows) {
    "nsis"
} else {
    "appimage,deb"
};
const SIGNED: [&str; 4] = [".app.tar.gz", ".AppImage", ".deb", "-setup.exe"];
const PRIVATE_KEY: &str = "CARGO_PACKAGER_SIGN_PRIVATE_KEY";

fn given(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn cargo(deployment_target: &str) -> Command {
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.current_dir(root()).env_remove(PRIVATE_KEY);
    if MAC {
        cargo.env("MACOSX_DEPLOYMENT_TARGET", deployment_target);
    }
    cargo
}

pub fn bundle(target: Option<&str>, formats: &str) -> Result {
    let mut config = config()?;
    let product = text(&config, "productName")?.to_owned();
    let minimum = text(&config["macos"], "minimumSystemVersion")?.to_owned();
    let release = |triple: Option<&str>| -> PathBuf {
        let target = root().join("target");
        triple
            .map_or(target.clone(), |triple| target.join(triple))
            .join("release")
    };
    let universal = target == Some("universal-apple-darwin");
    let targets = if universal {
        vec![Some("aarch64-apple-darwin"), Some("x86_64-apple-darwin")]
    } else {
        vec![target]
    };

    let mut build = cargo(&minimum);
    build.args(["build", "--release", "--locked", "-p", "dustbunny-gpui"]);
    for triple in targets.iter().flatten() {
        build.args(["--target", triple]);
    }
    run(&mut build)?;

    let suffix = std::env::consts::EXE_SUFFIX;
    let built = targets
        .iter()
        .map(|triple| release(*triple).join(format!("dustbunny-gpui{suffix}")));
    let output = release(target);
    let bundle = output.join("bundle");
    if bundle.exists() {
        fs::remove_dir_all(&bundle)?;
    }
    fs::create_dir_all(&bundle)?;
    let binary = output.join(format!("dustbunny{suffix}"));
    if universal {
        let mut lipo = Command::new("lipo");
        run(lipo.arg("-create").args(built).arg("-output").arg(&binary))?;
    } else {
        for built in built {
            fs::copy(built, &binary)?;
        }
    }

    let tools = root().join("target").join("packager");
    run(cargo(&minimum)
        .args(["install", "--locked", "--git", PACKAGER])
        .args(["--rev", PACKAGER_REV, "--root"])
        .arg(&tools)
        .arg("cargo-packager"))?;
    let packager = tools.join("bin").join(format!("cargo-packager{suffix}"));

    config["version"] = json!(VERSION);
    config["outDir"] = json!(bundle);
    config["binaries"][0]["path"] = json!(binary);
    if let Some(target) = target {
        config["targetTriple"] = json!(target);
    }
    if MAC {
        let plist = output.join("Info.plist");
        fs::write(&plist, info_plist())?;
        config["macos"]["infoPlistPath"] = json!(plist);
        let identity = given("APPLE_SIGNING_IDENTITY").unwrap_or_else(|| "-".to_owned());
        config["macos"]["signingIdentity"] = json!(identity);
        config["resources"] = json!([{ "src": "icons/Assets.car", "target": "Assets.car" }]);
    }
    if cfg!(target_os = "linux") {
        appimage::render_metadata(text(&config, "homepage")?)?;
    }
    run(Command::new(&packager)
        .args(["--formats", formats, "--config", &config.to_string()])
        .current_dir(app())
        .env_remove(PRIVATE_KEY))?;

    let app_bundle = format!("{product}.app");
    let notarize = given("APPLE_ID").or_else(|| given("APPLE_KEYCHAIN_PROFILE"));
    if MAC && notarize.is_some() {
        // The packager only warns when it could not notarize.
        run(Command::new("xcrun")
            .args(["stapler", "validate"])
            .arg(bundle.join(&app_bundle)))?;
    }

    for name in names(&bundle)? {
        let wanted = published_name(&name, &product);
        if wanted != name {
            fs::rename(bundle.join(name), bundle.join(wanted))?;
        }
    }
    if bundle.join(&app_bundle).exists() {
        let arch = target.map_or(std::env::consts::ARCH, |triple| {
            triple.split('-').next().unwrap_or(triple)
        });
        run(Command::new("tar")
            .args(["--no-xattrs", "-czf"])
            .arg(format!("{product}_{VERSION}_{arch}.app.tar.gz"))
            .arg(&app_bundle)
            .env("COPYFILE_DISABLE", "1")
            .current_dir(&bundle))?;
    }
    if given("UPDATE_INFORMATION").is_some() {
        for name in names(&bundle)? {
            if name.ends_with(".AppImage") {
                run(Command::new("zsyncmake")
                    .args(["-u", &name, &name])
                    .current_dir(&bundle))?;
            }
        }
    }
    if given(PRIVATE_KEY).is_some() {
        sign(&packager, &bundle)?;
    }
    println!("Bundles in {}:", bundle.display());
    for name in names(&bundle)? {
        println!("  {name}");
    }
    Ok(())
}

/// The packager reads the key itself, from the same variable.
fn sign(packager: &Path, bundle: &Path) -> Result {
    for name in names(bundle)? {
        if SIGNED.iter().any(|suffix| name.ends_with(suffix)) {
            run(Command::new(packager)
                .args(["signer", "sign", "--app-version", VERSION, &name])
                .current_dir(bundle))?;
        }
    }
    Ok(())
}

fn published_name(name: &str, product: &str) -> String {
    let name = match name.strip_prefix("dust-bunny_") {
        Some(rest) => format!("{product}_{rest}"),
        None => name.to_owned(),
    };
    match name.strip_suffix("_x86_64.AppImage") {
        Some(rest) => format!("{rest}_amd64.AppImage"),
        None => name,
    }
}

fn info_plist() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleVersion</key><string>{VERSION}</string>
<key>CFBundleIconName</key><string>Icon</string>
</dict></plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_keep_the_names_already_published() {
        let name = |name| published_name(name, "DustBunny");
        assert_eq!(
            name("dust-bunny_1.0.0_amd64.deb"),
            "DustBunny_1.0.0_amd64.deb"
        );
        assert_eq!(
            name("DustBunny_1.0.0_x86_64.AppImage"),
            "DustBunny_1.0.0_amd64.AppImage"
        );
        assert_eq!(
            name("DustBunny_1.0.0_x64-setup.exe"),
            "DustBunny_1.0.0_x64-setup.exe"
        );
    }
}
