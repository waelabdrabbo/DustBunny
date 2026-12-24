use crate::i18n::Locale;
use dustbunny_core::settings::Theme as ThemeSetting;
use gpui::{App, BoxShadow, Font, Global, Hsla, Pixels, WindowAppearance, point, px, rgba};
use gpui_component::{Theme, ThemeMode};

pub const RADIUS_XS: Pixels = px(6.);
pub const RADIUS_SM: Pixels = px(10.);
pub const RADIUS_MD: Pixels = px(14.);
pub const RADIUS_LG: Pixels = px(16.);

pub const CONTROL_SM: Pixels = px(28.);
pub const CONTROL_MD: Pixels = px(32.);
pub const CONTROL_LG: Pixels = px(36.);

pub const PAGE_PAD: Pixels = px(16.);

pub const FONT_MONO: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else if cfg!(windows) {
    "Consolas"
} else {
    "DejaVu Sans Mono"
};
pub const FS_MICRO: Pixels = px(11.);
pub const FS_META: Pixels = px(12.);
pub const FS_BODY: Pixels = px(13.);
pub const FS_READ: Pixels = px(14.);
pub const FS_CARD: Pixels = px(15.);
pub const FS_SECTION: Pixels = px(16.);
pub const FS_HEADING: Pixels = px(17.);
pub const FS_TITLE: Pixels = px(24.);
pub const FS_FIGURE: Pixels = px(32.);

pub const MOTION_FAST: f32 = 0.14;
pub const MOTION_BASE: f32 = 0.18;
pub const MOTION_LAYOUT: f32 = 0.22;

type Shadow = Vec<BoxShadow>;

macro_rules! tokens {
    (colors { $($color:ident: $dark:expr, $light:expr;)+ } shadows { $($shadow:ident: $dark_shadow:expr, $light_shadow:expr;)+ }) => {
        #[derive(Clone, Debug)]
        pub struct Tokens {
            $(pub $color: Hsla,)+
            $(pub $shadow: Shadow,)+
        }

        impl Tokens {
            pub fn dark() -> Self {
                Self { $($color: rgba($dark).into(),)+ $($shadow: shadow(&$dark_shadow),)+ }
            }

            pub fn light() -> Self {
                Self { $($color: rgba($light).into(),)+ $($shadow: shadow(&$light_shadow),)+ }
            }
        }
    };
}

const fn mix(rgb: u32, percent: f32) -> u32 {
    (rgb << 8) | (percent * 2.55 + 0.5) as u32
}

const NIGHT: u32 = 0x020610;
const INK: u32 = 0x0b2149;
const SOFT: u32 = 0xc6d6f0;

/// Each layer is `(y, blur, spread, color, opacity percent)`.
fn shadow(layers: &[(f32, f32, f32, u32, f32)]) -> Shadow {
    layers
        .iter()
        .map(|&(y, blur, spread, color, opacity)| BoxShadow {
            color: rgba(mix(color, opacity)).into(),
            offset: point(px(0.), px(y)),
            blur_radius: px(blur),
            spread_radius: px(spread),
            inset: false,
        })
        .collect()
}

