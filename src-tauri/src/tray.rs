//! Menu bar / system tray companion.
//!
//! The tray icon only exists while the setting asks for it; the menu is
//! rebuilt when its rendered text changes so free-space updates do not churn
//! native menu items on every poll.

use crate::alerts;
use crate::commands;
use crate::index_live;
use crate::open;
use crate::state::AppState;
use dustbunny_core::forecast::{ForecastConfidence, ForecastTrend, SpaceForecast};
use dustbunny_core::settings::Settings;
use dustbunny_core::volumes::VolumeInfo;
use std::sync::Mutex;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItemBuilder, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager};

pub const TRAY_ID: &str = "dustbunny-tray";

const ACTION_OPEN: &str = "tray-open";
const ACTION_SCAN_HOME: &str = "tray-scan-home";
const ACTION_CLEANUP: &str = "tray-open-cleanup";
const ACTION_SEARCH: &str = "tray-open-search";
const ACTION_TRASH: &str = "tray-open-trash";
const ACTION_QUIT: &str = "tray-quit";
const VOLUME_ID_PREFIX: &str = "tray-volume:";

const ACTION_SCAN_HOME_EVENT: &str = "scan-home";
const ACTION_CLEANUP_EVENT: &str = "open-cleanup";
const ACTION_TRASH_EVENT: &str = "open-trash";

#[cfg(target_os = "macos")]
const TRAY_ICON_PNG: &[u8] = include_bytes!("../icons/tray-template@2x.png");
#[cfg(not(target_os = "macos"))]
const TRAY_ICON_PNG: &[u8] = include_bytes!("../icons/tray.png");

/// The rendered menu text, so a poll that changed nothing leaves the native
/// menu alone. Written on the main thread.
static RENDERED_MENU: Mutex<Option<String>> = Mutex::new(None);

/// Create, update, or destroy the tray icon from the current settings and
/// mounted volumes.
pub fn sync(app: &AppHandle) {
    let settings = app.state::<AppState>().settings();
    let volumes = if settings.tray_enabled {
        dustbunny_core::volumes::list_volumes()
    } else {
        Vec::new()
    };
    sync_with(app, &settings, &volumes);
}

/// The same refresh for a caller that already has the settings and volumes.
pub(crate) fn sync_with(app: &AppHandle, settings: &Settings, volumes: &[VolumeInfo]) {
    if !settings.tray_enabled {
        if app.tray_by_id(TRAY_ID).is_none() {
            if rendered_signature().is_some() {
                set_rendered_signature(None);
            }
            return;
        }
        let app_handle = app.clone();
        if let Err(err) = app.run_on_main_thread(move || remove(&app_handle)) {
            tracing::warn!(?err, "cannot schedule tray removal");
        }
        return;
    }

    let forecasts = app
        .state::<AppState>()
        .space_forecasts(volumes, alerts::now_unix(), false);
    let content = MenuContent::for_settings(settings, volumes, &forecasts);
    let signature = content.signature();
    if app.tray_by_id(TRAY_ID).is_some() && rendered_signature().as_deref() == Some(&signature) {
        return;
    }
    let app_handle = app.clone();
    if let Err(err) = app.run_on_main_thread(move || apply(&app_handle, content, signature)) {
        tracing::warn!(?err, "cannot schedule tray refresh");
    }
}

pub fn status(app: &AppHandle) -> bool {
    app.tray_by_id(TRAY_ID).is_some()
}

fn apply(app: &AppHandle, content: MenuContent, signature: String) {
    if !app.state::<AppState>().settings().tray_enabled {
        remove(app);
        return;
    }
    if app.tray_by_id(TRAY_ID).is_some() && rendered_signature().as_deref() == Some(&signature) {
        return;
    }
    let menu = match build_menu(app, &content) {
        Ok(menu) => menu,
        Err(err) => {
            tracing::warn!(?err, "cannot build the tray menu");
            return;
        }
    };
    match app.tray_by_id(TRAY_ID) {
        Some(tray) => {
            if let Err(err) = tray.set_menu(Some(menu)) {
                tracing::warn!(?err, "cannot update the tray menu");
                return;
            }
            set_rendered_signature(Some(signature));
            tracing::debug!("tray menu updated");
        }
        None => match build_tray(app, &menu) {
            Ok(()) => {
                set_rendered_signature(Some(signature));
                tracing::info!(id = TRAY_ID, "tray icon created");
            }
            Err(err) => tracing::warn!(?err, "cannot create the tray icon"),
        },
    }
}

