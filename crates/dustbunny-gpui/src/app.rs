use crate::components::{ConfirmRequest, close_overlay, confirm};
use crate::features::connections::RemoteScanDialog;
use crate::features::help;
use crate::features::search::{self, Start, panel};
use crate::features::settings::{self, Section};
use crate::features::status::{panel as overview, recent};
use crate::i18n::t;
use crate::menus::{self, *};
use crate::router::Route;
use crate::services::open::open_trash;
use crate::services::single_instance::Instance;
use crate::services::state::{AppState, StartupLaunch};
use crate::services::tray::{self, TrayAction};
use crate::services::{self, Event, Services, autostart, hotkey, index, trash_watch, volumes};
use crate::shell::Shell;
use crate::state::{Geometry, UiState};
use crate::store::{Go, Store, store};
use crate::{assets, chrome, i18n, theme};
use dustbunny_core::settings::{ChartKind, Settings};
use dustbunny_core::store::DataPaths;
use dustbunny_core::system_status::ProcessEntry;
use gpui::{AnyWindowHandle, App, AppContext as _, Entity, Global, Window, WindowOptions};
use gpui_component::Root;
use std::path::{Path, PathBuf};

/// How this launch began.
#[derive(Default)]
pub struct Launch {
    /// Where the command line asked to start, in place of the last page used.
    pub route: Option<Route>,
    /// Only the search panel was asked for, so the window stays hidden.
    pub panel: bool,
    pub instance: Option<Instance>,
}

/// The app's one full window. On Windows and Linux closing it ends the window,
/// and it is opened again when the tray asks for it.
struct Main {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
}

impl Global for Main {}

type Then = Box<dyn FnOnce(&mut Window, &mut App)>;

/// Prepares the app and opens the main window.
/// Opens scans as a treemap for settings that still hold the old default. Only
/// once, so a sunburst chosen later stays.
fn adopt_treemap(settings: &mut Settings, paths: &DataPaths, cx: &mut App) {
    if UiState::read(cx).treemap_adopted {
        return;
    }
    UiState::change(cx, |state| state.treemap_adopted = true);
    if settings.chart == ChartKind::Sunburst {
        settings.chart = ChartKind::Treemap;
        if let Err(err) = settings.save(&paths.settings_file) {
            tracing::warn!(?err, "cannot save the opening view");
        }
    }
}

pub fn start(paths: DataPaths, launch: Launch, cx: &mut App) {
    let mut settings = Settings::load_or_default(&paths.settings_file);
    gpui_component::init(cx);
    assets::load_fonts(cx);
    i18n::set_locale(settings.locale.as_deref(), cx);
    theme::set_theme(settings.theme, cx);
    menus::bind_keys(cx);
    UiState::install(&paths.root, cx);
    adopt_treemap(&mut settings, &paths, cx);
    let state = match AppState::open(paths.root.clone()) {
        Ok(state) => state,
        Err(err) => {
            eprintln!("cannot open DustBunny data: {err}");
            return cx.quit();
        }
    };
    let (sender, events) = futures_channel::mpsc::unbounded();
    let services = Services::new(state, sender);
    let store = Store::install(services.clone(), events, cx);
    menus::follow(cx);
    let quitting = services.clone();
    cx.on_app_quit(move |_| {
        services::mark_quitting();
        quitting.stop_all_live();
        index::shutdown(&quitting);
        std::future::ready(())
    })
    .detach();
    cx.subscribe(&store, |_, event: &Event, cx| heard(event, cx))
        .detach();
    handle_actions(cx);
    // Tests fill the store themselves instead of probing the machine.
    if !cfg!(test) {
        start_jobs(services, settings.clone(), launch.instance, cx);
        store.update(cx, |store, cx| {
            store.prefetch(cx);
            store.check_update_daily(cx);
        });
        recent::warm(cx);
    }
    if launch.panel {
        panel::show(cx);
    }
    let route = launch.route;
    open_main_window(
        paths.root,
        route,
        !launch.panel,
        Box::new(run_command_line),
        cx,
    );
}

/// Starts what runs beside the window for as long as the app does.
fn start_jobs(app: Services, settings: Settings, instance: Option<Instance>, cx: &mut App) {
    volumes::start(app.clone());
    index::start_on_launch(app.clone());
    trash_watch::start(app.clone());
    if let Some(instance) = instance
        && let Err(err) = instance.listen(app.clone())
    {
        tracing::warn!(?err, "cannot listen for later launches");
    }
    if settings.global_search_shortcut.is_some() {
        hotkey::apply_shortcut(&app, settings.global_search_shortcut);
    }
    cx.background_spawn(async move {
        tray::sync(&app);
        if let Err(err) = autostart::apply(settings.launch_at_login) {
            tracing::warn!(?err, "cannot apply launch at login");
        }
    })
    .detach();
}

