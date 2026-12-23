#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod access;
mod alerts;
mod app_icon;
mod commands;
mod debloat;
mod hotkey;
mod index_live;
mod live;
mod open;
#[cfg(target_os = "macos")]
mod quick_look;
mod quick_search;
mod shell_integration;
mod snap_layouts;
mod state;
mod system_status;
mod trash_watch;
mod tray;
mod volumes;
#[cfg(target_os = "macos")]
mod wheel_device;
mod window_chrome;

use state::AppState;
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{Emitter, Manager, RunEvent, WindowEvent};

static QUITTING: AtomicBool = AtomicBool::new(false);

pub(crate) fn mark_quitting() {
    QUITTING.store(true, Ordering::SeqCst);
}

pub(crate) fn is_quitting() -> bool {
    QUITTING.load(Ordering::SeqCst)
}

/// A folder forwarded from another process. Explorer can hand over the path
/// with an escaped closing quote, and a Nautilus script runs in the folder it
/// was opened on, so its argument is relative to the caller's working
/// directory rather than ours.
fn forwarded_launch_path(value: &str, cwd: &str) -> std::path::PathBuf {
    let cleaned = state::launch_path_argument(value);
    let path = std::path::PathBuf::from(cleaned);
    if path.is_absolute() || cwd.is_empty() {
        return path;
    }
    std::path::Path::new(cwd).join(path)
}

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if dustbunny_cli::should_run_cli(&args) {
        dustbunny_cli::reset_sigpipe();
        std::process::exit(dustbunny_cli::run_from_args(&args));
    }
    if quick_search::is_requested(&args) {
        quick_search::mark_launched_for_panel();
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default();

    #[cfg(feature = "e2e-testing")]
    {
        let socket = std::env::var("DUSTBUNNY_E2E_SOCKET")
            .unwrap_or_else(|_| "/tmp/tauri-playwright.sock".to_owned());
        builder = builder.plugin(tauri_plugin_playwright::init_with_config(
            tauri_plugin_playwright::PluginConfig::new().socket_path(socket),
        ));
    }

    #[cfg(target_os = "macos")]
    {
        builder = builder.plugin(tauri_nspanel::init());
    }
    #[cfg(not(target_os = "macos"))]
    {
        builder = builder.plugin(tauri_plugin_global_shortcut::Builder::new().build());
    }
    #[cfg(windows)]
    {
        builder = builder.plugin(tauri_plugin_decorum::init());
    }

    builder
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            if quick_search::is_requested(&args) {
                quick_search::request_toggle(app);
                return;
            }
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
            let mut iter = args.iter();
            while let Some(arg) = iter.next() {
                if arg == "--scan" {
                    if let Some(scan_id) = iter.next() {
                        let _ = app.emit("open-scan", scan_id);
                    }
                } else if arg == "--path"
                    && let Some(path) = iter.next()
                {
                    let resolved = forwarded_launch_path(path, &cwd);
                    if resolved.is_dir() {
                        let _ = app.emit("open-path", resolved.display().to_string());
                    }
                }
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let state = AppState::new().map_err(|err| {
                std::io::Error::other(format!("cannot initialize DustBunny data: {err}"))
            })?;
            app.manage(state);
            app.manage(debloat::DebloatState::default());
            app.manage(system_status::SystemStatusState::default());
            window_chrome::create_main_window(app.handle())?;
            let tray_handle = app.handle().clone();
            std::thread::spawn(move || tray::sync(&tray_handle));
            if let Err(err) = commands::apply_autostart(
                app.handle(),
                app.state::<AppState>().settings().launch_at_login,
            ) {
                tracing::warn!(?err, "cannot apply launch at login");
            }
            #[cfg(all(target_os = "macos", debug_assertions))]
            app_icon::install();
            #[cfg(target_os = "macos")]
            wheel_device::install(app.handle());
            window_chrome::init(app.handle());
            volumes::start(app.handle().clone());
            index_live::start_on_launch(app.handle().clone());
            trash_watch::start(app.handle().clone());
            if let Some(chord) = app.state::<AppState>().settings().global_search_shortcut {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    let _ = hotkey::apply_shortcut(&handle, Some(chord));
                });
            }

            if quick_search::launched_for_panel() {
                quick_search::request_toggle(app.handle());
            }

            // Fail-safe: never leave the app invisible if the frontend cannot
            // reach app_ready (for example during a broken dev-server reload).
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(3));
                if !quick_search::launched_for_panel()
                    && let Some(window) = handle.get_webview_window("main")
                    && !window.is_visible().unwrap_or(true)
                {
                    let _ = window.show();
                }
            });

            let _ = std::io::stderr().flush();
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            if let WindowEvent::ThemeChanged(theme) = event {
                window_chrome::follow_system_theme(window.app_handle(), *theme);
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                window_chrome::save_window(window);
                if is_quitting() {
                    return;
                }
                if window
                    .app_handle()
                    .state::<AppState>()
                    .settings()
                    .tray_enabled
                {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    #[cfg(target_os = "macos")]
                    {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            access::access_status,
            access::open_privacy_settings,
            access::app_relaunch,
            commands::app_info,
            commands::volumes_list,
            commands::space_forecasts,
            commands::disks_health,
            commands::snapshots_list,
            commands::snapshot_delete,
            commands::snapshots_thin,
            commands::pick_folder,
            commands::pick_file,
            commands::pick_save_file,
            commands::url_open,
            commands::remote_ssh_test,
            commands::remote_ssh_trust,
            commands::remote_ssh_dirs,
            commands::remote_cloud_status,
            commands::remote_cloud_browse,
            commands::remote_cloud_connect,
            commands::remote_cloud_connect_cancel,
            commands::index_status,
            commands::index_build,
            commands::index_cancel,
            commands::index_clear,
            commands::index_search,
            commands::scan_start,
            commands::scan_cancel,
            commands::scan_release,
            commands::scan_set_live,
            commands::scan_get,
            commands::scans_running,
            commands::scan_get_layout,
            commands::scan_get_extensions,
            commands::scan_get_extension_files,
            commands::scan_get_children,
            commands::scan_children_filtered,
            commands::scan_get_node,
            commands::scan_export,
            commands::cleanup_export,
            commands::comparison_export,
            commands::export_chart_png,
            commands::search_scan,
            commands::scan_filter,
            commands::cleanup_scan,
            commands::cleanup_last_summary,
            commands::cleanup_activity,
            commands::cleanup_receipts,
            commands::cleanup_journal,
            commands::cleanup_journal_export,
            commands::cleanup_ignore_add,
            commands::cleanup_ignore_remove,
            commands::cleanup_preview,
            commands::cleanup_execute,
            commands::reclaim_offload,
            commands::reclaim_archive,
            commands::reclaim_evict_cloud,
            commands::reclaim_cancel,
            commands::duplicates_scan,
            commands::duplicates_cached,
            commands::duplicates_apply_rule,
            commands::duplicates_cancel,
            commands::duplicates_deduplicate_zero_loss,
            commands::media_thumbnail,
            commands::domain_cleaners_scan,
            commands::domain_cleaners_execute,
            commands::hygiene_rule_preview,
            commands::hygiene_rule_run,
            commands::scheduled_scan_run_now,
            commands::apps_list,
            commands::apps_icon,
            commands::apps_plan,
            commands::apps_execute,
            commands::apps_execute_batch,
            commands::apps_quit,
            commands::apps_uninstall_cask,
            commands::apps_orphaned_leftovers,
            commands::apps_clean_orphaned_leftovers,
            commands::apps_extensions_list,
            commands::apps_login_items_list,
            commands::apps_extension_toggle,
            commands::apps_extension_remove,
            commands::apps_space_tools_inspect,
            commands::apps_thin_binaries,
            commands::apps_strip_localizations,
            commands::runtimes_probe,
            commands::runtimes_plan,
            commands::runtimes_execute,
            commands::runtimes_sweep_projects,
            commands::runtimes_cancel_project_sweep,
            commands::runtimes_clean_project_artifacts,
            commands::coverage_get,
            debloat::debloat_overview,
            debloat::debloat_plan,
            debloat::debloat_apply,
            debloat::debloat_history,
            debloat::debloat_restore,
            debloat::debloat_restore_all,
            debloat::startup_list,
            debloat::startup_plan,
            debloat::startup_apply,
            debloat::startup_trash_orphans,
            debloat::debloat_relaunch_shell,
            debloat::debloat_export_profile,
            debloat::debloat_import_profile,
            system_status::system_status_live,
            system_status::system_status_release,
            system_status::system_status_storage,
            system_status::system_status_app_icon,
            system_status::system_status_terminate,
            commands::history_list,
            commands::growth_report,
            commands::history_delete,
            commands::history_delete_location,
            commands::history_clear,
            commands::history_pin,
            commands::history_compare,
            commands::settings_get,
            commands::settings_set,
            commands::shortcut_status,
            commands::shortcut_set,
            commands::shell_integration_status,
            commands::shell_integration_set,
            commands::path_open,
            commands::path_reveal,
            commands::quick_look,
            quick_search::quick_search_state,
            quick_search::quick_search_hide,
            quick_search::quick_search_fit,
            quick_search::quick_search_reveal,
            quick_search::quick_search_handoff,
            snap_layouts::snap_layouts_track,
            snap_layouts::snap_layouts_dismiss,
            commands::trash_open,
            commands::trash_info,
            commands::trash_overview,
            commands::trash_restore,
            commands::trash_empty,
            commands::trash_empty_volume,
            commands::trash_delete,
            commands::update_check,
            commands::update_install,
            commands::update_restart,
            commands::dev_set_window_size,
            commands::dev_window_info,
            commands::dev_action_log,
            commands::dev_layout_calls,
            commands::dev_request_close,
            commands::dev_show_window,
            commands::set_busy,
            commands::startup_consume,
            commands::quit_now,
            commands::set_window_theme,
            commands::app_ready,
            commands::tray_status,
            commands::notifications_status,
            commands::notification_request_permission,
            commands::notification_test,
            commands::autostart_status,
            commands::autostart_set,
        ])
        .build(tauri::generate_context!())
        .expect("error while building DustBunny")
        .run(|app_handle, event| match event {
            RunEvent::ExitRequested { api, .. } => {
                if !is_quitting() && commands::is_busy() {
                    api.prevent_exit();
                    let _ = app_handle.emit("quit-blocked", ());
                    return;
                }
                mark_quitting();
                index_live::shutdown(&app_handle.state::<AppState>());
                if let Some(window) = app_handle.get_webview_window("main") {
                    window_chrome::save_webview(&window);
                }
            }
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => {
                if let Some(window) = app_handle.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_forwarded_relative_path_joins_the_callers_directory() {
        assert_eq!(
            forwarded_launch_path("Photos", "/tmp/inbox"),
            std::path::PathBuf::from("/tmp/inbox/Photos")
        );
        assert_eq!(
            forwarded_launch_path("/tmp/inbox", "/tmp/elsewhere"),
            std::path::PathBuf::from("/tmp/inbox")
        );
        let folder = std::env::temp_dir().join(format!(
            "dustbunny-forwarded-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&folder).unwrap();
        let quoted = format!("{}\"", folder.display());
        assert_eq!(forwarded_launch_path(&quoted, "/"), folder);
        let _ = std::fs::remove_dir_all(folder);
    }
}