tokens! {
    colors {
        bg: 0x070e1cff, 0xf2f5faff;
        surface: 0x0f1a2eff, 0xffffffff;
        surface_raised: 0x182742ff, 0xffffffff;
        surface_hover: 0x1f2b3fff, 0xf2f3f5ff;
        surface_sunken: 0x040812ff, 0xe6ecf6ff;
        active: 0x243759ff, 0xe2e7f2ff;
        border: 0x1d2d4aff, 0xd5deedff;
        border_strong: 0x2f4368ff, 0xb4c2dbff;
        text: 0xf4f8ffff, 0x0b2149ff;
        text_soft: 0xc6d6f0ff, 0x1e3a68ff;
        muted: 0x88a1c7ff, 0x47618aff;
        accent: 0x0a84ffff, 0x007affff;
        accent_ink: 0x040c1aff, 0x040c1aff;
        accent_text: 0x61b3ffff, 0x005fccff;
        accent_wash: mix(0x0a84ff, 16.), mix(0x007aff, 12.);
        positive: 0x30d158ff, 0x1a7f37ff;
        negative: 0xff6961ff, 0xd1242fff;
        negative_strong: 0xff8078ff, 0xb31b25ff;
        negative_ink: 0x240605ff, 0xffffffff;
        negative_soft: 0x2e151cff, 0xfdebedff;
        row_hover: mix(SOFT, 9.), mix(INK, 5.5);
        row_expanded: mix(SOFT, 5.5), mix(INK, 3.5);
        row_selected: 0x243759ff, 0xe2e7f2ff;
        hover_overlay: mix(SOFT, 13.), mix(INK, 8.5);
        press_overlay: mix(SOFT, 19.), mix(INK, 13.);
        warning: 0xffaa33ff, 0xb25000ff;
        warning_mark: 0xff9500ff, 0xcc5d00ff;
        info: 0x66b8ffff, 0x005fccff;
        focus: 0xf4f8ffff, 0x0b2149ff;
        scrim: mix(0x040812, 72.), mix(INK, 42.);
        control_bg: 0x1e3052ff, 0xe6ecf6ff;
        control_bg_hover: 0x273c63ff, 0xd8e0efff;
        track: 0x0b1426ff, 0xdce3f0ff;
        track_active: 0x304975ff, 0xffffffff;
        primary_fill: 0x0a84ffff, 0x007affff;
        primary_ink: 0xffffffff, 0xffffffff;
        primary_fill_hover: 0x2492ffff, 0x006be6ff;
        toast_bg: 0x182742ff, 0x0b2149ff;
        toast_text: 0xf4f8ffff, 0xf4f8ffff;
        toast_muted: 0xa6bce0ff, 0xb6c9e8ff;
        toast_icon: 0x30d158ff, 0x30d158ff;
        toast_action: 0x61b3ffff, 0x61b3ffff;
        toast_hover: mix(0xf4f8ff, 14.), mix(0xf4f8ff, 14.);
    }
    shadows {
        shadow_card:
            [(1., 2., 0., NIGHT, 48.), (14., 36., -18., NIGHT, 90.)],
            [(1., 3., 0., INK, 6.), (14., 34., -18., INK, 18.)];
        shadow_raised:
            [(2., 6., 0., NIGHT, 50.), (22., 48., -24., NIGHT, 94.)],
            [(2., 6., 0., INK, 8.), (22., 44., -24., INK, 25.)];
        shadow_head:
            [(12., 26., -24., NIGHT, 92.)],
            [(12., 26., -24., INK, 22.)];
        shadow_control:
            [(1., 2., 0., NIGHT, 45.), (6., 16., -12., NIGHT, 65.)],
            [(1., 2., 0., INK, 12.), (6., 16., -12., INK, 30.)];
        shadow_thumb:
            [(1., 2., 0., NIGHT, 50.)],
            [(1., 2., 0., INK, 28.)];
        shadow_soft:
            [(2., 8., 0., NIGHT, 50.), (16., 40., -18., NIGHT, 84.)],
            [(2., 8., 0., INK, 8.), (16., 40., -20., INK, 22.)];
        shadow_dialog:
            [(8., 24., 0., NIGHT, 55.), (32., 80., -28., NIGHT, 94.)],
            [(8., 24., 0., INK, 10.), (32., 80., -28., INK, 28.)];
        toast_shadow:
            [(10., 28., 0., NIGHT, 72.), (0., 0., 1., SOFT, 14.)],
            [(8., 24., 0., INK, 28.), (2., 6., 0., INK, 18.)];
    }
}

impl Global for Tokens {}

pub fn inset_ring(color: Hsla) -> Shadow {
    vec![BoxShadow {
        color,
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(1.5),
        inset: true,
    }]
}

impl Tokens {
    /// The 1.5px ring a field draws inside its own edge, where a scrolling
    /// parent cannot clip it.
    pub fn field_ring(&self) -> Shadow {
        inset_ring(self.focus)
    }

    /// The 2px focus ring, 2px away from the control. Later layers paint on top.
    pub fn focus_ring(&self) -> Shadow {
        [(4., self.focus), (2., self.bg)]
            .into_iter()
            .map(|(spread, color)| BoxShadow {
                color,
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(spread),
                inset: false,
            })
            .collect()
    }
}

pub fn tokens(cx: &App) -> &Tokens {
    cx.global::<Tokens>()
}

pub fn is_light(cx: &App) -> bool {
    !Theme::global(cx).mode.is_dark()
}

pub fn ui_font(cx: &App) -> Font {
    gpui::font(match cx.global::<Locale>() {
        Locale::En => "Inter",
        Locale::Ar => "DustBunny Arabic",
    })
}

