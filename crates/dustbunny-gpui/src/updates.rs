//! What the app knows about its own next version.

use crate::format::{bytes, percent};
use crate::i18n::t;
use crate::services::updater::{self, UpdateProgress};
use crate::state::UiState;
use crate::store::{Store, call};
use gpui::{App, Context, SharedString};
use std::time::{SystemTime, UNIX_EPOCH};

const CHECK_EVERY: u64 = 24 * 60 * 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Installed,
    Error,
}

#[derive(Clone, Debug, Default)]
pub struct Updates {
    pub status: UpdateStatus,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub error: Option<String>,
}

impl Updates {
    /// Starts from the update the last check found, unless it is running now.
    pub fn restored(cx: &mut App) -> Self {
        let known = UiState::read(cx).update_version.clone();
        if known.as_deref() == Some(dustbunny_core::APP_VERSION) {
            UiState::change(cx, |state| state.update_version = None);
            return Self::default();
        }
        Self {
            status: if known.is_some() {
                UpdateStatus::Available
            } else {
                UpdateStatus::Idle
            },
            version: known,
            ..Self::default()
        }
    }

    pub fn share(&self) -> Option<f64> {
        let total = self.total.filter(|total| *total > 0)?;
        Some((self.downloaded as f64 / total as f64).min(1.))
    }

    /// The version the person can move to now.
    pub fn offered(&self) -> Option<&str> {
        matches!(self.status, UpdateStatus::Available | UpdateStatus::Error)
            .then_some(self.version.as_deref())
            .flatten()
    }

    pub fn downloaded_text(&self) -> String {
        match self.share() {
            Some(share) => percent(share, 0),
            None => bytes(self.downloaded),
        }
    }

    /// What the rail says about an update, if there is one.
    pub fn hint(&self, cx: &App) -> Option<(SharedString, SharedString)> {
        let app = |version: &str| SharedString::from(format!("DustBunny {version}"));
        let version = self.version.as_deref().unwrap_or_default();
        Some(match self.status {
            UpdateStatus::Downloading => (
                t(cx, "settings.downloading"),
                match self.share() {
                    Some(share) => percent(share, 0).into(),
                    None => app(version),
                },
            ),
            UpdateStatus::Installed => (t(cx, "settings.restartToUpdate"), app(version)),
            _ => (
                t(cx, "settings.updateAvailable"),
                app(self.version.as_deref()?),
            ),
        })
    }
}

impl Store {
    /// Looks for a newer version. A quiet check shows only what it finds.
    pub fn check_update(&mut self, quiet: bool, cx: &mut Context<Self>) {
        use UpdateStatus::*;
        if matches!(self.updates.status, Checking | Downloading | Installed) {
            return;
        }
        if !quiet {
            self.updates.status = Checking;
            self.updates.error = None;
            cx.notify();
        }
        call(
            cx,
            |_| updater::check(),
            move |store, found, cx| {
                let updates = &mut store.updates;
                if matches!(updates.status, Downloading | Installed) {
                    return;
                }
                match found {
                    Ok(found) => {
                        let version = found.as_ref().map(|info| info.version.clone());
                        updates.status = match (&found, quiet) {
                            (Some(_), _) => Available,
                            (None, true) => Idle,
                            (None, false) => UpToDate,
                        };
                        updates.version = version.clone();
                        updates.notes = found.and_then(|info| info.notes);
                        updates.error = None;
                        UiState::change(cx, |state| state.update_version = version);
                    }
                    Err(error) if !quiet => {
                        updates.status = Error;
                        updates.error = Some(error.message);
                    }
                    Err(_) => {}
                }
                cx.notify();
            },
        );
    }

    /// The check at launch, at most once a day.
    pub fn check_update_daily(&mut self, cx: &mut Context<Self>) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |now| now.as_secs());
        let last = UiState::read(cx).update_checked_at.unwrap_or(0);
        if self.settings.auto_update_check && now.saturating_sub(last) >= CHECK_EVERY {
            UiState::change(cx, |state| state.update_checked_at = Some(now));
            self.check_update(true, cx);
        }
    }

    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        use UpdateStatus::*;
        if matches!(self.updates.status, Downloading | Installed) {
            return;
        }
        let updates = &mut self.updates;
        (updates.status, updates.error) = (Downloading, None);
        (updates.downloaded, updates.total) = (0, None);
        cx.notify();
        call(cx, updater::install, |store, done, cx| {
            match done {
                Ok(()) => store.updates.status = Installed,
                Err(error) => {
                    store.updates.status = Error;
                    store.updates.error = Some(error.message);
                }
            }
            cx.notify();
        });
    }

    pub(crate) fn update_progress(&mut self, progress: &UpdateProgress, cx: &mut Context<Self>) {
        if self.updates.status == UpdateStatus::Downloading {
            self.updates.version = Some(progress.version.clone());
            self.updates.downloaded = progress.downloaded;
            self.updates.total = progress.total;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_update_is_offered_until_it_is_being_installed() {
        let mut updates = Updates {
            status: UpdateStatus::Available,
            version: Some("9.0.0".to_owned()),
            ..Updates::default()
        };
        assert_eq!(updates.offered(), Some("9.0.0"));
        updates.status = UpdateStatus::Error;
        assert_eq!(updates.offered(), Some("9.0.0"));
        updates.status = UpdateStatus::Downloading;
        assert_eq!(updates.offered(), None);
        assert_eq!(updates.share(), None);
        (updates.downloaded, updates.total) = (50, Some(200));
        assert_eq!(updates.share(), Some(0.25));
    }
}