/// Brings back the window that closing hid.
pub fn show_main(cx: &mut App) {
    cx.activate(true);
    on_main(cx, |window, _| window.activate_window());
}

/// Runs in the main window once whatever is running now has let go of it,
/// opening the window again first if it was closed.
pub fn on_main(cx: &mut App, run: impl FnOnce(&mut Window, &mut App) + 'static) {
    cx.defer(move |cx| {
        let Some(window) = cx.try_global::<Main>().map(|main| main.window) else {
            return;
        };
        if cx.windows().contains(&window) {
            let _ = window.update(cx, |_, window, cx| run(window, cx));
        } else {
            let root = store(cx).read(cx).services().store.paths.root.clone();
            open_main_window(root, None, true, Box::new(run), cx);
        }
    });
}

fn open_main_window(root: PathBuf, route: Option<Route>, show: bool, then: Then, cx: &mut App) {
    let geometry = Geometry::load(&root);
    let options = WindowOptions {
        show,
        focus: show,
        ..chrome::window_options(geometry.as_ref(), cx)
    };
    let opened = cx.open_window(options, move |window, cx| {
        let shell = cx.new(|cx| Shell::new(root, route, window, cx));
        cx.set_global(Main {
            window: window.window_handle(),
            shell: shell.clone(),
        });
        window.on_window_should_close(cx, |window, cx| {
            close_window(window, cx);
            !cfg!(target_os = "macos")
        });
        cx.new(|cx| Root::new(shell, window, cx))
    });
    cx.spawn(async move |cx| {
        let opened = opened.await;
        cx.update(|cx| match opened {
            Ok(_) => {
                if show {
                    cx.activate(true);
                }
                on_main(cx, then);
            }
            Err(err) => {
                eprintln!("cannot open the DustBunny window: {err}");
                cx.quit();
            }
        });
    })
    .detach();
}

/// Does what the command line asked for: open a recorded scan, start one, or
/// search.
fn run_command_line(window: &mut Window, cx: &mut App) {
    let startup = store(cx).read(cx).services().take_startup();
    open_scan(startup.scan, startup.path, startup.tab, cx);
    if let Some(query) = startup.search_query {
        search::open(Start::Query(query), window, cx);
    } else if startup.search {
        search::open(Start::Fresh, window, cx);
    }
}

fn open_scan(scan: Option<String>, path: Option<String>, tab: Option<String>, cx: &mut App) {
    if let Some(id) = scan {
        let tab = tab.map(Into::into);
        cx.defer(move |cx| crate::store::go(Go::Scan { id, tab }, cx));
    } else if let Some(path) = path {
        store(cx).update(cx, |store, cx| store.scan(vec![path], cx));
    }
}

/// The folder a later launch named. A file manager's script runs in the
/// folder it was opened on, so the path counts from the caller's own.
fn launched_folder(path: &str, cwd: &Path) -> Option<String> {
    let folder = cwd.join(path);
    folder.is_dir().then(|| folder.display().to_string())
}

fn launched(args: &[String], cwd: PathBuf, cx: &mut App) {
    if args.iter().any(|arg| arg == hotkey::PANEL_FLAG) {
        return panel::toggle(cx);
    }
    show_main(cx);
    let startup = StartupLaunch::from_args(args.iter().map(Into::into));
    on_main(cx, move |_, cx| {
        let path = startup.path.and_then(|path| launched_folder(&path, &cwd));
        open_scan(startup.scan, path, startup.tab, cx);
    });
}

fn heard(event: &Event, cx: &mut App) {
    match event {
        Event::Tray(content) => tray::apply(&crate::store::services(cx), content.as_ref()),
        Event::TrayAction(action) => chosen_in_tray(*action, cx),
        Event::TrayClick { pressed } => overview::clicked(*pressed, cx),
        Event::ToggleQuickSearch => panel::toggle(cx),
        Event::Launched { args, cwd } => launched(args, cwd.clone(), cx),
        _ => {}
    }
}

fn chosen_in_tray(action: TrayAction, cx: &mut App) {
    match action {
        TrayAction::Overview => overview::show(cx),
        TrayAction::Open => show_main(cx),
        TrayAction::ScanHome => {
            show_main(cx);
            on_main(cx, |_, cx| {
                store(cx).update(cx, |store, cx| {
                    if let Some(home) = store.shared.home_dir.clone() {
                        store.scan(vec![home], cx);
                    }
                });
            });
        }
        TrayAction::Cleanup => open_page(Route::Cleanup, cx),
        TrayAction::Search => panel::show(cx),
        TrayAction::Trash => cx
            .background_spawn(async {
                if let Err(err) = open_trash() {
                    tracing::warn!(?err, "cannot open the Trash from the tray");
                }
            })
            .detach(),
        TrayAction::Quit => quit(cx),
    }
}

