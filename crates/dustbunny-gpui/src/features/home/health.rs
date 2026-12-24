//! What a disk reports about itself.

use crate::components::{
    Button, ButtonVariant, DIALOG_SM, DialogFrame, Modal, Notice, NoticeTone, NoticeVariant, Stat,
    StatLayout, control, dialog_actions, dialog_body, open_modal, stat_list,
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
        div()
            .child(
                dialog_body()
                    .flex()
                    .flex_col()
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
