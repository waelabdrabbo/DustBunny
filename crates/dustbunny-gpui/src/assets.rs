use gpui::{App, AssetSource, Result, SharedString};
use std::borrow::Cow;

macro_rules! embedded {
    ($name:ident: $($path:literal),+ $(,)?) => {
        const $name: &[(&str, &[u8])] =
            &[$(($path, include_bytes!(concat!("../assets/", $path)))),+];
    };
}

embedded!(FILES:
    "brand/app-mark-circle.png",
    "brand/app-mark.png",
    "icons/arrow-clockwise-bold.svg",
    "icons/arrow-counter-clockwise-bold.svg",
    "icons/arrow-left-bold.svg",
    "icons/arrow-square-out-bold.svg",
    "icons/arrow-up-bold.svg",
    "icons/arrow-up-right-bold.svg",
    "icons/arrows-clockwise-bold.svg",
    "icons/arrows-left-right-bold.svg",
    "icons/battery-charging-duotone.svg",
    "icons/battery-high-duotone.svg",
    "icons/battery-low-duotone.svg",
    "icons/battery-medium-duotone.svg",
    "icons/battery-warning-duotone.svg",
    "icons/brackets-angle-duotone.svg",
    "icons/brackets-angle-fill.svg",
    "icons/broom-bold.svg",
    "icons/broom-duotone.svg",
    "icons/broom-fill.svg",
    "icons/calendar-blank-bold.svg",
    "icons/camera-bold.svg",
    "icons/caret-down-bold.svg",
    "icons/caret-right-bold.svg",
    "icons/caret-up-bold.svg",
    "icons/chart-pie-slice-bold.svg",
    "icons/chat-circle-dots-bold.svg",
    "icons/check-bold.svg",
    "icons/check-circle-bold.svg",
    "icons/check-circle-fill.svg",
    "icons/circle-bold.svg",
    "icons/circle-half-bold.svg",
    "icons/circle-notch-bold.svg",
    "icons/clock-bold.svg",
    "icons/clock-counter-clockwise-bold.svg",
    "icons/cloud-arrow-up-bold.svg",
    "icons/cloud-bold.svg",
    "icons/code-bold.svg",
    "icons/copy-bold.svg",
    "icons/cpu-bold.svg",
    "icons/cpu-duotone.svg",
    "icons/cpu-fill.svg",
    "icons/cube-fill.svg",
    "icons/database-bold.svg",
    "icons/desktop-bold.svg",
    "icons/desktop-duotone.svg",
    "icons/device-mobile-bold.svg",
    "icons/dots-three-bold.svg",
    "icons/download-simple-bold.svg",
    "icons/download-simple-duotone.svg",
    "icons/export-bold.svg",
    "icons/eye-bold.svg",
    "icons/fan-duotone.svg",
    "icons/file-bold.svg",
    "icons/file-dashed-bold.svg",
    "icons/file-x-bold.svg",
    "icons/folder-bold.svg",
    "icons/folder-open-bold.svg",
    "icons/folder-plus-bold.svg",
    "icons/folder-simple-bold.svg",
    "icons/folder-simple-dashed-bold.svg",
    "icons/funnel-simple-bold.svg",
    "icons/gear-six-bold.svg",
    "icons/gear-six-duotone.svg",
    "icons/ghost-bold.svg",
    "icons/globe-bold.svg",
    "icons/globe-simple-bold.svg",
    "icons/globe-simple-duotone.svg",
    "icons/graphics-card-duotone.svg",
    "icons/hammer-fill.svg",
    "icons/hand-grabbing-bold.svg",
    "icons/hard-drive-bold.svg",
    "icons/hard-drive-duotone.svg",
    "icons/hard-drives-bold.svg",
    "icons/hard-drives-fill.svg",
    "icons/heartbeat-duotone.svg",
    "icons/house-duotone.svg",
    "icons/images-bold.svg",
    "icons/info-bold.svg",
    "icons/key-bold.svg",
    "icons/keyboard-duotone.svg",
    "icons/link-bold.svg",
    "icons/linux-logo-bold.svg",
    "icons/lock-bold.svg",
    "icons/lock-key-bold.svg",
    "icons/lock-simple-bold.svg",
    "icons/magnifying-glass-bold.svg",
    "icons/memory-duotone.svg",
    "icons/minus-bold.svg",
    "icons/monitor-bold.svg",
    "icons/package-bold.svg",
    "icons/package-duotone.svg",
    "icons/package-fill.svg",
    "icons/pause-bold.svg",
    "icons/platform-macos.svg",
    "icons/platform-windows.svg",
    "icons/play-bold.svg",
    "icons/power-bold.svg",
    "icons/prohibit-bold.svg",
    "icons/pulse-bold.svg",
    "icons/pulse-duotone.svg",
    "icons/pulse-fill.svg",
    "icons/push-pin-bold.svg",
    "icons/push-pin-fill.svg",
    "icons/push-pin-slash-bold.svg",
    "icons/puzzle-piece-bold.svg",
    "icons/question-duotone.svg",
    "icons/robot-bold.svg",
    "icons/runtime-comfy-ui.svg",
    "icons/runtime-docker.svg",
    "icons/runtime-hugging-face.svg",
    "icons/runtime-lm-studio.svg",
    "icons/runtime-ollama.svg",
    "icons/runtime-podman.svg",
    "icons/scan-bold.svg",
    "icons/scan-duotone.svg",
    "icons/scan-fill.svg",
    "icons/scroll-bold.svg",
    "icons/selection-all-bold.svg",
    "icons/selection-slash-bold.svg",
    "icons/shield-bold.svg",
    "icons/shield-check-bold.svg",
    "icons/shield-warning-bold.svg",
    "icons/sidebar-simple-bold.svg",
    "icons/sliders-horizontal-bold.svg",
    "icons/sliders-horizontal-duotone.svg",
    "icons/sliders-horizontal-fill.svg",
    "icons/sort-ascending-bold.svg",
    "icons/sparkle-bold.svg",
    "icons/square-bold.svg",
    "icons/squares-four-bold.svg",
    "icons/stack-bold.svg",
    "icons/tag-bold.svg",
    "icons/terminal-bold.svg",
    "icons/terminal-window-bold.svg",
    "icons/trash-bold.svg",
    "icons/upload-simple-bold.svg",
    "icons/user-check-bold.svg",
    "icons/warning-bold.svg",
    "icons/warning-circle-bold.svg",
    "icons/wifi-high-duotone.svg",
    "icons/x-bold.svg",
    "icons/x-circle-bold.svg",
);

