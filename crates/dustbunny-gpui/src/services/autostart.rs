//! Opening the app at login.

use super::{ApiError, ApiResult, Services};
use auto_launch::{AutoLaunch, AutoLaunchBuilder, MacOSLaunchMode};

// shortcut: a separate login item keeps this build away from the shipping app's, use "DustBunny" at cutover
const NAME: &str = "DustBunny Preview";

fn login_item() -> ApiResult<AutoLaunch> {
    let exe: std::path::PathBuf = match std::env::var_os("APPIMAGE") {
        Some(image) if cfg!(target_os = "linux") => image.into(),
        _ => std::env::current_exe()?.canonicalize()?,
    };
    let exe = dustbunny_core::paths::strip_verbatim(&exe);
    AutoLaunchBuilder::new()
        .set_app_name(NAME)
        .set_app_path(&exe.display().to_string())
        .set_macos_launch_mode(MacOSLaunchMode::LaunchAgent)
        .build()
        .map_err(failed)
}

fn failed(err: auto_launch::Error) -> ApiError {
    ApiError {
        code: "autostart".to_owned(),
        message: err.to_string(),
    }
}

pub fn status() -> ApiResult<bool> {
    login_item()?.is_enabled().map_err(failed)
}

/// Creates or removes the login item only when it differs from what the
/// system already has, and answers what the system has afterwards.
pub fn apply(enabled: bool) -> ApiResult<bool> {
    let item = login_item()?;
    if item.is_enabled().map_err(failed)? != enabled {
        let applied = if enabled {
            item.enable()
        } else {
            item.disable()
        };
        applied.map_err(failed)?;
    }
    item.is_enabled().map_err(failed)
}

pub fn set(app: &Services, enabled: bool) -> ApiResult<bool> {
    let applied = apply(enabled)?;
    if app.settings().launch_at_login != applied {
        app.update_settings(|settings| settings.launch_at_login = applied)?;
    }
    Ok(applied)
}
