pub mod app;
pub mod assets;
pub mod charts;
pub mod chrome;
pub mod components;
mod features;
pub mod format;
pub mod i18n;
pub mod menus;
pub mod page;
pub mod router;
pub mod services;
pub mod shell;
pub mod state;
pub mod store;
pub mod theme;
pub mod updates;

use crate::app::Launch;
use crate::services::hotkey::PANEL_FLAG;
use crate::services::single_instance::{Claim, claim};
use crate::{assets::Assets, router::Route};
use dustbunny_core::store::DataPaths;
use std::ffi::OsString;

/// Runs the app, or the CLI when the arguments ask for it.
pub fn run() {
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

    let paths = DataPaths::resolve(None);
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
