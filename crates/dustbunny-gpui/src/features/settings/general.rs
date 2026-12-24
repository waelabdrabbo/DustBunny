//! General and Scanning.

use super::{Busy, DISK_GB, DISK_PCT, GROWTH_GB, NUMBERS, SettingsDialog};
use crate::components::{
    Button, ButtonVariant, FormField, IconButton, Segment, SegmentedControl, Select, SelectOption,
    SettingsGroup, SettingsRow, TagTone, TextField, control, field_hint, form_error, spinner, tag,
};
use crate::features::scan::explorer::ChartPrefs;
use crate::format::ltr;
use crate::i18n::{self, Locale, t};
use crate::menus;
use crate::services::access::open_privacy_settings;
use crate::services::alerts::send_test_notification;
use crate::services::{autostart, hotkey, shell_integration, tray};
use crate::store::{settings, store};
use crate::theme::{self, FONT_MONO, FS_BODY, FS_META, RADIUS_SM, tokens};
use dustbunny_core::settings::{ChartKind, Theme};
use gpui::{
    AnyElement, App, Context, FocusHandle, FontWeight, IntoElement, Keystroke, SharedString,
    Subscription, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;

/// Listens for the keys of a new global shortcut.
pub(super) struct Recorder {
    focus: FocusHandle,
    keys: Option<Subscription>,
    error: Option<SharedString>,
}

impl Recorder {
    pub fn new(cx: &App) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            keys: None,
            error: None,
        }
    }

    pub fn stop(&mut self) {
        self.keys = None;
    }
}

