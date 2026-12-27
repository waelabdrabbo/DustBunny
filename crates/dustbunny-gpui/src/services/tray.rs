//! Menu bar / system tray companion.
//!
//! The tray icon only exists while the setting asks for it; the menu is
//! rebuilt when its rendered text changes so free-space updates do not churn
//! native menu items on every poll.

use super::{Event, Services, alerts};
use dustbunny_core::forecast::{ForecastConfidence, ForecastTrend, SpaceForecast};
use dustbunny_core::settings::Settings;
use dustbunny_core::volumes::VolumeInfo;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// What the tray menu asks of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    Overview,
    Open,
    ScanHome,
    Cleanup,
    Search,
    Trash,
    Quit,
}

impl TrayAction {
    const ALL: [Self; 7] = [
        Self::Overview,
        Self::Open,
        Self::ScanHome,
        Self::Cleanup,
        Self::Search,
        Self::Trash,
        Self::Quit,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Overview => "tray-overview",
            Self::Open => "tray-open",
            Self::ScanHome => "tray-scan-home",
            Self::Cleanup => "tray-open-cleanup",
            Self::Search => "tray-open-search",
            Self::Trash => "tray-open-trash",
            Self::Quit => "tray-quit",
        }
    }

    fn label(self, labels: &Labels) -> &'static str {
        match self {
            Self::Overview => labels.overview,
            Self::Open => labels.open,
            Self::ScanHome => labels.scan_home,
            Self::Cleanup => labels.cleanup,
            Self::Search => labels.search,
            Self::Trash => labels.open_trash,
            Self::Quit => labels.quit,
        }
    }
}

#[cfg(target_os = "macos")]
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../icons/tray-template@2x.png");
#[cfg(not(target_os = "macos"))]
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../icons/tray.png");

static SHOWN: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The icon and the menu text it shows; native menus live on the main thread.
    static TRAY: RefCell<Option<(TrayIcon, String)>> = const { RefCell::new(None) };
}

/// Works out what the tray should show and hands it to the main thread.
pub fn sync(app: &Services) {
    let settings = app.settings();
    let volumes = if settings.tray_enabled {
        dustbunny_core::volumes::list_volumes()
    } else {
        Vec::new()
    };
    sync_with(app, &settings, &volumes);
}

/// The same refresh for a caller that already has the settings and volumes.
pub(super) fn sync_with(app: &Services, settings: &Settings, volumes: &[VolumeInfo]) {
    if !settings.tray_enabled {
        if status() {
            app.emit(Event::Tray(None));
        }
        return;
    }
    let forecasts = app.space_forecasts(volumes, alerts::now_unix(), false);
    let content = MenuContent::for_settings(settings, volumes, &forecasts);
    app.emit(Event::Tray(Some(content)));
}

pub fn status() -> bool {
    SHOWN.load(Ordering::SeqCst)
}

/// Creates, updates or removes the icon. Runs on the main thread.
pub fn apply(app: &Services, content: Option<&MenuContent>) {
    TRAY.with_borrow_mut(|tray| {
        let Some(content) = content else {
            *tray = None;
            SHOWN.store(false, Ordering::SeqCst);
            return;
        };
        let signature = content.signature();
        if tray.as_ref().is_some_and(|(_, shown)| *shown == signature) {
            return;
        }
        let built = build_menu(content).and_then(|menu| match tray {
            Some((icon, shown)) => {
                icon.set_menu(Some(Box::new(menu)));
                *shown = signature;
                Ok(())
            }
            None => {
                *tray = Some((build_tray(app, menu)?, signature));
                SHOWN.store(true, Ordering::SeqCst);
                Ok(())
            }
        });
        if let Err(err) = built {
            tracing::warn!(err, "cannot update the tray icon");
        }
    });
}

fn build_tray(app: &Services, menu: Menu) -> Result<TrayIcon, String> {
    let clicks = app.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state,
            ..
        } = event
        {
            clicks.emit(Event::TrayClick {
                pressed: button_state == MouseButtonState::Down,
            });
        }
    }));
    let app = app.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let chosen = TrayAction::ALL
            .iter()
            .find(|action| event.id == action.id());
        if let Some(action) = chosen {
            app.emit(Event::TrayAction(*action));
        }
    }));
    let image = image::load_from_memory(TRAY_ICON_PNG)
        .map_err(|err| err.to_string())?
        .into_rgba8();
    let (width, height) = image.dimensions();
    let icon = Icon::from_rgba(image.into_raw(), width, height).map_err(|err| err.to_string())?;
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("DustBunny")
        .with_icon(icon)
        .with_icon_as_template(true)
        .build()
        .map_err(|err| err.to_string())
}

fn build_menu(content: &MenuContent) -> Result<Menu, String> {
    let labels = content.locale.labels();
    let menu = Menu::new();
    let add =
        |item: &dyn tray_icon::menu::IsMenuItem| menu.append(item).map_err(|err| err.to_string());
    for header in &content.headers {
        add(&MenuItem::new(header, false, None))?;
    }
    add(&PredefinedMenuItem::separator())?;
    for action in TrayAction::ALL {
        if action == TrayAction::Quit {
            add(&PredefinedMenuItem::separator())?;
        }
        add(&MenuItem::with_id(
            action.id(),
            action.label(labels),
            true,
            None,
        ))?;
    }
    Ok(menu)
}

#[derive(Clone, Copy, Debug)]
enum Locale {
    En,
    Ar,
}

struct Labels {
    overview: &'static str,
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
    overview: "System Overview",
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
    overview: "نظرة عامة على النظام",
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

/// The words of the tray menu.
#[derive(Clone, Debug)]
pub struct MenuContent {
    locale: Locale,
    headers: Vec<String>,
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
                volume_header(volume, settings, labels, forecast)
            })
            .collect();
        Self { locale, headers }
    }

    fn signature(&self) -> String {
        let mut signature = String::from(self.locale.key());
        for row in &self.headers {
            signature.push('\n');
            signature.push_str(row);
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
        assert_eq!(content.headers[0], "Macintosh HD — 60.0 GB free (88% used)");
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
        assert!(content.headers[0].starts_with("⚠ "));
        assert!(!content.headers[1].starts_with("⚠ "));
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
        assert!(content.headers[0].contains("Macintosh HD"));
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
            content.headers[0],
            "Macintosh HD — 60.0 GB free (88% used) · fills in ~23 days"
        );
        let one_day = SpaceForecast {
            days_until_full: Some(1),
            ..forecast.clone()
        };
        let content = MenuContent::for_settings(&settings, &volumes, &[one_day]);
        assert!(content.headers[0].ends_with("fills in ~1 day"));
        let low = SpaceForecast {
            confidence: ForecastConfidence::Low,
            ..forecast.clone()
        };
        let content = MenuContent::for_settings(&settings, &volumes, &[low]);
        assert!(content.headers[0].ends_with("(88% used)"));
        let stable = SpaceForecast {
            days_until_full: None,
            trend: ForecastTrend::Stable,
            ..forecast
        };
        let content = MenuContent::for_settings(&settings, &volumes, &[stable]);
        assert!(content.headers[0].ends_with("(88% used)"));
    }
}
