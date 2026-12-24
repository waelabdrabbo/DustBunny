//! Packaging and release tasks: `cargo xtask <task>`.

mod appimage;
mod bundle;
mod feed;
mod icons;
mod notes;

use clap::Parser;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Parser)]
#[command(name = "cargo xtask", about)]
enum Task {
    /// Build the app and package it into target/[triple/]release/bundle.
    Bundle {
        /// Rust target, or universal-apple-darwin for both Mac architectures.
        #[arg(long)]
        target: Option<String>,
        /// Comma-separated: app, dmg, nsis, deb, appimage.
        #[arg(long, default_value = bundle::DEFAULT_FORMATS)]
        bundles: String,
    },
    /// Write the latest.json that installed copies read from the .sig files in
    /// a folder. Release notes come from the NOTES variable.
    UpdateFeed {
        folder: PathBuf,
        /// Where the release's files are downloaded from.
        url: String,
        #[arg(long, default_value = VERSION)]
        version: String,
    },
    /// Turn GitHub's generated notes on stdin into the update panel's list.
    ReleaseNotes,
    /// Rebuild every app icon from icons/AppIcon.icon (macOS with Xcode 26).
    Icons,
    /// Check the AppImage's metadata and .zsync before it is uploaded.
    VerifyAppimage,
}

fn main() -> Result {
    match Task::parse() {
        Task::Bundle { target, bundles } => bundle::bundle(target.as_deref(), &bundles),
        Task::UpdateFeed {
            folder,
            url,
            version,
        } => feed::write(&folder, &version, &url),
        Task::ReleaseNotes => notes::print(),
        Task::Icons => icons::build(),
        Task::VerifyAppimage => appimage::verify(),
    }
}

fn root() -> PathBuf {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent();
    crates.and_then(Path::parent).unwrap().to_owned()
}

fn app() -> PathBuf {
    root().join("crates").join("dustbunny-gpui")
}

fn config() -> Result<Value> {
    let text = std::fs::read_to_string(app().join("packager.json"))?;
    Ok(serde_json::from_str(&text)?)
}

fn text<'a>(config: &'a Value, key: &str) -> Result<&'a str> {
    let value = config[key].as_str();
    value.ok_or_else(|| format!("packager.json needs {key}").into())
}

fn run(command: &mut Command) -> Result {
    let program = command.get_program().to_string_lossy().into_owned();
    let status = command
        .status()
        .map_err(|err| format!("cannot run {program}: {err}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} failed: {status}").into())
    }
}

fn names(folder: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}
