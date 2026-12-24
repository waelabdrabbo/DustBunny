use crate::components::icon;
use crate::i18n::{t, t_with};
use crate::theme::{is_light, tokens};
use dustbunny_core::runtimes::{RuntimeItemKind, RuntimeKind};
use gpui::{
    App, Hsla, IntoElement, ParentElement as _, Rgba, SharedString, div, prelude::*, px, rgb,
};

/// The name a core enum goes by in saved data, which the texts are keyed on.
pub fn wire(value: impl serde::Serialize) -> String {
    let value = serde_json::to_value(value).unwrap_or_default();
    value.as_str().unwrap_or_default().to_owned()
}

pub fn runtime_name(runtime: RuntimeKind, cx: &App) -> SharedString {
    t(cx, &format!("runtimes.runtime.{}", wire(runtime)))
}

pub fn item_title(kind: RuntimeItemKind, name: &str, cx: &App) -> SharedString {
    use RuntimeItemKind as Kind;
    let known = |key: String| {
        let text = t(cx, &key);
        if text == key {
            name.to_owned().into()
        } else {
            text
        }
    };
    match kind {
        Kind::DerivedData if name == "DerivedData" => t(cx, "runtimes.kind.derived_data"),
        Kind::Archives if name == "Archives" => t(cx, "runtimes.kind.archives"),
        Kind::PackageCache => known(format!("runtimes.package.{name}")),
        Kind::SimulatorRuntime => t_with(cx, "runtimes.kind.simulator_runtime", &[("name", name)]),
        Kind::BuildCache
        | Kind::Images
        | Kind::DanglingImages
        | Kind::Containers
        | Kind::Volumes
        | Kind::UnavailableSimulators
        | Kind::SimulatorCaches
        | Kind::OrphanedBlobs => known(format!("runtimes.kind.{}", wire(kind))),
        _ => name.to_owned().into(),
    }
}

/// The dark and light hue a runtime is known by; the rest stay muted.
fn hue(runtime: RuntimeKind, light: bool) -> Option<u32> {
    let (dark, bright) = match runtime {
        RuntimeKind::Ollama => (0xcfd6e0, 0x3f4856),
        RuntimeKind::LmStudio => (0xa98bfa, 0x6b46e0),
        RuntimeKind::HuggingFace => (0xffc247, 0x9a6200),
        RuntimeKind::ComfyUi => (0x63d7c0, 0x0f7a65),
        RuntimeKind::Docker => (0x4d9bf5, 0x1a62c6),
        RuntimeKind::Podman => (0xc07ce0, 0x8a3aae),
        RuntimeKind::Xcode => (0x69c1ff, 0x1570b5),
        RuntimeKind::PackageManager => (0xf4a261, 0xad5414),
        _ => return None,
    };
    Some(if light { bright } else { dark })
}

fn ink(runtime: RuntimeKind, light: bool, muted: Hsla) -> Hsla {
    let Some(hue) = hue(runtime, light) else {
        return muted;
    };
    let (hue, ground) = (rgb(hue), muted.to_rgb());
    let mix = |hue: f32, ground: f32| hue * 0.58 + ground * 0.42;
    Rgba {
        r: mix(hue.r, ground.r),
        g: mix(hue.g, ground.g),
        b: mix(hue.b, ground.b),
        a: 1.,
    }
    .into()
}

/// The application a runtime belongs to, as a small mark beside its store.
pub fn runtime_mark(runtime: RuntimeKind, cx: &App) -> impl IntoElement + use<> {
    let glyph = match runtime {
        RuntimeKind::Ollama => "runtime-ollama",
        RuntimeKind::LmStudio => "runtime-lm-studio",
        RuntimeKind::HuggingFace => "runtime-hugging-face",
        RuntimeKind::ComfyUi => "runtime-comfy-ui",
        RuntimeKind::Docker => "runtime-docker",
        RuntimeKind::Podman => "runtime-podman",
        RuntimeKind::LocalAi => "cpu-fill",
        RuntimeKind::Wsl2 => "hard-drives-fill",
        RuntimeKind::Xcode => "hammer-fill",
        RuntimeKind::PackageManager => "package-fill",
        _ => "cube-fill",
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(18.))
        .child(icon(
            glyph,
            px(15.),
            ink(runtime, is_light(cx), tokens(cx).muted),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Tokens, contrast};

    #[test]
    fn every_mark_stays_visible_in_both_themes() {
        use RuntimeKind as Kind;
        for (light, tokens) in [(false, Tokens::dark()), (true, Tokens::light())] {
            for runtime in [
                Kind::Ollama,
                Kind::LmStudio,
                Kind::HuggingFace,
                Kind::ComfyUi,
                Kind::Docker,
                Kind::Podman,
                Kind::Xcode,
                Kind::PackageManager,
            ] {
                let mark = ink(runtime, light, tokens.muted);
                assert!(contrast(mark, tokens.surface_sunken) >= 3., "{runtime:?}");
            }
        }
    }
}