embedded!(FONTS:
    "fonts/DustBunnyArabic-Bold.ttf",
    "fonts/DustBunnyArabic-Medium.ttf",
    "fonts/DustBunnyArabic-Regular.ttf",
    "fonts/DustBunnyArabic-SemiBold.ttf",
    "fonts/Inter-Bold.ttf",
    "fonts/Inter-Medium.ttf",
    "fonts/Inter-Regular.ttf",
    "fonts/Inter-SemiBold.ttf",
);

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        // gpui-component's menus ask for the tick under its own name.
        let path = match path {
            "icons/check.svg" => "icons/check-bold.svg",
            // gpui's SVG text knows only the system fonts and these two files.
            "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf" => "fonts/Inter-Medium.ttf",
            "fonts/lilex/Lilex-Regular.ttf" => "fonts/DustBunnyArabic-Medium.ttf",
            path => path,
        };
        Ok(FILES
            .iter()
            .chain(FONTS)
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(FILES
            .iter()
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| SharedString::from(*name))
            .collect())
    }
}

pub fn load_fonts(cx: &App) {
    let fonts = FONTS
        .iter()
        .map(|(_, bytes)| Cow::Borrowed(*bytes))
        .collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        tracing::warn!(?err, "cannot load the bundled fonts");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_folder_is_fully_embedded() {
        for folder in ["brand", "icons"] {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
            for entry in std::fs::read_dir(root.join(folder)).unwrap() {
                let name = entry.unwrap().file_name().into_string().unwrap();
                let path = format!("{folder}/{name}");
                assert!(Assets.load(&path).unwrap().is_some(), "{path}");
            }
        }
    }
}