/// Brings the main window forward on a page.
pub fn open_page(route: Route, cx: &mut App) {
    show_main(cx);
    on_main(cx, move |window, cx| navigate(route, window, cx));
}

/// Shows an app's processes in the main window, over the System status page.
pub fn open_process(entry: ProcessEntry, cx: &mut App) {
    show_main(cx);
    on_main(cx, move |window, cx| {
        navigate(Route::Status, window, cx);
        let shell = cx.global::<Main>().shell.clone();
        shell.update(cx, |shell, cx| shell.show_process(entry, window, cx));
    });
}

/// Goes to a page. Settings and Help belong to the page they opened on.
fn navigate(route: Route, window: &mut Window, cx: &mut App) {
    close_overlay(window, cx);
    let shell = cx.global::<Main>().shell.clone();
    shell.update(cx, |shell, cx| shell.navigate(route, cx));
}

fn quit(cx: &mut App) {
    if !store(cx).read(cx).is_removing() {
        return cx.quit();
    }
    show_main(cx);
    on_main(cx, |window, cx| {
        let answer = confirm(
            ConfirmRequest {
                title: t(cx, "app.quitBusyTitle"),
                message: t(cx, "app.quitBusyBody"),
                ok_label: t(cx, "app.quitAnyway"),
                danger: true,
            },
            window,
            cx,
        );
        cx.spawn(async move |cx| {
            if answer.await {
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}

fn close_window(window: &mut Window, cx: &mut App) {
    cx.global::<Main>().shell.read(cx).save_geometry();
    #[cfg(target_os = "macos")]
    chrome::hide_window(window);
    #[cfg(not(target_os = "macos"))]
    {
        // With the tray on, the app outlives its window.
        cx.set_quit_mode(if crate::store::settings(cx).tray_enabled {
            gpui::QuitMode::Explicit
        } else {
            gpui::QuitMode::Default
        });
        window.remove_window();
    }
}

/// Opens a recorded scan, or measures the place again when only its record is
/// left.
fn open_recent(id: &str, cx: &mut App) {
    let history = store(cx).read(cx).shared.history.data.clone();
    let mut entries = history.iter().flat_map(|list| list.iter());
    let Some(entry) = entries.find(|entry| entry.meta.id == id) else {
        return;
    };
    if entry.available {
        let id = id.to_owned();
        return crate::store::go(Go::Scan { id, tab: None }, cx);
    }
    let roots = entry.meta.roots.iter();
    let roots = roots.map(|root| root.display_path.clone()).collect();
    store(cx).update(cx, |store, cx| store.rescan(roots, &entry.meta.options, cx));
}

fn handle_actions(cx: &mut App) {
    cx.on_action(|Navigate(route): &Navigate, cx| {
        let route = *route;
        on_main(cx, move |window, cx| navigate(route, window, cx));
    });
    cx.on_action(|_: &ToggleRail, cx| {
        let shell = cx.global::<Main>().shell.clone();
        shell.update(cx, |shell, cx| shell.toggle_rail(cx));
    });
    cx.on_action(|_: &CloseWindow, cx| on_main(cx, close_window));
    cx.on_action(|_: &Minimize, cx| on_main(cx, |window, _| window.minimize_window()));
    cx.on_action(|_: &Zoom, cx| on_main(cx, |window, _| window.zoom_window()));
    cx.on_action(|_: &Quit, cx| quit(cx));
    cx.on_action(|_: &OpenRemoteScan, cx| on_main(cx, RemoteScanDialog::open));
    cx.on_action(|_: &OpenSettings, cx| {
        on_main(cx, |window, cx| {
            settings::open(Section::General, window, cx)
        });
    });
    cx.on_action(|_: &OpenUpdates, cx| {
        on_main(cx, |window, cx| settings::open(Section::About, window, cx));
    });
    cx.on_action(|_: &OpenHelp, cx| on_main(cx, help::open));
    cx.on_action(|_: &OpenShortcuts, cx| on_main(cx, help::open_shortcuts));
    cx.on_action(|_: &OpenSearch, cx| {
        on_main(cx, |window, cx| search::open(Start::Fresh, window, cx));
    });
    cx.on_action(|OpenRecent(id): &OpenRecent, cx| open_recent(id, cx));
    let choose = |title: &'static str, cx: &mut App| {
        store(cx).update(cx, |store, cx| store.choose(title, cx));
    };
    cx.on_action(move |_: &NewScan, cx| choose("common.chooseFolder", cx));
    cx.on_action(move |_: &OpenFolder, cx| choose("menu.openFolder", cx));
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    #[cfg(target_os = "macos")]
    {
        use objc2::MainThreadMarker;
        use objc2_app_kit::NSApplication;

        cx.on_action(|_: &About, _| {
            if let Some(mtm) = MainThreadMarker::new() {
                NSApplication::sharedApplication(mtm).orderFrontStandardAboutPanel(None);
            }
        });
        cx.on_action(|_: &BringAllToFront, _| {
            if let Some(mtm) = MainThreadMarker::new() {
                NSApplication::sharedApplication(mtm).arrangeInFront(None);
            }
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gpui::{
        KeyUpEvent, Keystroke, Modifiers, MouseButton, ScrollDelta, ScrollEvent, TestAppContext,
        TouchPhase, VisualTestContext, point, px, size,
    };

    pub(crate) fn launch(name: &str, settings: Settings, cx: &mut TestAppContext) -> DataPaths {
        let dir =
            std::env::temp_dir().join(format!("dustbunny-gpui-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = DataPaths::resolve(Some(dir));
        paths.ensure().unwrap();
        settings.save(&paths.settings_file).unwrap();
        cx.update(|cx| start(paths.clone(), Launch::default(), cx));
        cx.run_until_parked();
        paths
    }

    fn click(selector: &'static str, cx: &mut VisualTestContext) {
        let at = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn the_rail_navigates_and_the_route_and_width_persist(cx: &mut TestAppContext) {
        let paths = launch("rail", Settings::default(), cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        let window = cx.windows()[0];
        let mut cx = VisualTestContext::from_window(window, cx);
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("rail").unwrap().size.width, px(212.));

        click("nav.apps", &mut cx);
        assert_eq!(UiState::load(&paths.root).last_route, Route::Apps);

        click("rail-toggle", &mut cx);
        assert_eq!(cx.debug_bounds("rail").unwrap().size.width, px(64.));
        assert!(UiState::load(&paths.root).rail_collapsed);

        click("nav.status", &mut cx);
        assert_eq!(UiState::load(&paths.root).last_route, Route::Status);
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    #[gpui::test]
    fn the_tray_icon_toggles_an_overview_that_leads_to_the_page(cx: &mut TestAppContext) {
        let paths = launch("overview", Settings::default(), cx);
        cx.executor().allow_parking();
        let press = |pressed, cx: &mut TestAppContext| {
            cx.update(|cx| overview::clicked(pressed, cx));
            cx.run_until_parked();
            cx.windows().len()
        };
        assert_eq!(press(true, cx), 1);
        assert_eq!(press(false, cx), 2);
        assert_eq!(press(true, cx), 1);
        assert_eq!(press(false, cx), 1);

        std::thread::sleep(std::time::Duration::from_millis(350));
        assert_eq!(press(false, cx), 2);
        let main = cx.windows()[0];
        let panel = cx.windows()[1];
        let mut panel = VisualTestContext::from_window(panel, cx);
        wait(&mut panel, |cx| cx.debug_bounds("overview-open").is_some());
        click("overview-open", &mut panel);
        assert_eq!(cx.windows(), [main]);
        assert_eq!(UiState::load(&paths.root).last_route, Route::Status);

        std::thread::sleep(std::time::Duration::from_millis(350));
        for _ in 0..2 {
            assert_eq!(press(false, cx), 2);
            let mut panel = VisualTestContext::from_window(cx.windows()[1], cx);
            wait(&mut panel, |cx| cx.debug_bounds("overview-app-0").is_some());
            // The test window does not follow its own resizes.
            panel.simulate_resize(size(px(360.), px(1000.)));
            click("overview-app-0", &mut panel);
            assert_eq!(cx.windows(), [main]);
            let mut main = VisualTestContext::from_window(main, cx);
            wait(&mut main, |cx| cx.debug_bounds("dialog-frame").is_some());
            std::thread::sleep(std::time::Duration::from_millis(350));
        }
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    /// The test window panics when the title bar asks it to move.
    #[gpui::test]
    fn a_press_on_the_collapsed_rail_toggle_never_reaches_the_title_bar(cx: &mut TestAppContext) {
        let paths = launch("rail-press", Settings::default(), cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        let window = cx.windows()[0];
        let mut cx = VisualTestContext::from_window(window, cx);
        cx.run_until_parked();
        click("rail-toggle", &mut cx);
        assert!(UiState::load(&paths.root).rail_collapsed);

        let at = cx.debug_bounds("rail-toggle").unwrap().center();
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(
            at + point(px(4.), px(0.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        assert!(!UiState::load(&paths.root).rail_collapsed);

        cx.update(|window, cx| {
            window.blur(cx);
            window.focus_next(cx);
        });
        cx.simulate_keystrokes("enter");
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse("enter").unwrap(),
        });
        cx.run_until_parked();
        assert!(UiState::load(&paths.root).rail_collapsed);
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    #[gpui::test]
    fn settings_scroll_and_stretch_past_the_top_only_on_macos(cx: &mut TestAppContext) {
        let paths = launch("bounce", Settings::default(), cx);
        let window = cx.windows()[0];
        let mut cx = VisualTestContext::from_window(window, cx);
        cx.simulate_resize(size(px(900.), px(420.)));
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            settings::open(Section::General, window, cx);
        });
        cx.run_until_parked();
        let rest = cx.debug_bounds("theme-0").unwrap();
        let swipe = |delta: f32, touch_phase, cx: &mut VisualTestContext| {
            cx.simulate_event(ScrollEvent {
                position: rest.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
                touch_phase,
                ..ScrollEvent::default()
            });
            cx.debug_bounds("theme-0").unwrap().top() - rest.top()
        };

        swipe(0., TouchPhase::Started, &mut cx);
        assert_eq!(swipe(200., TouchPhase::Moved, &mut cx), px(0.));
        assert_eq!(swipe(-20., TouchPhase::Moved, &mut cx), px(-20.));
        assert_eq!(swipe(20., TouchPhase::Moved, &mut cx), px(0.));

        cx.update(|_, cx| cx.set_reduce_motion(false));
        swipe(0., TouchPhase::Started, &mut cx);
        let stretch = swipe(200., TouchPhase::Moved, &mut cx);
        assert_eq!(stretch > px(0.), cfg!(target_os = "macos"));
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    #[gpui::test]
    fn arabic_puts_the_rail_on_the_right(cx: &mut TestAppContext) {
        let settings = Settings {
            locale: Some("ar".to_owned()),
            ..Settings::default()
        };
        let paths = launch("rtl", settings, cx);
        let window = cx.windows()[0];
        let mut cx = VisualTestContext::from_window(window, cx);
        cx.run_until_parked();
        let width = cx.update(|window, _| window.viewport_size().width);
        assert_eq!(cx.debug_bounds("rail").unwrap().right(), width);
        assert!(cx.debug_bounds("rail-toggle").unwrap().left() > width / 2.);
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    #[gpui::test]
    fn tab_and_enter_open_a_page_from_the_keyboard(cx: &mut TestAppContext) {
        let paths = launch("keys", Settings::default(), cx);
        let window = cx.windows()[0];
        let mut cx = VisualTestContext::from_window(window, cx);
        cx.run_until_parked();
        cx.simulate_keystrokes("tab tab tab tab enter");
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse("enter").unwrap(),
        });
        cx.run_until_parked();
        assert_eq!(UiState::load(&paths.root).last_route, Route::Status);
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    /// Lets the real threads behind a scan report, until `done` holds.
    fn wait(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
        for _ in 0..500 {
            cx.run_until_parked();
            if done(cx) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(100));
        }
        panic!("nothing happened in ten seconds");
    }

    #[gpui::test]
    fn a_reviewed_cleanup_removes_only_what_was_selected(cx: &mut TestAppContext) {
        use crate::store::{Go, go};
        use dustbunny_core::settings::DeleteMode;

        // The system's temporary folder is protected from cleanup on Windows.
        let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        let root = target.join(format!("gpui-cleanup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let junk = root.join("project/node_modules");
        let kept = root.join("project/notes.txt");
        std::fs::create_dir_all(&junk).unwrap();
        std::fs::write(root.join("project/package.json"), "{}").unwrap();
        std::fs::write(junk.join("bundle.js"), vec![1; 3_000_000]).unwrap();
        std::fs::write(&kept, "keep").unwrap();
        let settings = Settings {
            delete_mode: DeleteMode::Permanent,
            ..Settings::default()
        };
        let paths = launch("cleanup", settings, cx);
        cx.executor().allow_parking();
        cx.update(|cx| cx.set_reduce_motion(true));
        let window = cx.windows()[0];
        let mut cx = VisualTestContext::from_window(window, cx);
        let services = cx.update(|_, cx| crate::store::services(cx));
        let request = crate::services::scan::StartScanRequest {
            roots: vec![root.display().to_string()],
            ..Default::default()
        };
        let scan = crate::services::scan::scan_start(&services, request).unwrap();
        wait(&mut cx, |_| {
            let summary = crate::services::scan::scan_get(&services, &scan.id).unwrap();
            summary.status == dustbunny_core::scan::ScanStatus::Complete
        });
        cx.update(|_, cx| {
            go(
                Go::Scan {
                    id: scan.id,
                    tab: None,
                },
                cx,
            );
        });
        wait(&mut cx, |cx| cx.debug_bounds("side-row-0").is_some());
        for view in ["chart-type-1", "chart-type-2", "chart-type-3"] {
            click(view, &mut cx);
        }
        for pane in ["list-pane-1", "list-pane-0"] {
            click(pane, &mut cx);
        }
        wait(&mut cx, |cx| cx.debug_bounds("scan-columns").is_some());
        for tab in ["scan-tabs-1", "scan-tabs-2", "scan-tabs-3"] {
            click(tab, &mut cx);
        }
        wait(&mut cx, |cx| cx.debug_bounds("select-all").is_some());
        click("select-all", &mut cx);
        click("review", &mut cx);
        wait(&mut cx, |cx| cx.debug_bounds("review-execute").is_some());
        assert!(junk.exists());
        click("review-execute", &mut cx);
        wait(&mut cx, |cx| cx.debug_bounds("confirm-ok").is_some());
        assert!(junk.exists());
        click("confirm-ok", &mut cx);
        wait(&mut cx, |cx| cx.debug_bounds("result-done").is_some());
        assert!(!junk.exists() && kept.exists());
        std::fs::remove_dir_all(&root).unwrap();
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    #[gpui::test]
    fn an_administrator_scan_says_when_it_waits_for_permission_and_is_offered_once(
        cx: &mut TestAppContext,
    ) {
        use crate::services::Event;
        use crate::services::state::ScanView;
        use crate::store::{Go, go};
        use dustbunny_core::scan::{ScanRequest, prepare_scan, run_scan};

        let paths = launch("elevation", Settings::default(), cx);
        cx.executor().allow_parking();
        cx.update(|cx| cx.set_reduce_motion(true));
        let root = paths.root.join("files");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.bin"), vec![1; 5000]).unwrap();
        let window = cx.windows()[0];
        let mut cx = VisualTestContext::from_window(window, cx);
        let services = cx.update(|_, cx| crate::store::services(cx));
        let prepared =
            std::sync::Arc::new(prepare_scan(ScanRequest::new(vec![root.clone()])).unwrap());
        let view = std::sync::Arc::new(ScanView::active(prepared.clone()));
        let state: &crate::services::state::AppState = &services;
        state.remember(view.clone());
        let id = view.id.clone();
        let changed = || {
            services.emit(Event::ScanUpdated {
                scan_id: id.clone(),
            })
        };

        view.set_awaits_permission(true);
        let open = Go::Scan {
            id: id.clone(),
            tab: None,
        };
        cx.update(|_, cx| go(open, cx));
        wait(&mut cx, |cx| cx.debug_bounds("scan-awaits").is_some());
        assert!(cx.debug_bounds("scan-progress").is_some());
        view.set_awaits_permission(false);
        changed();
        wait(&mut cx, |cx| cx.debug_bounds("scan-awaits").is_none());

        let mut outcome = run_scan(&prepared, |_| {}).unwrap();
        outcome.coverage.counts.dirs_denied = 3;
        let finished = dustbunny_core::now_rfc3339();
        let meta = state.store.save_record(&prepared, &outcome, &finished);
        let meta = meta.unwrap();
        view.set_meta(meta.clone());
        *view.coverage.lock().unwrap() = Some(outcome.coverage);
        view.set_progress(outcome.progress);
        view.set_status(outcome.status);
        view.bump_revision();
        changed();
        wait(&mut cx, |cx| cx.debug_bounds("side-row-0").is_some());
        if cfg!(target_os = "macos") {
            assert!(cx.debug_bounds("admin-offer").is_none());
        } else {
            wait(&mut cx, |cx| cx.debug_bounds("admin-offer").is_some());
            let mut elevated = meta;
            elevated.options.privileged = true;
            view.set_meta(elevated);
            changed();
            wait(&mut cx, |cx| cx.debug_bounds("admin-offer").is_none());
            view.set_missed_elevation();
            changed();
            wait(&mut cx, |cx| cx.debug_bounds("admin-offer").is_some());
            let list = cx.debug_bounds("side-row-0").unwrap();
            let offer = cx.debug_bounds("admin-offer").unwrap();
            let tabs = cx.debug_bounds("scan-tabs-3").unwrap();
            assert!(offer.left() > tabs.right() && offer.center().y == tabs.center().y);
            click("admin-offer-close", &mut cx);
            assert!(cx.debug_bounds("admin-offer").is_none());
            assert_eq!(cx.debug_bounds("side-row-0").unwrap(), list);
            assert!(UiState::load(&paths.root).admin_offer_hidden);
        }

        let list = cx.debug_bounds("side-row-0").unwrap();
        let filter = gpui::point(list.center().x, list.top() - px(28.));
        cx.simulate_click(filter, Modifiers::default());
        cx.simulate_input("zzzz");
        wait(&mut cx, |cx| cx.debug_bounds("side-empty").is_some());
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    #[gpui::test]
    fn scans_open_as_a_treemap_until_another_view_is_chosen(cx: &mut TestAppContext) {
        let saved = Settings {
            chart: ChartKind::Sunburst,
            ..Settings::default()
        };
        let paths = launch("treemap", saved.clone(), cx);
        let chart = || Settings::load(&paths.settings_file).unwrap().chart;
        assert_eq!(chart(), ChartKind::Treemap);

        saved.save(&paths.settings_file).unwrap();
        cx.update(|cx| adopt_treemap(&mut saved.clone(), &paths, cx));
        assert_eq!(chart(), ChartKind::Sunburst);
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    /// Opens a finished scan of `files`, given by path and size.
    fn open_scan(
        name: &str,
        files: &[(&str, usize)],
        cx: &mut TestAppContext,
    ) -> (DataPaths, VisualTestContext) {
        use crate::services::state::{AppState, ScanView};
        use crate::store::{Go, go};
        use dustbunny_core::scan::{ScanRequest, prepare_scan, run_scan};

        let paths = launch(name, Settings::default(), cx);
        cx.executor().allow_parking();
        cx.update(|cx| cx.set_reduce_motion(true));
        let root = paths.root.join("files");
        for (file, size) in files {
            let file = root.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, vec![1; *size]).unwrap();
        }
        let window = cx.windows()[0];
        let mut cx = VisualTestContext::from_window(window, cx);
        let services = cx.update(|_, cx| crate::store::services(cx));
        let state: &AppState = &services;
        let prepared = std::sync::Arc::new(prepare_scan(ScanRequest::new(vec![root])).unwrap());
        let view = std::sync::Arc::new(ScanView::active(prepared.clone()));
        view.set_status(run_scan(&prepared, |_| {}).unwrap().status);
        state.remember(view.clone());
        let id = view.id.clone();
        cx.update(|_, cx| go(Go::Scan { id, tab: None }, cx));
        wait(&mut cx, |cx| cx.debug_bounds("chart-hint").is_some());
        (paths, cx)
    }

    #[gpui::test]
    fn the_chart_ignores_the_pointer_over_its_hint(cx: &mut TestAppContext) {
        let (paths, mut cx) = open_scan("chart-hint", &[("a.bin", 500_000)], cx);
        let hint = cx.debug_bounds("chart-hint").unwrap();
        let above = hint.center() - gpui::point(px(0.), px(60.));
        cx.simulate_mouse_move(above, None, Modifiers::default());
        wait(&mut cx, |cx| cx.debug_bounds("chart-tooltip").is_some());
        cx.simulate_mouse_move(hint.center(), None, Modifiers::default());
        wait(&mut cx, |cx| cx.debug_bounds("chart-tooltip").is_none());
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    #[gpui::test]
    fn one_click_on_a_deep_file_opens_its_folder_and_selects_it(cx: &mut TestAppContext) {
        let files = [("sub/a.bin", 900_000), ("sub/b.bin", 20_000)];
        let (paths, mut cx) = open_scan("chart-click", &files, cx);
        assert!(cx.debug_bounds("side-row-1").is_none());
        click("chart-stage", &mut cx);
        wait(&mut cx, |cx| cx.debug_bounds("side-selected-0").is_some());
        assert!(cx.debug_bounds("side-row-1").is_some());
        assert!(cx.debug_bounds("side-selected-1").is_none());
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    #[gpui::test]
    fn one_click_on_a_folder_s_remainder_opens_what_it_folds(cx: &mut TestAppContext) {
        let names: Vec<_> = (0..300).map(|index| format!("sub/{index}.bin")).collect();
        let files: Vec<_> = names.iter().map(|name| (name.as_str(), 5_000)).collect();
        let (paths, mut cx) = open_scan("chart-more", &files, cx);
        assert!(cx.debug_bounds("side-row-1").is_none());
        let stage = cx.debug_bounds("chart-stage").unwrap().center();
        cx.simulate_mouse_move(stage, None, Modifiers::default());
        wait(&mut cx, |cx| cx.debug_bounds("chart-tooltip").is_some());
        click("chart-stage", &mut cx);
        wait(&mut cx, |cx| cx.debug_bounds("side-row-1").is_some());
        assert!(cx.debug_bounds("chart-tooltip").is_none());
        click("step-up", &mut cx);
        wait(&mut cx, |cx| cx.debug_bounds("side-row-1").is_some());
        click("step-up", &mut cx);
        wait(&mut cx, |cx| cx.debug_bounds("side-row-1").is_none());
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    #[gpui::test]
    fn the_cleanup_page_opens_each_of_its_views(cx: &mut TestAppContext) {
        let paths = launch("cleanup-page", Settings::default(), cx);
        cx.executor().allow_parking();
        let window = cx.windows()[0];
        let mut cx = VisualTestContext::from_window(window, cx);
        click("nav.cleanup", &mut cx);
        assert!(cx.debug_bounds("start-scan").is_some());
        click("cleanup-tabs-1", &mut cx);
        wait(&mut cx, |cx| cx.debug_bounds("select-safe").is_some());
        click("cleanup-tabs-2", &mut cx);
        assert!(cx.debug_bounds("add-rule").is_some());
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    #[gpui::test]
    fn the_app_dialogs_open_from_the_keyboard_one_at_a_time(cx: &mut TestAppContext) {
        let paths = launch("dialogs", Settings::default(), cx);
        cx.executor().allow_parking();
        cx.update(|cx| cx.set_reduce_motion(true));
        let window = cx.windows()[0];
        let mut cx = VisualTestContext::from_window(window, cx);
        cx.run_until_parked();
        let secondary = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        cx.simulate_keystrokes(&format!("{secondary}-,"));
        wait(&mut cx, |cx| cx.debug_bounds("settings-tabs-0").is_some());
        for tab in [
            "settings-tabs-1",
            "settings-tabs-2",
            "settings-tabs-3",
            "settings-tabs-4",
        ] {
            click(tab, &mut cx);
        }
        cx.update(|window, cx| window.dispatch_action(Box::new(OpenHelp), cx));
        wait(&mut cx, |cx| cx.debug_bounds("help-tabs-3").is_some());
        assert!(cx.debug_bounds("settings-tabs-0").is_none());
        for tab in ["help-tabs-1", "help-tabs-2", "help-tabs-3", "help-tabs-0"] {
            click(tab, &mut cx);
        }
        cx.update(|window, cx| window.dispatch_action(Box::new(Navigate(Route::Status)), cx));
        cx.run_until_parked();
        assert!(cx.debug_bounds("help-tabs-0").is_none());
        cx.simulate_keystrokes(&format!("{secondary}-/"));
        cx.run_until_parked();
        std::fs::remove_dir_all(&paths.root).unwrap();
    }

    #[gpui::test]
    fn search_finds_a_scanned_file_and_opens_its_folder(cx: &mut TestAppContext) {
        let files = tempfile::tempdir().unwrap();
        std::fs::create_dir(files.path().join("letters")).unwrap();
        std::fs::write(files.path().join("letters/invoice.txt"), "paid").unwrap();
        let paths = launch("search", Settings::default(), cx);
        cx.executor().allow_parking();
        cx.update(|cx| cx.set_reduce_motion(true));
        let window = cx.windows()[0];
        let mut cx = VisualTestContext::from_window(window, cx);
        let services = cx.update(|_, cx| crate::store::services(cx));
        let request = services::scan::StartScanRequest {
            roots: vec![files.path().display().to_string()],
            ..Default::default()
        };
        let scan = services::scan::scan_start(&services, request).unwrap();
        wait(&mut cx, |_| {
            let summary = services::scan::scan_get(&services, &scan.id).unwrap();
            summary.status == dustbunny_core::scan::ScanStatus::Complete
        });
        wait(&mut cx, |cx| {
            cx.update(|_, cx| {
                let history = store(cx).read(cx).shared.history.data.clone();
                history.is_some_and(|list| list.iter().any(|entry| entry.available))
            })
        });
        cx.update(|window, cx| window.dispatch_action(Box::new(OpenSearch), cx));
        wait(&mut cx, |cx| cx.debug_bounds("search-source-0").is_some());
        cx.simulate_input("invoice");
        wait(&mut cx, |cx| cx.debug_bounds("search-row-0").is_some());
        cx.simulate_keystrokes("down enter");
        wait(&mut cx, |cx| {
            cx.debug_bounds("search-row-0").is_none()
                && cx.update(|_, cx| {
                    store(cx).read(cx).shared.open_scan.as_deref() == Some(scan.id.as_str())
                })
        });
        let recent = UiState::load(&paths.root).recent_searches;
        assert_eq!(recent[0].query, "invoice");
        std::fs::remove_dir_all(&paths.root).unwrap();
    }
}
