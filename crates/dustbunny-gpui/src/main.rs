#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use dustbunny_core::store::DataPaths;
use dustbunny_gpui::app::{self, Launch};
use dustbunny_gpui::services::hotkey::PANEL_FLAG;
use dustbunny_gpui::services::single_instance::{Claim, claim};
use dustbunny_gpui::{assets::Assets, router::Route, state::data_dir};
use std::ffi::OsString;

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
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

    let paths = DataPaths::resolve(Some(data_dir()));
    if let Err(err) = paths.ensure() {
        eprintln!("cannot initialize DustBunny data: {err}");
        std::process::exit(1);
    }
    let texts = args.iter().map(|arg| arg.to_string_lossy().into_owned());
    let instance = match claim(&paths.root, texts.collect()) {
        Ok(Claim::First(instance)) => Some(instance),
        Ok(Claim::Forwarded) => return,
        Err(err) => {
            tracing::warn!(?err, "cannot tell whether DustBunny is already running");
            None
        }
    };
    let route = args
        .windows(2)
        .find(|pair| pair[0] == "--route")
        .map(|pair| Route::from_path(&pair[1].to_string_lossy()));

    let application = gpui_platform::application().with_assets(Assets);
    application.on_reopen(app::show_main);
    let launch = Launch {
        route,
        panel: args.iter().any(|arg| arg == PANEL_FLAG),
        instance,
    };
    application.run(move |cx| app::start(paths, launch, cx));
}