pub fn set_theme(setting: ThemeSetting, cx: &mut App) {
    cx.set_window_appearance(match setting {
        ThemeSetting::System => None,
        ThemeSetting::Dark => Some(WindowAppearance::Dark),
        ThemeSetting::Light => Some(WindowAppearance::Light),
    });
    let dark = match setting {
        ThemeSetting::System => matches!(
            cx.window_appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
        ThemeSetting::Dark => true,
        ThemeSetting::Light => false,
    };
    let (tokens, mode) = if dark {
        (Tokens::dark(), ThemeMode::Dark)
    } else {
        (Tokens::light(), ThemeMode::Light)
    };
    let family = ui_font(cx).family;
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        theme.font_family = family;
        theme.font_size = FS_BODY;
        theme.radius = RADIUS_MD;
        theme.radius_lg = RADIUS_LG;
        theme.window_radius = RADIUS_MD;
        theme.window_border = tokens.border_strong;
        theme.background = tokens.bg;
        theme.foreground = tokens.text;
        theme.border = tokens.border;
        theme.muted = tokens.surface_sunken;
        theme.muted_foreground = tokens.muted;
        theme.accent = tokens.row_hover;
        theme.accent_foreground = tokens.text;
        theme.popover = tokens.surface_raised;
        theme.popover_foreground = tokens.text;
        theme.primary = tokens.primary_fill;
        theme.primary_hover = tokens.primary_fill_hover;
        theme.primary_foreground = tokens.primary_ink;
        theme.secondary = tokens.control_bg;
        theme.secondary_hover = tokens.control_bg_hover;
        theme.secondary_foreground = tokens.text;
        theme.danger = tokens.negative;
        theme.danger_hover = tokens.negative_strong;
        theme.danger_foreground = tokens.negative_ink;
        theme.ring = tokens.focus;
        theme.caret = tokens.text;
        theme.selection = tokens.accent;
        theme.overlay = tokens.scrim;
        theme.scrollbar = gpui::transparent_black();
        theme.scrollbar_thumb = tokens.border_strong;
        theme.scrollbar_thumb_hover = tokens.muted;
    });
    cx.set_global(tokens);
    cx.refresh_windows();
}

/// WCAG relative-luminance contrast between two opaque colours.
#[cfg(test)]
pub(crate) fn contrast(a: Hsla, b: Hsla) -> f32 {
    fn luminance(color: Hsla) -> f32 {
        let gpui::Rgba { r, g, b, .. } = color.into();
        let [r, g, b] = [r, g, b].map(|channel| {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_and_marks_keep_their_contrast_in_both_themes() {
        for t in [Tokens::dark(), Tokens::light()] {
            let status = [t.positive, t.negative, t.warning, t.info];
            let floors: [(f32, &[Hsla], &[Hsla]); 8] = [
                (7., &[t.text], &[t.bg, t.surface, t.surface_hover]),
                (7., &[t.text_soft], &[t.bg]),
                (
                    4.5,
                    &[t.text, t.text_soft, t.muted],
                    &[t.bg, t.surface, t.surface_raised],
                ),
                (4.5, &[t.accent_text], &[t.bg, t.surface]),
                (4.5, &status, &[t.surface, t.surface_raised]),
                (4.5, &[t.negative_ink], &[t.negative, t.negative_strong]),
                (
                    3.,
                    &[t.muted],
                    &[t.active, t.surface_sunken, t.surface_hover],
                ),
                (
                    3.,
                    &[t.warning_mark],
                    &[t.surface_sunken, t.surface, t.surface_raised],
                ),
            ];
            for (floor, inks, grounds) in floors {
                for ink in inks {
                    for ground in grounds {
                        let ratio = contrast(*ink, *ground);
                        assert!(ratio >= floor, "{ink:?} on {ground:?}: {ratio}");
                    }
                }
            }
            assert!(contrast(t.accent_ink, t.accent) >= 4.5);
            assert!(contrast(t.accent, t.bg) >= 3.);
            assert!(contrast(t.focus, t.bg) >= 3.);
        }
    }

    /// Fails if the patched `gpui_platform_apple` is no longer in use.
    #[cfg(target_os = "macos")]
    #[test]
    fn arabic_marks_sit_above_their_letters() {
        use gpui::{FontRun, PlatformTextSystem as _};

        let fonts = gpui_platform_apple::AppleTextSystem::new();
        let regular = include_bytes!("../assets/fonts/DustBunnyArabic-Regular.ttf");
        fonts.add_fonts(vec![regular.as_slice().into()]).unwrap();
        let font_id = fonts.font_id(&gpui::font("DustBunny Arabic")).unwrap();
        let text = "معط\u{651}ل";
        let len = text.len();
        let line = fonts.layout_line(text, gpui::px(40.), &[FontRun { len, font_id }]);
        let glyphs = line.runs.iter().flat_map(|run| run.glyphs.iter());
        let highest = glyphs.map(|glyph| f32::from(glyph.position.y));
        assert!(highest.fold(0., f32::min) < -1.);
    }
}
