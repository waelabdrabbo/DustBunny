use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    #[default]
    Scan,
    Status,
    Cleanup,
    Apps,
    Runtimes,
    Debloat,
}

impl Route {
    pub const ALL: [Self; 6] = [
        Self::Scan,
        Self::Status,
        Self::Cleanup,
        Self::Apps,
        Self::Runtimes,
        Self::Debloat,
    ];

    pub fn from_path(path: &str) -> Self {
        match path.split(['?', '#']).next().unwrap_or_default() {
            "/status" => Self::Status,
            "/cleanup" => Self::Cleanup,
            "/apps" => Self::Apps,
            "/runtimes" => Self::Runtimes,
            "/debloat" => Self::Debloat,
            _ => Self::Scan,
        }
    }

    pub fn nav_key(self) -> &'static str {
        match self {
            Self::Scan => "nav.scan",
            Self::Status => "nav.status",
            Self::Cleanup => "nav.cleanup",
            Self::Apps => "nav.apps",
            Self::Runtimes => "nav.runtimes",
            Self::Debloat => "nav.debloat",
        }
    }

    pub fn title_key(self) -> &'static str {
        match self {
            Self::Scan => "nav.scan",
            Self::Status => "status.title",
            Self::Cleanup => "cleanup.title",
            Self::Apps => "apps.title",
            Self::Runtimes => "runtimes.title",
            Self::Debloat => "debloat.title",
        }
    }

    pub fn icon(self, active: bool) -> &'static str {
        match (self, active) {
            (Self::Scan, false) => "icons/scan-duotone.svg",
            (Self::Scan, true) => "icons/scan-fill.svg",
            (Self::Status, false) => "icons/pulse-duotone.svg",
            (Self::Status, true) => "icons/pulse-fill.svg",
            (Self::Cleanup, false) => "icons/broom-duotone.svg",
            (Self::Cleanup, true) => "icons/broom-fill.svg",
            (Self::Apps, false) => "icons/package-duotone.svg",
            (Self::Apps, true) => "icons/package-fill.svg",
            (Self::Runtimes, false) => "icons/brackets-angle-duotone.svg",
            (Self::Runtimes, true) => "icons/brackets-angle-fill.svg",
            (Self::Debloat, false) => "icons/sliders-horizontal-duotone.svg",
            (Self::Debloat, true) => "icons/sliders-horizontal-fill.svg",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_resolve_and_unknown_ones_fall_back_to_scan() {
        assert_eq!(Route::from_path("/apps?tab=x"), Route::Apps);
        assert_eq!(Route::from_path("/runtimes"), Route::Runtimes);
        assert_eq!(Route::from_path("/history"), Route::Scan);
    }
}
