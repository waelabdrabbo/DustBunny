//! The work behind the screens: every call here blocks, so views run it on the
//! background executor and hear about long jobs through [`Event`]s.

pub mod access;
pub mod alerts;
pub mod app_icon;
pub mod apps;
pub mod automation;
pub mod autostart;
pub mod cleanup;
pub mod debloat;
pub mod domains;
pub mod duplicates;
pub mod history;
pub mod hotkey;
pub mod index;
pub mod live;
pub mod open;
pub mod privileged;
#[cfg(target_os = "macos")]
pub mod quick_look;
pub mod reclaim;
pub mod remote;
pub mod runtimes;
pub mod scan;
pub mod shell_integration;
pub mod single_instance;
pub mod state;
pub mod system_status;
pub mod trash;
pub mod trash_watch;
pub mod tray;
pub mod updater;
pub mod volumes;

use dustbunny_core::Error;
use dustbunny_core::apps::InstalledAppRecord;
use dustbunny_core::automation::HygieneRuleRunResult;
use dustbunny_core::debloat::ProgressUpdate;
use dustbunny_core::domain_cleaners::DomainCleanerScan;
use dustbunny_core::duplicates::DuplicateProgress;
use dustbunny_core::reclaim::ReclaimProgress;
use dustbunny_core::runtimes::projects::ProjectSweepProgress;
use dustbunny_core::runtimes::{RuntimeGroup, RuntimeProgress};
use dustbunny_core::scan::{ScanProgress, ScanStatus};
use dustbunny_core::store::{LiveStateMeta, SnapshotMeta, SnapshotTotals};
use futures_channel::mpsc::UnboundedSender;
use index::IndexStatus;
use remote::CloudConnect;
use scan::ScanSummary;
use state::AppState;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use trash_watch::SmartDeleteEvent;
use tray::{MenuContent, TrayAction};
use updater::UpdateProgress;

/// What a background job tells the window.
#[derive(Clone, Debug)]
pub enum Event {
    ScanProgress {
        scan_id: String,
        progress: ScanProgress,
    },
    ScanSaving {
        scan_id: String,
        status: ScanStatus,
        progress: ScanProgress,
    },
    ScanFinished {
        scan_id: String,
        summary: Box<ScanSummary>,
    },
    ScanLive {
        scan_id: String,
        live: LiveStateMeta,
        revision: u64,
        totals: Option<SnapshotTotals>,
        error: Option<String>,
    },
    ScanUpdated {
        scan_id: String,
    },
    DuplicatesProgress {
        scan_id: String,
        progress: DuplicateProgress,
    },
    CleanupProgress {
        token: String,
        done: u64,
        total: u64,
        entries: bool,
    },
    ReclaimProgress(ReclaimProgress),
    DomainCleaners {
        include_system_wide: bool,
        scan: DomainCleanerScan,
    },
    ScheduledScanFinished(Box<SnapshotMeta>),
    AutomationRuleRan(HygieneRuleRunResult),
    VolumesChanged,
    IndexStatus(Box<IndexStatus>),
    AppsUpdated(Vec<InstalledAppRecord>),
    RuntimesUpdated(Vec<RuntimeGroup>),
    RuntimesProgress(RuntimeProgress),
    ProjectSweep(ProjectSweepProgress),
    CloudConnect(CloudConnect),
    DebloatProgress(ProgressUpdate),
    SmartDelete(SmartDeleteEvent),
    /// What the tray should show, or that it should go.
    Tray(Option<MenuContent>),
    TrayAction(TrayAction),
    /// The tray icon was pressed, or let go.
    TrayClick {
        pressed: bool,
    },
    ToggleQuickSearch,
    UpdateProgress(UpdateProgress),
    /// The app was launched again, with this command line.
    Launched {
        args: Vec<String>,
        cwd: std::path::PathBuf,
    },
}

static QUITTING: AtomicBool = AtomicBool::new(false);

pub fn mark_quitting() {
    QUITTING.store(true, Ordering::SeqCst);
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn is_quitting() -> bool {
    QUITTING.load(Ordering::SeqCst)
}

/// The app's state and the way its jobs report back.
#[derive(Clone)]
pub struct Services {
    state: Arc<AppState>,
    events: UnboundedSender<Event>,
}

impl Services {
    pub fn new(state: AppState, events: UnboundedSender<Event>) -> Self {
        Self {
            state: Arc::new(state),
            events,
        }
    }

    pub fn emit(&self, event: Event) {
        let _ = self.events.unbounded_send(event);
    }
}

impl Deref for Services {
    type Target = AppState;

    fn deref(&self) -> &AppState {
        &self.state
    }
}

/// `code` names the kind of failure; the screens choose their wording by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiError {
    pub code: String,
    pub message: String,
}

impl From<Error> for ApiError {
    fn from(err: Error) -> Self {
        Self {
            code: err.kind().code().to_owned(),
            message: err.to_string(),
        }
    }
}

impl From<std::io::Error> for ApiError {
    fn from(err: std::io::Error) -> Self {
        let code = match err.kind() {
            std::io::ErrorKind::NotFound => "not_found",
            std::io::ErrorKind::PermissionDenied => "permission_denied",
            std::io::ErrorKind::WouldBlock => "busy",
            _ => "io",
        };
        Self {
            code: code.to_owned(),
            message: err.to_string(),
        }
    }
}

impl From<String> for ApiError {
    fn from(message: String) -> Self {
        Self {
            code: "internal".to_owned(),
            message,
        }
    }
}

fn superseded() -> ApiError {
    ApiError {
        code: "superseded".to_owned(),
        message: "a newer request replaced this one".to_owned(),
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

/// Clears an in-flight flag when the job holding it ends, however it ends.
pub(crate) struct InFlight<'a>(&'a AtomicBool);

impl<'a> InFlight<'a> {
    pub(crate) fn claim(flag: &'a AtomicBool) -> Option<Self> {
        flag.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self(flag))
    }
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_errors_keep_their_kind_as_the_api_code() {
        let missing = ApiError::from(std::io::Error::from(std::io::ErrorKind::NotFound));
        assert_eq!(missing.code, "not_found");
        let denied = ApiError::from(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        assert_eq!(denied.code, "permission_denied");
        let busy = ApiError::from(std::io::Error::from(std::io::ErrorKind::WouldBlock));
        assert_eq!(busy.code, "busy");
        let other = ApiError::from(std::io::Error::other("boom"));
        assert_eq!(other.code, "io");
    }
}
