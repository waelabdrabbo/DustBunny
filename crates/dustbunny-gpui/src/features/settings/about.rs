//! The version, its updates and who makes the app.

use super::SettingsDialog;
use crate::components::{
    Button, ButtonVariant, IconButton, SettingsGroup, SettingsRow, field_hint, form_error, icon,
    progress_bar,
};
use crate::format::{bytes, ltr};
use crate::i18n::{t, t_with};
use crate::services::open::open_url;
use crate::store::{call, settings, store};
use crate::theme::{FS_CARD, FS_META, FS_MICRO, RADIUS_MD, tokens};
use crate::updates::{UpdateStatus, Updates};
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, Role, SharedString, div, img, prelude::*, px,
    relative,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::scroll::ScrollableElement as _;

const AUTHOR: &str = "Wael Abdrabbo";
const PROFILE: &str = "github.com/waelabdrabbo";

impl SettingsDialog {
    fn identity(cx: &Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx);
        let strong = |text: String| {
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.text_soft)
                .child(text)
        };
        let platform = format!("{} · {}", std::env::consts::OS, std::env::consts::ARCH);
        div()
            .min_w_0()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(12.))
            .child(img("brand/app-mark-circle.png").flex_none().size(px(32.)))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(FS_CARD)
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(relative(1.25))
                            .child(t(cx, "app.name")),
                    )
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .text_size(FS_META)
                            .text_color(colors.muted)
                            .child(t(cx, "settings.version"))
                            .child(strong(dustbunny_core::APP_VERSION.to_owned()))
                            .child("·")
                            .child(t(cx, "settings.platform"))
                            .child(strong(ltr(platform))),
                    ),
            )
    }

    fn update_action(updates: &Updates, cx: &Context<Self>) -> impl IntoElement + use<> {
        let positive = tokens(cx).positive;
        let button = match updates.status {
            UpdateStatus::Downloading => None,
            UpdateStatus::Installed => Some(
                Button::new("update-restart", t(cx, "settings.restart"))
                    .variant(ButtonVariant::Primary)
                    .on_click(|_, _, cx| cx.defer(|cx| cx.restart())),
            ),
            status => Some(match updates.offered() {
                Some(version) => Button::new(
                    "update-install",
                    t_with(cx, "settings.updateTo", &[("version", version)]),
                )
                .variant(ButtonVariant::Primary)
                .on_click(|_, _, cx| store(cx).update(cx, |store, cx| store.install_update(cx))),
                None => Button::new("update-check", t(cx, "settings.checkUpdates"))
                    .loading(status == UpdateStatus::Checking)
                    .on_click(|_, _, cx| {
                        store(cx).update(cx, |store, cx| store.check_update(false, cx));
                    }),
            }),
        };
        div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(12.))
            .when(updates.status == UpdateStatus::UpToDate, |this| {
                let text = t(cx, "settings.upToDate");
                this.child(
                    div()
                        .id("up-to-date")
                        .role(Role::Status)
                        .aria_label(text.clone())
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(6.))
                        .text_size(FS_META)
                        .text_color(positive)
                        .child(icon("check-bold", px(14.), positive))
                        .child(text),
                )
            })
            .children(button.map(Button::small))
    }

    fn update_panel(updates: &Updates, cx: &Context<Self>) -> Option<AnyElement> {
        let colors = tokens(cx).clone();
        let title = |text: SharedString| {
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(8.))
                .text_size(FS_META)
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        };
        let named = |key, bare| match &updates.version {
            Some(version) => t_with(cx, key, &[("version", version)]),
            None => t(cx, bare),
        };
        let panel = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(12.))
            .rounded(RADIUS_MD)
            .bg(colors.surface_sunken);
        let panel = match updates.status {
            UpdateStatus::Downloading => {
                let of_total = updates.total.map(|total| {
                    let figures = format!("{} / {}", bytes(updates.downloaded), bytes(total));
                    format!("{} · ", ltr(figures))
                });
                let note = format!(
                    "{}{}",
                    of_total.unwrap_or_default(),
                    t(cx, "settings.downloadContinues")
                );
                panel
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .justify_between()
                            .gap(px(12.))
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(
                                title(named("settings.downloadingVersion", "settings.downloading"))
                                    .text_color(colors.text),
                            )
                            .child(updates.downloaded_text()),
                    )
                    .children(updates.share().map(|share| {
                        let label = t(cx, "settings.downloading");
                        progress_bar("update-progress", share as f32, label, cx)
                    }))
                    .child(
                        div()
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(note),
                    )
            }
            UpdateStatus::Installed => panel.child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .text_color(colors.positive)
                    .child(icon("check-bold", px(14.), colors.positive))
                    .child(title(named(
                        "settings.installedVersion",
                        "settings.installRestart",
                    ))),
            ),
            _ => {
                let version = updates.offered()?;
                panel
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(colors.info),
                            )
                            .child(title(t_with(
                                cx,
                                "settings.updateReady",
                                &[("version", version)],
                            ))),
                    )
                    .children(updates.notes.clone().map(|notes| {
                        field_hint(notes, cx)
                            .id("update-notes")
                            .line_height(relative(1.5))
                            .max_h(px(120.))
                            .overflow_y_scrollbar()
                    }))
            }
        };
        Some(panel.into_any_element())
    }

    pub(super) fn about(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let updates = store(cx).read(cx).updates.clone();
        let failure = (updates.status == UpdateStatus::Error).then(|| {
            let text = updates.error.clone().map(Into::into);
            form_error(text.unwrap_or_else(|| t(cx, "settings.updateError")), cx)
        });
        let version = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .px(px(16.))
            .py(px(14.))
            .child(
                div()
                    .flex_row_dir(cx)
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(Self::identity(cx))
                    .child(Self::update_action(&updates, cx)),
            )
            .children(failure)
            .children(Self::update_panel(&updates, cx));
        let mut author = SettingsRow::new(t_with(cx, "settings.developedBy", &[("name", AUTHOR)]))
            .hint(ltr(PROFILE));
        if let Some(note) = self.note("profile", cx) {
            author = author.note(note);
        }
        let profile = IconButton::new(
            "profile",
            "arrow-square-out-bold",
            t(cx, "settings.githubProfile"),
        )
        .small()
        .on_click(cx.listener(|_, _, _, cx| {
            call(
                cx,
                |_| open_url(&format!("https://{PROFILE}")),
                |this: &mut Self, result, cx| {
                    if let Err(error) = result {
                        this.tell("profile", "errors.generic", error.to_string(), cx);
                    }
                },
            );
        }));
        let auto = settings(cx).auto_update_check;
        vec![
            SettingsGroup::new(t(cx, "settings.aboutSection"))
                .footer(
                    field_hint(t(cx, "settings.privacy"), cx)
                        .line_height(relative(1.5))
                        .max_w(px(560.)),
                )
                .child(version)
                .child(
                    SettingsRow::new(t(cx, "settings.autoUpdate"))
                        .hint(t(cx, "settings.updateNote"))
                        .child(
                            self.switch("settings.autoUpdate", auto, cx, |this, on, cx| {
                                this.change(move |settings| settings.auto_update_check = on, cx);
                            }),
                        ),
                )
                .child(author.child(profile))
                .into_any_element(),
        ]
    }
}
