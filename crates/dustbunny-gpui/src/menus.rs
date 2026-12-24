use crate::i18n::t;
use crate::router::Route;
use crate::store::store;
use gpui::{Action, App, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType, actions};
use gpui_component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};

actions!(
    dustbunny,
    [
        About,
        Hide,
        HideOthers,
        ShowAll,
        Quit,
        CloseWindow,
        Minimize,
        Zoom,
        BringAllToFront,
        ToggleRail,
        OpenSettings,
        OpenUpdates,
        OpenHelp,
        OpenShortcuts,
        OpenSearch,
        NewScan,
        OpenFolder,
        OpenRemoteScan,
        QuickLook,
        Reveal,
        CopyPath,
        MoveToTrash,
        ShowSunburst,
        ShowTreemap,
        ToggleLive,
    ]
);

#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = dustbunny, no_json)]
pub struct Navigate(pub Route);

/// Opens a recorded scan from the File menu.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = dustbunny, no_json)]
pub struct OpenRecent(pub String);

/// What the open scan adds to the View menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanMenu {
    pub chart: bool,
    pub live: bool,
}

const RECENT: usize = 5;

const NOT_TYPING: Option<&str> = Some("!Input");

#[cfg(target_os = "macos")]
macro_rules! primary {
    ($key:literal) => {
        concat!("cmd-", $key)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! primary {
    ($key:literal) => {
        concat!("ctrl-", $key)
    };
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(primary!(","), OpenSettings, None),
        KeyBinding::new(primary!("/"), OpenShortcuts, None),
        KeyBinding::new(primary!("k"), OpenSearch, NOT_TYPING),
        KeyBinding::new(primary!("n"), NewScan, NOT_TYPING),
        KeyBinding::new(primary!("o"), OpenFolder, NOT_TYPING),
        KeyBinding::new("f1", OpenHelp, NOT_TYPING),
        KeyBinding::new("?", OpenShortcuts, NOT_TYPING),
    ]);
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("shift-cmd-r", Reveal, NOT_TYPING),
        KeyBinding::new("cmd-backspace", MoveToTrash, NOT_TYPING),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]);
}

/// The recorded places on this computer that the File menu can reopen.
fn recent(cx: &App) -> Vec<(String, String)> {
    let shared = &store(cx).read(cx).shared;
    let history = shared.history.data.iter().flat_map(|list| list.iter());
    history
        .filter(|entry| !entry.meta.origin.is_remote())
        .take(RECENT)
        .map(|entry| {
            let roots: Vec<_> = entry
                .meta
                .roots
                .iter()
                .map(|root| root.display_path.as_str())
                .collect();
            (entry.meta.id.clone(), roots.join(", "))
        })
        .collect()
}

/// Rebuilds the menu bar when what it lists changes.
pub fn follow(cx: &mut App) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let mut shown = (recent(cx), store(cx).read(cx).shared.scan_menu);
    cx.observe(&store(cx), move |store, cx| {
        let now = (recent(cx), store.read(cx).shared.scan_menu);
        if now != shown {
            shown = now;
            install(cx);
        }
    })
    .detach();
    install(cx);
}

pub fn install(cx: &mut App) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let ScanMenu { chart, live } = store(cx).read(cx).shared.scan_menu;
    let recent = recent(cx);
    let menus = {
        let item = |key: &str, action: &dyn Action| MenuItem::Action {
            name: t(cx, key),
            action: action.boxed_clone(),
            os_action: None,
            checked: false,
            disabled: false,
        };
        let edit = |key: &str, action: &dyn Action, os_action| MenuItem::Action {
            name: t(cx, key),
            action: action.boxed_clone(),
            os_action: Some(os_action),
            checked: false,
            disabled: false,
        };
        let separator = MenuItem::separator;
        vec![
            Menu::new(t(cx, "app.name")).items([
                item("menu.about", &About),
                separator(),
                item("menu.settings", &OpenSettings),
                separator(),
                MenuItem::os_submenu(t(cx, "menu.services"), SystemMenuType::Services),
                separator(),
                item("menu.hide", &Hide),
                item("menu.hideOthers", &HideOthers),
                item("menu.showAll", &ShowAll),
                separator(),
                item("menu.quit", &Quit),
            ]),
            Menu::new(t(cx, "menu.file")).items(
                [
                    item("menu.newScan", &NewScan),
                    item("menu.openFolder", &OpenFolder),
                ]
                .into_iter()
                .chain((!recent.is_empty()).then(|| {
                    MenuItem::submenu(Menu::new(t(cx, "menu.openRecent")).items(
                        recent.into_iter().map(|(id, label)| MenuItem::Action {
                            name: label.into(),
                            action: Box::new(OpenRecent(id)),
                            os_action: None,
                            checked: false,
                            disabled: false,
                        }),
                    ))
                }))
                .chain([
                    separator(),
                    item("menu.quickLook", &QuickLook),
                    item("menu.reveal", &Reveal),
                    item("menu.copyPath", &CopyPath),
                    item("menu.moveToTrash", &MoveToTrash),
                    separator(),
                    item("menu.close", &CloseWindow),
                ]),
            ),
            Menu::new(t(cx, "menu.edit")).items([
                edit("menu.undo", &Undo, OsAction::Undo),
                edit("menu.redo", &Redo, OsAction::Redo),
                separator(),
                edit("menu.cut", &Cut, OsAction::Cut),
                edit("menu.copy", &Copy, OsAction::Copy),
                edit("menu.paste", &Paste, OsAction::Paste),
                edit("menu.selectAll", &SelectAll, OsAction::SelectAll),
            ]),
            Menu::new(t(cx, "menu.view")).items(
                chart
                    .then(|| {
                        [
                            item("chart.sunburst", &ShowSunburst),
                            item("chart.treemap", &ShowTreemap),
                        ]
                    })
                    .into_iter()
                    .flatten()
                    .chain(live.then(|| item("scan.liveUpdates", &ToggleLive)))
                    .chain((chart || live).then(separator))
                    .chain(Route::ALL.map(|route| item(route.nav_key(), &Navigate(route))))
                    .chain([
                        separator(),
                        item("common.search", &OpenSearch),
                        item("menu.keyboardShortcuts", &OpenShortcuts),
                    ]),
            ),
            Menu::new(t(cx, "menu.window")).items([
                item("menu.minimize", &Minimize),
                item("menu.zoom", &Zoom),
                separator(),
                item("menu.bringAllToFront", &BringAllToFront),
            ]),
            Menu::new(t(cx, "menu.help")).items([item("menu.appHelp", &OpenHelp)]),
        ]
    };
    cx.set_menus(menus);
}