/// The chord a keystroke records, or `None` without a modifier.
fn recorded(keys: &Keystroke) -> Option<String> {
    let held = &keys.modifiers;
    let mut parts: Vec<&str> = [
        (held.platform, "CommandOrControl"),
        (held.control, "Control"),
        (held.alt, "Alt"),
        (held.shift, "Shift"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect();
    if parts.is_empty() {
        return None;
    }
    parts.push(&keys.key);
    Some(parts.join("+"))
}

/// A saved chord the way the platform writes it.
fn chord_text(chord: &str) -> String {
    let (mut command, mut control, mut alt, mut shift, mut key) = (false, false, false, false, "");
    for part in chord.split('+').map(str::trim).filter(|it| !it.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "commandorcontrol" | "cmdorctrl" | "cmd" | "command" | "meta" | "super" => {
                command = true;
            }
            "control" | "ctrl" => control = true,
            "alt" | "option" | "opt" => alt = true,
            "shift" => shift = true,
            _ => key = part,
        }
    }
    let named = if cfg!(target_os = "macos") {
        [(control, "⌃"), (alt, "⌥"), (shift, "⇧"), (command, "⌘")]
    } else {
        [
            (command || control, "Ctrl+"),
            (alt, "Alt+"),
            (shift, "Shift+"),
            (false, ""),
        ]
    };
    let held: String = named
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
    held + key
}

impl SettingsDialog {
    pub(super) fn number(&self, at: usize, disabled: bool, cx: &App) -> impl IntoElement + use<> {
        let label = t(cx, NUMBERS[at].label);
        div().flex_1().min_w_0().child(
            FormField::new(label.clone())
                .child(TextField::new(&self.numbers[at], label).disabled(disabled)),
        )
    }

    fn choose_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.change(move |settings| settings.theme = theme, cx);
        cx.defer(move |cx| theme::set_theme(theme, cx));
    }

    fn choose_locale(&mut self, locale: &'static str, cx: &mut Context<Self>) {
        let theme = settings(cx).theme;
        self.change(
            move |settings| settings.locale = Some(locale.to_owned()),
            cx,
        );
        cx.defer(move |cx| {
            i18n::set_locale(Some(locale), cx);
            // The theme holds the interface font, which follows the language.
            theme::set_theme(theme, cx);
            menus::install(cx);
            cx.refresh_windows();
        });
    }

    fn set_shell(&mut self, on: bool, cx: &mut Context<Self>) {
        self.run(
            (Busy::Shell, "shell", "errors.generic"),
            move |app| {
                let status = shell_integration::set_enabled(on)?;
                app.update_settings(|settings| settings.os_context_menu_enabled = status.enabled)?;
                Ok(status)
            },
            |this, status, cx| {
                this.shell.put(status);
                store(cx).update(cx, |store, cx| store.refresh_settings(cx));
            },
            cx,
        );
    }

    fn set_autostart(&mut self, on: bool, cx: &mut Context<Self>) {
        self.run(
            (Busy::Autostart, "autostart", "errors.generic"),
            move |app| autostart::set(app, on),
            |this, applied, cx| {
                this.autostart.put(applied);
                store(cx).update(cx, |store, cx| store.refresh_settings(cx));
            },
            cx,
        );
    }

    fn record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recorder.error = None;
        cx.notify();
        if self.recorder.keys.take().is_some() {
            return;
        }
        window.focus(&self.recorder.focus, cx);
        let this = cx.weak_entity();
        self.recorder.keys = Some(cx.intercept_keystrokes(move |event, _, cx| {
            cx.stop_propagation();
            let keys = event.keystroke.clone();
            let this = this.clone();
            // The listener is dropped by the answer, so it must return first.
            cx.defer(move |cx| {
                let _ = this.update(cx, |this, cx| this.heard_keys(&keys, cx));
            });
        }));
    }

    fn heard_keys(&mut self, keys: &Keystroke, cx: &mut Context<Self>) {
        cx.notify();
        if keys.key == "escape" {
            return self.recorder.stop();
        }
        match recorded(keys) {
            Some(chord) => self.set_shortcut(Some(chord), cx),
            None => self.recorder.error = Some(t(cx, "settings.shortcutNeedsModifier")),
        }
    }

    fn set_shortcut(&mut self, chord: Option<String>, cx: &mut Context<Self>) {
        self.recorder.stop();
        let status = hotkey::apply_shortcut(&crate::store::services(cx), chord);
        self.recorder.error = status.error.map(Into::into);
        if self.recorder.error.is_none() {
            self.change(
                move |settings| settings.global_search_shortcut = status.chord,
                cx,
            );
        }
        cx.notify();
    }

    fn shortcut_row(&self, window: &Window, cx: &mut Context<Self>) -> SettingsRow {
        let colors = tokens(cx).clone();
        let status = hotkey::current_status(settings(cx).global_search_shortcut.clone());
        let recording = self.recorder.keys.is_some();
        let chord = status.chord.as_deref().map(chord_text);
        let notes = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .when(!status.supported, |this| {
                let Some(command) = status.launch_command.clone() else {
                    return this.child(field_hint(t(cx, "settings.shortcutUnsupported"), cx));
                };
                this.child(field_hint(t(cx, "settings.shortcutUseDesktop"), cx))
                    .child(
                        div()
                            .font_family(FONT_MONO)
                            .text_size(FS_META)
                            .child(ltr(command)),
                    )
            })
            .children(self.recorder.error.clone().map(|text| form_error(text, cx)));
        let (text, strong) = match &chord {
            _ if recording => (t(cx, "settings.shortcutPressKeys"), false),
            Some(chord) => (SharedString::from(ltr(chord)), true),
            None => (t(cx, "settings.shortcutUnset"), false),
        };
        let recorder = control("shortcut-recorder", Some(&self.recorder.focus), cx)
            .accessibility_label(text.clone())
            .disabled(!status.supported)
            .min_w(px(200.))
            .h(px(32.))
            .px(px(10.))
            .flex_row_dir(cx)
            .justify_start()
            .rounded(RADIUS_SM)
            .bg(if recording {
                colors.active
            } else {
                colors.control_bg
            })
            .text_size(if strong { FS_BODY } else { FS_META })
            .text_color(if recording || strong {
                colors.text
            } else {
                colors.muted
            })
            .when(strong, |this| this.font_weight(FontWeight::SEMIBOLD))
            .when(!status.supported, |this| this.opacity(0.55))
            .on_click(cx.listener(|this, _, window, cx| this.record(window, cx)))
            .child(text);
        let _ = window;
        SettingsRow::new(t(cx, "settings.globalShortcutLabel"))
            .hint(t(cx, "settings.globalShortcutHint"))
            .note(notes)
            .child(
                div()
                    .id("shortcut")
                    .flex_none()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .when(recording, |this| {
                        this.on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.recorder.stop();
                            cx.notify();
                        }))
                    })
                    .child(recorder)
                    .when(chord.is_some(), |this| {
                        this.child(
                            Button::new("shortcut-clear", t(cx, "common.clear"))
                                .variant(ButtonVariant::Ghost)
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_shortcut(None, cx);
                                })),
                        )
                    }),
            )
    }

    fn appearance(&self, cx: &mut Context<Self>) -> SettingsGroup {
        let this = cx.weak_entity();
        let theme = SegmentedControl::new(
            "theme",
            t(cx, "settings.theme"),
            settings(cx).theme,
            [
                Segment::new(Theme::System, t(cx, "settings.system")),
                Segment::new(Theme::Dark, t(cx, "settings.dark")),
                Segment::new(Theme::Light, t(cx, "settings.light")),
            ],
            move |theme, _, cx| {
                let _ = this.update(cx, |this, cx| this.choose_theme(theme, cx));
            },
        );
        let this = cx.weak_entity();
        let language = Select::new(
            "language",
            t(cx, "settings.language"),
            cx.global::<Locale>().code(),
            [
                SelectOption::new("en", "English"),
                SelectOption::new("ar", "Arabic — العربية"),
            ],
            move |locale, _, cx| {
                let _ = this.update(cx, |this, cx| this.choose_locale(locale, cx));
            },
        );
        let this = cx.weak_entity();
        let chart = SegmentedControl::new(
            "default-chart",
            t(cx, "settings.defaultChart"),
            settings(cx).chart,
            [
                Segment::new(ChartKind::Sunburst, t(cx, "chart.sunburst")),
                Segment::new(ChartKind::Treemap, t(cx, "chart.treemap")),
                Segment::new(ChartKind::Table, t(cx, "chart.tableView")),
                Segment::new(ChartKind::Columns, t(cx, "chart.columnsView")),
            ],
            move |chart, _, cx| {
                ChartPrefs::show(chart, cx);
                let _ = this.update(cx, |this, cx| {
                    this.change(move |settings| settings.chart = chart, cx);
                });
            },
        );
        let hint = format!(
            "{} {}",
            t(cx, "settings.languageHint"),
            t(cx, "settings.localeFormatHint")
        );
        SettingsGroup::new(t(cx, "settings.appearance"))
            .child(SettingsRow::new(t(cx, "settings.theme")).child(theme))
            .child(
                SettingsRow::new(t(cx, "settings.language"))
                    .hint(hint)
                    .child(wide_select(language)),
            )
            .child(SettingsRow::new(t(cx, "settings.defaultChart")).child(chart))
    }

    fn integration(&self, window: &Window, cx: &mut Context<Self>) -> SettingsGroup {
        let shell = self.shell.data.as_deref();
        let on = shell.map_or(settings(cx).os_context_menu_enabled, |shell| shell.enabled);
        let hint: SharedString = match shell {
            Some(shell) => format!("{} · {}", shell.platform_label, shell.detail).into(),
            None => t(cx, "settings.contextMenuHint"),
        };
        let disabled =
            self.busy.contains(&Busy::Shell) || shell.is_some_and(|shell| !shell.supported);
        let mut row = SettingsRow::new(t(cx, "settings.contextMenuLabel")).hint(hint);
        if let Some(note) = self.note("shell", cx) {
            row = row.note(note);
        }
        SettingsGroup::new(t(cx, "settings.integrationTitle"))
            .child(
                row.child(
                    self.switch("settings.contextMenuLabel", on, cx, Self::set_shell)
                        .disabled(disabled),
                ),
            )
            .child(self.shortcut_row(window, cx))
    }

    fn tray(&self, cx: &mut Context<Self>) -> SettingsGroup {
        let saved = settings(cx).clone();
        let tray = saved.tray_enabled;
        let settled = self.save != super::SaveState::Saving;
        let toggling = self.busy.contains(&Busy::Autostart);
        let mut tray_row =
            SettingsRow::new(t(cx, "settings.trayEnabled")).hint(t(cx, "settings.trayEnabledHint"));
        if tray && settled && !tray::status() {
            tray_row = tray_row.note(form_error(t(cx, "settings.trayUnavailable"), cx));
        }
        let mut login_row = SettingsRow::new(t(cx, "settings.launchAtLogin"))
            .subdued(!tray)
            .hint(t(
                cx,
                if tray {
                    "settings.launchAtLoginHint"
                } else {
                    "settings.launchAtLoginNeedsTray"
                },
            ));
        if let Some(note) = self.note("autostart", cx) {
            login_row = login_row.note(note);
        } else if saved.launch_at_login
            && tray
            && settled
            && !toggling
            && self.autostart.data.as_deref() == Some(&false)
        {
            login_row = login_row.note(form_error(t(cx, "settings.autostartUnavailable"), cx));
        }
        let alerts = saved.low_disk_alert_enabled;
        let low_disk = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(12.))
            .pt(px(12.))
            .child(
                div()
                    .w_full()
                    .flex_row_dir(cx)
                    .gap(px(12.))
                    .child(self.number(DISK_PCT, !alerts, cx))
                    .child(self.number(DISK_GB, !alerts, cx)),
            )
            .child(field_hint(t(cx, "settings.lowDiskThresholdsHint"), cx).mt(px(-6.)))
            .child(
                Button::new("test-notification", t(cx, "settings.sendTestNotification"))
                    .small()
                    .loading(self.busy.contains(&Busy::Notify))
                    .disabled(!alerts)
                    .on_click(cx.listener(|this, _, _, cx| this.test_notification(cx))),
            )
            .children(self.note("notify", cx));
        let growth = saved.growth_alert_enabled;
        let growth_fields = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .pt(px(12.))
            .child(
                div()
                    .flex_row_dir(cx)
                    .gap(px(12.))
                    .child(self.number(GROWTH_GB, !growth, cx))
                    .child(div().flex_1()),
            )
            .child(field_hint(t(cx, "settings.growthAlertThresholdsHint"), cx).mt(px(-6.)));
        let this = cx.weak_entity();
        let reminder = Select::new(
            "cleanup-reminder",
            t(cx, "settings.cleanupReminder"),
            saved.maintenance_reminder_days,
            [
                SelectOption::new(0, t(cx, "settings.reminderOff")),
                SelectOption::new(7, t(cx, "settings.reminderWeekly")),
                SelectOption::new(14, t(cx, "settings.reminderBiweekly")),
                SelectOption::new(30, t(cx, "settings.reminderMonthly")),
            ],
            move |days, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.change(
                        move |settings| settings.maintenance_reminder_days = days,
                        cx,
                    );
                });
            },
        );
        SettingsGroup::new(t(cx, "settings.traySectionTitle"))
            .child(tray_row.child(
                self.switch("settings.trayEnabled", tray, cx, |this, on, cx| {
                    this.change(move |settings| settings.tray_enabled = on, cx)
                }),
            ))
            .child(
                login_row.child(
                    self.switch(
                        "settings.launchAtLogin",
                        saved.launch_at_login,
                        cx,
                        Self::set_autostart,
                    )
                    .disabled(!tray || toggling),
                ),
            )
            .child(
                SettingsRow::new(t(cx, "settings.diskHealth"))
                    .hint(t(cx, "settings.diskHealthHint"))
                    .child(self.switch(
                        "settings.diskHealth",
                        saved.disk_health_enabled,
                        cx,
                        |this, on, cx| {
                            this.change(move |settings| settings.disk_health_enabled = on, cx);
                        },
                    )),
            )
            .child(
                SettingsRow::new(t(cx, "settings.lowDiskAlerts"))
                    .note(low_disk)
                    .child(
                        self.switch("settings.lowDiskAlerts", alerts, cx, |this, on, cx| {
                            this.change(move |settings| settings.low_disk_alert_enabled = on, cx);
                        }),
                    ),
            )
            .child(
                SettingsRow::new(t(cx, "settings.growthAlerts"))
                    .hint(t(cx, "settings.growthAlertsHint"))
                    .note(growth_fields)
                    .child(
                        self.switch("settings.growthAlerts", growth, cx, |this, on, cx| {
                            this.change(move |settings| settings.growth_alert_enabled = on, cx);
                        }),
                    ),
            )
            .child(
                SettingsRow::new(t(cx, "settings.cleanupReminder"))
                    .hint(t(cx, "settings.cleanupReminderHint"))
                    .child(wide_select(reminder)),
            )
    }

    fn test_notification(&mut self, cx: &mut Context<Self>) {
        self.run(
            (Busy::Notify, "notify", "settings.testNotificationFailed"),
            send_test_notification,
            |this, (), cx| {
                let sent =
                    crate::components::Message::new(crate::components::FeedbackTone::Success)
                        .text(t(cx, "settings.testNotificationSent"));
                this.feedback
                    .update(cx, |feedback, cx| feedback.notify(None, sent, cx));
            },
            cx,
        );
    }

    pub(super) fn general(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            self.appearance(cx).into_any_element(),
            self.integration(window, cx).into_any_element(),
            self.tray(cx).into_any_element(),
        ]
    }

    pub(super) fn scanning(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut groups = vec![
            SettingsGroup::new(t(cx, "settings.scanOptions"))
                .child(self.fields.clone())
                .into_any_element(),
        ];
        if cfg!(target_os = "macos") {
            groups.push(self.access(cx).into_any_element());
        }
        groups
    }

    fn access(&self, cx: &mut Context<Self>) -> SettingsGroup {
        let access = &store(cx).read(cx).shared.access;
        let (allowed, loading, first) = (
            access.data.as_ref().and_then(|data| data.full_disk_access),
            access.is_loading(),
            access.is_waiting(),
        );
        let (key, tone) = match allowed {
            _ if first => ("common.loading", TagTone::Quiet),
            Some(true) => ("access.statusGranted", TagTone::Live),
            Some(false) => ("access.statusDenied", TagTone::Warning),
            None => ("access.statusUnknown", TagTone::Quiet),
        };
        let denied = allowed == Some(false);
        let mut row = SettingsRow::new(t(cx, "access.statusLabel"))
            .tag(tag(t(cx, key), tone, cx))
            .hint(t(cx, "access.relaunchHint"));
        if let Some(note) = self.note("access", cx) {
            row = row.note(note);
        }
        let check = if loading {
            spinner(px(14.), tokens(cx).muted)
        } else {
            IconButton::new(
                "access-check",
                "arrows-clockwise-bold",
                t(cx, "access.checkAgain"),
            )
            .small()
            .on_click(|_, _, cx| store(cx).update(cx, |store, cx| store.load_access(cx)))
            .into_any_element()
        };
        SettingsGroup::new(t(cx, "access.settingsTitle")).child(
            row.child(
                div()
                    .flex_none()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Button::new("access-open", t(cx, "access.openSettings"))
                            .variant(if denied {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Default
                            })
                            .small()
                            .on_click(cx.listener(|_, _, _, cx| {
                                crate::store::call(
                                    cx,
                                    |_| open_privacy_settings(),
                                    |this: &mut Self, result, cx| {
                                        if let Err(error) = result {
                                            let text = error.message;
                                            this.tell("access", "access.openError", text, cx);
                                        }
                                    },
                                );
                            })),
                    )
                    .child(
                        Button::new("access-relaunch", t(cx, "access.relaunch"))
                            .variant(if denied {
                                ButtonVariant::Ghost
                            } else {
                                ButtonVariant::Default
                            })
                            .small()
                            .on_click(|_, _, cx| cx.defer(|cx| cx.restart())),
                    )
                    .child(
                        div()
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(check),
                    ),
            ),
        )
    }
}

fn wide_select(select: impl IntoElement) -> impl IntoElement {
    div().flex_none().w(px(210.)).child(select)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recorded_chord_needs_a_modifier_and_is_one_the_app_can_register() {
        let keys = |text| Keystroke::parse(text).unwrap();
        assert_eq!(recorded(&keys("k")), None);
        for (typed, saved) in [
            ("cmd-shift-k", "CommandOrControl+Shift+K"),
            ("alt-space", "Alt+Space"),
            ("ctrl-/", "Control+/"),
        ] {
            let chord = recorded(&keys(typed)).unwrap();
            let chord = dustbunny_core::settings::normalize_shortcut_chord(&chord).unwrap();
            if cfg!(target_os = "macos") || !typed.starts_with("cmd") {
                assert_eq!(chord, saved);
            }
        }
    }

    #[test]
    fn a_chord_reads_the_way_the_platform_writes_it() {
        let text = chord_text("CommandOrControl+Alt+Shift+K");
        if cfg!(target_os = "macos") {
            assert_eq!(text, "⌥⇧⌘K");
        } else {
            assert_eq!(text, "Ctrl+Alt+Shift+K");
        }
    }
}
