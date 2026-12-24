//! What a disk reports about itself.

use crate::components::{
    Button, ButtonVariant, DIALOG_SM, DialogFrame, Modal, Notice, NoticeTone, NoticeVariant, Stat,
    StatLayout, control, dialog_actions, dialog_body, dialog_content, open_modal, stat_list,
};
use crate::format::{ago_of, bytes, count, ltr, percent};
use crate::i18n::{t, t_with};
use crate::theme::{FS_META, tokens};
use dustbunny_core::disk_health::{DiskHealth, HealthStatus};
use gpui::{
    App, AppContext as _, Context, FontWeight, IntoElement, Render, SharedString, Window, div,
    prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;

fn status_label(status: HealthStatus, cx: &App) -> SharedString {
    t(
        cx,
        match status {
            HealthStatus::Failing => "home.healthFailing",
            HealthStatus::Warning => "home.healthWarning",
            _ => "home.healthVerified",
        },
    )
}

fn temperature(health: &DiskHealth, cx: &App) -> Option<SharedString> {
    let degrees = health.temperature_c?;
    Some(t_with(
        cx,
        "home.healthTemp",
        &[("temp", &degrees.to_string())],
    ))
}

/// The status chip, which opens the full report. A disk that says nothing has
/// no chip.
pub fn chip(
    health: &DiskHealth,
    disk: &SharedString,
    vitals: bool,
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let colors = tokens(cx).clone();
    let (dot, ink) = match health.status {
        HealthStatus::Unavailable => return None,
        HealthStatus::Failing => (colors.negative, colors.negative),
        HealthStatus::Warning => (colors.warning_mark, colors.warning),
        HealthStatus::Verified => (colors.positive, colors.text_soft),
    };
    let label = status_label(health.status, cx);
    let vitals = temperature(health, cx).filter(|_| vitals);
    let (health, disk) = (health.clone(), disk.clone());
    Some(
        control(
            SharedString::from(format!("health-{}", health.disk_id)),
            None,
            cx,
        )
        .accessibility_label(t_with(
            cx,
            "home.healthDetailsAction",
            &[("status", &label)],
        ))
        .flex_row_dir(cx)
        .gap(px(6.))
        .h(px(22.))
        .px(px(10.))
        .rounded_full()
        .bg(colors.control_bg)
        .hover(|style| style.bg(colors.control_bg_hover))
        .text_size(FS_META)
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .child(div().flex_none().size(px(6.)).rounded_full().bg(dot))
        .child(label)
        .children(vitals.map(|vitals| {
            div()
                .font_weight(FontWeight::NORMAL)
                .text_color(colors.muted)
                .child(format!("· {vitals}"))
        }))
        .on_click(move |_, window, cx| {
            let (health, disk) = (health.clone(), disk.clone());
            let report = cx.new(|_| HealthReport { health, disk });
            open_modal(report, window, cx);
        }),
    )
}

struct HealthReport {
    health: DiskHealth,
    disk: SharedString,
}

impl HealthReport {
    fn stats(&self, cx: &App) -> Vec<Stat> {
        let health = &self.health;
        let stat = |label: &str, value: SharedString| Stat {
            label: t(cx, label),
            value,
            ..Stat::default()
        };
        [
            temperature(health, cx).map(|value| stat("home.healthTempLabel", value)),
            health.wear_used_pct.map(|wear| {
                let value = t_with(
                    cx,
                    "home.healthWearValue",
                    &[("percent", &wear.to_string())],
                );
                stat("home.healthWearLabel", value)
            }),
            health.available_spare_pct.map(|spare| {
                stat(
                    "home.healthSpareLabel",
                    percent(f64::from(spare) / 100., 0).into(),
                )
            }),
            health
                .data_written_bytes
                .filter(|written| *written > 0)
                .map(|written| stat("home.healthWrittenLabel", bytes(written).into())),
            health.power_on_hours.map(|hours| {
                let value = t_with(cx, "home.healthHoursValue", &[("hours", &count(hours))]);
                stat("home.healthHoursLabel", value)
            }),
            (!health.disk_id.is_empty())
                .then(|| stat("home.healthDeviceLabel", ltr(&health.disk_id).into())),
            (!health.checked_at.is_empty()).then(|| {
                stat(
                    "home.healthCheckedLabel",
                    ago_of(&health.checked_at, cx).into(),
                )
            }),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

impl Modal for HealthReport {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        DialogFrame {
            description: Some(self.disk.clone()),
            width: DIALOG_SM,
            ..DialogFrame::new(t(cx, "home.healthTitle"))
        }
    }
}

impl Render for HealthReport {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.health.status;
        let (tone, mark, body) = match status {
            HealthStatus::Failing => (
                NoticeTone::Danger,
                "warning-circle-bold",
                "home.healthBackupHint",
            ),
            HealthStatus::Warning => (
                NoticeTone::Warning,
                "warning-circle-bold",
                "home.healthBackupHint",
            ),
            _ => (
                NoticeTone::Positive,
                "check-circle-bold",
                "home.healthVerifiedHint",
            ),
        };
        dialog_content()
            .child(
                dialog_body()
                    .gap(px(16.))
                    .child(
                        Notice::new(NoticeVariant::Inline, tone)
                            .icon(mark)
                            .title(Some(status_label(status, cx)))
                            .body(Some(t(cx, body))),
                    )
                    .child(stat_list(self.stats(cx), StatLayout::Rows, cx)),
            )
            .child(
                dialog_actions(cx).child(
                    Button::new("close", t(cx, "common.close"))
                        .variant(ButtonVariant::Primary)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};

    #[gpui::test]
    fn the_close_button_stays_inside_the_dialog(cx: &mut TestAppContext) {
        let paths = crate::app::tests::launch("health", Default::default(), cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        let window = cx.windows()[0];
        let mut cx = VisualTestContext::from_window(window, cx);
        cx.update(|window, cx| {
            let health = DiskHealth {
                disk_id: "disk0".into(),
                status: HealthStatus::Verified,
                temperature_c: Some(37),
                wear_used_pct: Some(2),
                available_spare_pct: Some(100),
                data_written_bytes: Some(1),
                power_on_hours: Some(1),
                critical_warning: false,
                source: String::new(),
                checked_at: String::new(),
            };
            let report = cx.new(|_| HealthReport {
                health,
                disk: "Disk".into(),
            });
            open_modal(report, window, cx);
        });
        cx.run_until_parked();
        let dialog = cx.debug_bounds("dialog-frame").unwrap();
        let close = cx.debug_bounds("close").unwrap();
        assert!(close.bottom() <= dialog.bottom(), "{close:?} in {dialog:?}");
        std::fs::remove_dir_all(&paths.root).unwrap();
    }
}
