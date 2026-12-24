//! Every app icon, generated from icons/AppIcon.icon. Needs Xcode 26.

use crate::{Result, app, root, run};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

const CANVAS: &str = "1024";
/// Apple's Big Sur icon grid: the artwork spans 824 of the 1024 canvas.
const MACOS_ARTWORK: &str = "824";

pub fn build() -> Result {
    let icons = app().join("icons");
    let document = icons.join("AppIcon.icon");
    let master = root().join("assets").join("icon-source.png");
    let work = tempfile::tempdir()?;
    let work = work.path();

    compile_assets(&document, &icons.join("Assets.car"), work)?;

    let developer = Command::new("xcode-select").arg("-p").output()?;
    let developer = String::from_utf8(developer.stdout)?;
    // /usr/bin/ictool is a stub that only understands actool's arguments.
    let ictool = Path::new(developer.trim())
        .with_file_name("Applications")
        .join("Icon Composer.app/Contents/Executables/ictool");
    run(Command::new(ictool)
        .arg(&document)
        .args(["--export-image", "--output-file"])
        .arg(&master)
        .args(["--platform", "macOS", "--rendition", "Default"])
        .args(["--width", CANVAS, "--height", CANVAS, "--scale", "1"]))?;

    for (name, size) in [
        ("32x32.png", 32),
        ("64x64.png", 64),
        ("128x128.png", 128),
        ("128x128@2x.png", 256),
        ("icon.png", 512),
    ] {
        resize(&master, size, &icons.join(name))?;
    }
    let mut images = Vec::new();
    for size in [16, 24, 32, 48, 64, 256] {
        let png = work.join(format!("{size}.png"));
        resize(&master, size, &png)?;
        images.push((size, fs::read(png)?));
    }
    fs::write(icons.join("icon.ico"), ico(&images))?;

    let padded = work.join("padded.png");
    run(Command::new("swift")
        .arg(root().join("scripts").join("pad-icon.swift"))
        .args([&master, &padded])
        .args([MACOS_ARTWORK, CANVAS]))?;
    let set = work.join("icon.iconset");
    fs::create_dir(&set)?;
    for size in [16, 32, 128, 256, 512] {
        resize(&padded, size, &set.join(format!("icon_{size}x{size}.png")))?;
        let double = set.join(format!("icon_{size}x{size}@2x.png"));
        resize(&padded, size * 2, &double)?;
    }
    run(Command::new("iconutil")
        .args(["-c", "icns"])
        .arg(set)
        .arg("-o")
        .arg(icons.join("icon.icns")))
}

/// The Liquid Glass icon for macOS 26. actool names it after the document.
fn compile_assets(document: &Path, output: &Path, work: &Path) -> Result {
    let icon = work.join("Icon.icon");
    run(Command::new("cp").arg("-R").args([document, &icon]))?;
    let compiled = work.join("compiled");
    fs::create_dir(&compiled)?;
    run(Command::new("actool")
        .arg(icon)
        .arg("--compile")
        .arg(&compiled)
        .args(["--output-format", "human-readable-text"])
        .args(["--notices", "--warnings"])
        .arg("--output-partial-info-plist")
        .arg(compiled.join("Info.plist"))
        .args(["--app-icon", "Icon", "--include-all-app-icons"])
        .args(["--accent-color", "AccentColor"])
        .args(["--enable-on-demand-resources", "NO"])
        .args(["--development-region", "en", "--target-device", "mac"])
        .args(["--minimum-deployment-target", "26.0"])
        .args(["--platform", "macosx"]))?;
    fs::copy(compiled.join("Assets.car"), output)
        .map_err(|err| format!("actool made no Assets.car: {err}"))?;
    Ok(())
}

fn resize(input: &Path, size: u32, output: &Path) -> Result {
    let size = size.to_string();
    run(Command::new("sips")
        .args(["-z", &size, &size])
        .arg(input)
        .arg("--out")
        .arg(output)
        .stdout(Stdio::null()))
}

fn ico(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut file = vec![0, 0, 1, 0, images.len() as u8, 0];
    let mut offset = 6 + 16 * images.len();
    for (size, png) in images {
        // A side of 256 is written as 0.
        let side = *size as u8;
        file.extend([side, side, 0, 0, 1, 0, 32, 0]);
        file.extend((png.len() as u32).to_le_bytes());
        file.extend((offset as u32).to_le_bytes());
        offset += png.len();
    }
    for (_, png) in images {
        file.extend(png);
    }
    file
}