fn remove(app: &AppHandle) {
    if app.remove_tray_by_id(TRAY_ID).is_some() {
        tracing::info!(id = TRAY_ID, "tray icon removed");
    }
    set_rendered_signature(None);
}

fn build_tray(app: &AppHandle, menu: &Menu<tauri::Wry>) -> tauri::Result<()> {
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(menu)
        .tooltip("DustBunny")
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| handle_menu_event(app, event.id().as_ref()));
    if let Some(icon) = tray_icon() {
        builder = builder.icon(icon);
    }
    #[cfg(target_os = "macos")]
    {
        builder = builder.icon_as_template(true);
    }
    builder.build(app)?;
    Ok(())
}

fn tray_icon() -> Option<Image<'static>> {
    match Image::from_bytes(TRAY_ICON_PNG) {
        Ok(image) => Some(image),
        Err(err) => {
            tracing::warn!(?err, "cannot decode the tray icon");
            None
        }
    }
}

fn build_menu(app: &AppHandle, content: &MenuContent) -> tauri::Result<Menu<tauri::Wry>> {
    let labels = content.locale.labels();
    let menu = Menu::new(app)?;
    for row in &content.headers {
        let item = MenuItemBuilder::with_id(&row.id, &row.text)
            .enabled(false)
            .build(app)?;
        menu.append(&item)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    for (id, text) in [
        (ACTION_OPEN, labels.open),
        (ACTION_SCAN_HOME, labels.scan_home),
        (ACTION_CLEANUP, labels.cleanup),
        (ACTION_SEARCH, labels.search),
        (ACTION_TRASH, labels.open_trash),
    ] {
        let item = MenuItemBuilder::with_id(id, text).build(app)?;
        menu.append(&item)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    let quit = MenuItemBuilder::with_id(ACTION_QUIT, labels.quit).build(app)?;
    menu.append(&quit)?;
    Ok(menu)
}

fn handle_menu_event(app: &AppHandle, id: &str) {
    match id {
        ACTION_OPEN => show_main_window(app),
        ACTION_SCAN_HOME => {
            show_main_window(app);
            emit_tray_action(app, ACTION_SCAN_HOME_EVENT);
        }
        ACTION_CLEANUP => {
            show_main_window(app);
            emit_tray_action(app, ACTION_CLEANUP_EVENT);
        }
        ACTION_SEARCH => crate::quick_search::request_show(app),
        ACTION_TRASH => {
            if let Err(err) = open::open_trash() {
                tracing::warn!(?err, "cannot open the Trash from the tray");
            }
            emit_tray_action(app, ACTION_TRASH_EVENT);
        }
        ACTION_QUIT => quit(app),
        other => {
            if let Some(mount) = other.strip_prefix(VOLUME_ID_PREFIX) {
                show_main_window(app);
                emit_tray_action(app, &format!("scan-volume:{mount}"));
            }
        }
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn emit_tray_action(app: &AppHandle, action: &str) {
    if let Err(err) = app.emit("tray-action", action) {
        tracing::warn!(?err, action, "cannot emit the tray action");
    }
}

/// Quit from the tray: mark the app as quitting so closing the window is no
/// longer intercepted, flush the Dirty Dust Index, and leave the same way the
/// in-app Quit command does.
fn quit(app: &AppHandle) {
    crate::mark_quitting();
    commands::clear_busy();
    index_live::shutdown(&app.state::<AppState>());
    app.exit(0);
}

fn set_rendered_signature(signature: Option<String>) {
    if let Ok(mut rendered) = RENDERED_MENU.lock() {
        *rendered = signature;
    }
}

fn rendered_signature() -> Option<String> {
    RENDERED_MENU
        .lock()
        .ok()
        .and_then(|rendered| rendered.clone())
}

#[derive(Clone, Copy)]
enum Locale {
    En,
    Ar,
}

struct Labels {
    open: &'static str,
    scan_home: &'static str,
    cleanup: &'static str,
    search: &'static str,
    open_trash: &'static str,
    quit: &'static str,
    free: &'static str,
    used: &'static str,
    fills_in: &'static str,
    fills_in_one: &'static str,
}

impl Labels {
    fn fills_in(&self, days: u32) -> String {
        if days == 1 {
            self.fills_in_one.to_owned()
        } else {
            self.fills_in.replace("{days}", &days.to_string())
        }
    }
}

const EN: Labels = Labels {
    open: "Open DustBunny",
    scan_home: "Scan Home Folder",
    cleanup: "Smart Cleanup",
    search: "Search Files…",
    open_trash: "Open Trash",
    quit: "Quit DustBunny",
    free: "free",
    used: "used",
    fills_in: "fills in ~{days} days",
    fills_in_one: "fills in ~1 day",
};

const AR: Labels = Labels {
    open: "فتح DustBunny",
    scan_home: "فحص مجلد المنزل",
    cleanup: "تنظيف ذكي",
    search: "بحث في الملفات…",
    open_trash: "فتح سلة المهملات",
    quit: "إنهاء DustBunny",
    free: "متاحة",
    used: "مستخدمة",
    fills_in: "يمتلئ خلال ~{days} يومًا",
    fills_in_one: "يمتلئ خلال ~يوم واحد",
};

impl Locale {
    fn of(settings: &Settings) -> Self {
        match settings.locale.as_deref().map(str::trim) {
            Some("ar") => Self::Ar,
            _ => Self::En,
        }
    }

    fn labels(self) -> &'static Labels {
        match self {
            Self::En => &EN,
            Self::Ar => &AR,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ar => "ar",
        }
    }
}

struct VolumeRow {
    id: String,
    text: String,
}

struct MenuContent {
    locale: Locale,
    headers: Vec<VolumeRow>,
}

impl MenuContent {
    fn for_settings(
        settings: &Settings,
        volumes: &[VolumeInfo],
        forecasts: &[SpaceForecast],
    ) -> Self {
        let locale = Locale::of(settings);
        let labels = locale.labels();
        let headers = volumes
            .iter()
            .filter(|volume| !volume.network)
            .map(|volume| {
                let forecast = forecasts
                    .iter()
                    .find(|forecast| forecast.volume_id == volume.id);
                VolumeRow {
                    id: format!("{VOLUME_ID_PREFIX}{}", volume.mount),
                    text: volume_header(volume, settings, labels, forecast),
                }
            })
            .collect();
        Self { locale, headers }
    }

    fn signature(&self) -> String {
        let mut signature = String::from(self.locale.key());
        for row in &self.headers {
            signature.push('\n');
            signature.push_str(&row.text);
        }
        signature
    }
}

fn volume_header(
    volume: &VolumeInfo,
    settings: &Settings,
    labels: &Labels,
    forecast: Option<&SpaceForecast>,
) -> String {
    let warning =
        if alerts::is_alertable_volume(volume) && alerts::is_below_threshold(volume, settings) {
            "⚠ "
        } else {
            ""
        };
    let fills_in = forecast
        .filter(|forecast| forecast.trend == ForecastTrend::Filling)
        .filter(|forecast| {
            matches!(
                forecast.confidence,
                ForecastConfidence::Medium | ForecastConfidence::High
            )
        })
        .and_then(|forecast| forecast.days_until_full)
        .filter(|days| *days > 0 && *days <= 365)
        .map(|days| format!(" · {}", labels.fills_in(days)))
        .unwrap_or_default();
    format!(
        "{warning}{} — {} {} ({}% {}){fills_in}",
        volume.name,
        alerts::format_bytes(volume.available_bytes),
        labels.free,
        used_percent(volume),
        labels.used
    )
}

fn used_percent(volume: &VolumeInfo) -> u32 {
    if volume.total_bytes == 0 {
        return 0;
    }
    let percent = volume.used_bytes as f64 * 100.0 / volume.total_bytes as f64;
    percent.round().clamp(0.0, 100.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume(name: &str, total: u64, free: u64) -> VolumeInfo {
        VolumeInfo {
            id: name.to_lowercase(),
            name: name.to_owned(),
            mount: format!("/Volumes/{name}"),
            file_system: "apfs".to_owned(),
            total_bytes: total,
            available_bytes: free,
            used_bytes: total.saturating_sub(free),
            removable: false,
            network: false,
            read_only: false,
            kind: "ssd".to_owned(),
            is_home: false,
            disk_id: String::new(),
            disk_name: String::new(),
            disk_index: None,
            purgeable_bytes: None,
        }
    }

    fn settings() -> Settings {
        Settings {
            tray_enabled: true,
            low_disk_threshold_pct: 10,
            low_disk_threshold_gb: 15,
            ..Settings::default()
        }
    }

    #[test]
    fn renders_free_space_and_used_percentage() {
        let content = MenuContent::for_settings(
            &settings(),
            &[volume("Macintosh HD", 500_000_000_000, 60_000_000_000)],
            &[],
        );
        assert_eq!(content.locale.key(), "en");
        assert_eq!(content.headers.len(), 1);
        assert_eq!(
            content.headers[0].text,
            "Macintosh HD — 60.0 GB free (88% used)"
        );
    }

    #[test]
    fn marks_volumes_below_the_alert_threshold() {
        let content = MenuContent::for_settings(
            &settings(),
            &[
                volume("Macintosh HD", 100_000_000_000, 5_000_000_000),
                volume("Archive", 100_000_000_000, 60_000_000_000),
            ],
            &[],
        );
        assert!(content.headers[0].text.starts_with("⚠ "));
        assert!(!content.headers[1].text.starts_with("⚠ "));
    }

    #[test]
    fn skips_network_volumes() {
        let mut network = volume("Studio", 100_000_000_000, 5_000_000_000);
        network.network = true;
        let content = MenuContent::for_settings(
            &settings(),
            &[
                network,
                volume("Macintosh HD", 100_000_000_000, 5_000_000_000),
            ],
            &[],
        );
        assert_eq!(content.headers.len(), 1);
        assert!(content.headers[0].text.contains("Macintosh HD"));
    }

    #[test]
    fn localizes_labels_for_arabic_and_falls_back_to_english() {
        let mut arabic = settings();
        arabic.locale = Some("ar".to_owned());
        let content = MenuContent::for_settings(&arabic, &[volume("Macintosh HD", 100, 50)], &[]);
        assert_eq!(content.locale.key(), "ar");
        let labels = Locale::Ar.labels();
        assert!(labels.quit.contains("DustBunny"));
        assert_ne!(labels.open, EN.open);

        let mut unknown = settings();
        unknown.locale = Some("fr".to_owned());
        assert_eq!(Locale::of(&unknown).key(), "en");
    }

    #[test]
    fn signature_changes_when_the_rendered_text_changes() {
        let settings = settings();
        let one = MenuContent::for_settings(&settings, &[volume("A", 100_000_000_000, 5)], &[]);
        let same = MenuContent::for_settings(&settings, &[volume("A", 100_000_000_000, 5)], &[]);
        let different =
            MenuContent::for_settings(&settings, &[volume("A", 100_000_000_000, 60)], &[]);
        assert_eq!(one.signature(), same.signature());
        assert_ne!(one.signature(), different.signature());
    }

    #[test]
    fn appends_the_fill_forecast_to_a_filling_volume() {
        let settings = settings();
        let volumes = [volume("Macintosh HD", 500_000_000_000, 60_000_000_000)];
        let forecast = SpaceForecast {
            volume_id: volumes[0].id.clone(),
            name: volumes[0].name.clone(),
            mount: volumes[0].mount.clone(),
            total_bytes: volumes[0].total_bytes,
            available_bytes: volumes[0].available_bytes,
            trend: ForecastTrend::Filling,
            bytes_per_day: 2_000_000_000,
            days_until_full: Some(23),
            projected_full_at: None,
            confidence: ForecastConfidence::High,
            sample_count: 24,
            span_hours: 168,
        };
        let content =
            MenuContent::for_settings(&settings, &volumes, std::slice::from_ref(&forecast));
        assert_eq!(
            content.headers[0].text,
            "Macintosh HD — 60.0 GB free (88% used) · fills in ~23 days"
        );
        let one_day = SpaceForecast {
            days_until_full: Some(1),
            ..forecast.clone()
        };
        let content = MenuContent::for_settings(&settings, &volumes, &[one_day]);
        assert!(content.headers[0].text.ends_with("fills in ~1 day"));
        let low = SpaceForecast {
            confidence: ForecastConfidence::Low,
            ..forecast.clone()
        };
        let content = MenuContent::for_settings(&settings, &volumes, &[low]);
        assert!(content.headers[0].text.ends_with("(88% used)"));
        let stable = SpaceForecast {
            days_until_full: None,
            trend: ForecastTrend::Stable,
            ..forecast
        };
        let content = MenuContent::for_settings(&settings, &volumes, &[stable]);
        assert!(content.headers[0].text.ends_with("(88% used)"));
    }
}
