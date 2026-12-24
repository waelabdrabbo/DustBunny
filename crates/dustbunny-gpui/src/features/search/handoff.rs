//! What a search result or a command asks of the main window.

use crate::charts::lenses::Lens;
use crate::features::scan::explorer::{ChartPrefs, View};
use crate::features::settings::{self, Section};
use crate::menus::{Navigate, OpenFolder};
use crate::router::Route;
use crate::state::UiState;
use crate::store::{Go, go, store};
use crate::theme::{is_light, set_theme};
use dustbunny_core::settings::Theme;
use dustbunny_core::tree::NodeId;
use gpui::{App, Window};

#[derive(Clone)]
pub enum Handoff {
    Page(Route),
    Folder { scan: String, node: NodeId },
    ChooseFolder,
    Chart(View),
    Lens(Lens),
    ToggleTheme,
    Settings(Section),
}

impl Handoff {
    pub fn run(self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Page(route) => window.dispatch_action(Box::new(Navigate(route)), cx),
            Self::Folder { scan, node } => go(Go::Folder { id: scan, node }, cx),
            Self::ChooseFolder => window.dispatch_action(Box::new(OpenFolder), cx),
            Self::Chart(view) => ChartPrefs::show(view, cx),
            Self::Lens(lens) => {
                UiState::change(cx, |state| state.lens = lens);
                ChartPrefs::redraw(cx);
            }
            Self::ToggleTheme => {
                let theme = if is_light(cx) {
                    Theme::Dark
                } else {
                    Theme::Light
                };
                store(cx).update(cx, |store, cx| {
                    store
                        .change_settings(move |settings| settings.theme = theme, cx)
                        .detach();
                });
                cx.defer(move |cx| set_theme(theme, cx));
            }
            Self::Settings(section) => settings::open(section, window, cx),
        }
    }
}

pub struct Command {
    pub key: &'static str,
    pub keywords: &'static str,
    pub icon: &'static str,
    pub handoff: Handoff,
}

const fn command(
    key: &'static str,
    keywords: &'static str,
    icon: &'static str,
    handoff: Handoff,
) -> Command {
    Command {
        key,
        keywords,
        icon,
        handoff,
    }
}

pub static COMMANDS: [Command; 12] = [
    command(
        "common.chooseFolder",
        "scan folder open browse",
        "folder-bold",
        Handoff::ChooseFolder,
    ),
    command(
        "nav.status",
        "status cpu processor memory battery temperature fan network",
        "pulse-bold",
        Handoff::Page(Route::Status),
    ),
    command(
        "nav.cleanup",
        "cleanup clean junk cache reclaim",
        "broom-bold",
        Handoff::Page(Route::Cleanup),
    ),
    command(
        "nav.apps",
        "applications apps uninstall reset bundles",
        "package-bold",
        Handoff::Page(Route::Apps),
    ),
    command(
        "nav.debloat",
        "debloat tweaks optimize system",
        "sliders-horizontal-bold",
        Handoff::Page(Route::Debloat),
    ),
    command(
        "search.cmdSunburst",
        "sunburst ring chart view",
        "chart-pie-slice-bold",
        Handoff::Chart(View::Sunburst),
    ),
    command(
        "search.cmdTreemap",
        "treemap grid chart view",
        "squares-four-bold",
        Handoff::Chart(View::Treemap),
    ),
    command(
        "search.cmdLensAge",
        "age dust old stale heatmap lens",
        "sparkle-bold",
        Handoff::Lens(Lens::Age),
    ),
    command(
        "search.cmdLensType",
        "type file extension lens color",
        "sparkle-bold",
        Handoff::Lens(Lens::Type),
    ),
    command(
        "search.cmdLensReclaimable",
        "reclaimable cleanup junk lens",
        "sparkle-bold",
        Handoff::Lens(Lens::Reclaimable),
    ),
    command(
        "search.cmdToggleTheme",
        "theme dark light appearance",
        "circle-half-bold",
        Handoff::ToggleTheme,
    ),
    command(
        "nav.settings",
        "settings preferences options",
        "gear-six-bold",
        Handoff::Settings(Section::General),
    ),
];
