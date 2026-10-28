#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod live;
mod open;
mod state;

use state::AppState;
use std::io::Write as _;
use tauri::{Emitter, Manager};

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if dustbunny_cli::should_run_cli(&args) {
        dustbunny_cli::reset_sigpipe();
        std::process::exit(dustbunny_cli::run_from_args(&args));
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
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
                    let _ = app.emit("open-path", path);
                }
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let state = AppState::new().map_err(|err| {
                std::io::Error::other(format!("cannot initialize DustBunny data: {err}"))
            })?;
            app.manage(state);
            let _ = std::io::stderr().flush();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::volumes_list,
            commands::pick_folder,
            commands::index_status,
            commands::index_build,
            commands::index_cancel,
            commands::index_clear,
            commands::index_search,
            commands::scan_start,
            commands::scan_cancel,
            commands::scan_set_live,
            commands::scan_get,
            commands::scan_get_layout,
            commands::scan_get_children,
            commands::scan_get_node,
            commands::search_scan,
            commands::cleanup_scan,
            commands::cleanup_preview,
            commands::cleanup_execute,
            commands::coverage_get,
            commands::history_list,
            commands::history_open,
            commands::history_delete,
            commands::history_pin,
            commands::history_compare,
            commands::settings_get,
            commands::settings_set,
            commands::path_open,
            commands::path_reveal,
            commands::update_check,
            commands::update_install,
            commands::update_restart,
        ])
        .run(tauri::generate_context!())
        .expect("error while running DustBunny");
}
