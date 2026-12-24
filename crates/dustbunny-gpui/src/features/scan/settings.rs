//! The scanning options, reachable where a scan starts.

use crate::components::{
    Button, ButtonVariant, DialogFrame, Feedback, IconButton, Modal, Switch, TextField, control,
    dialog_actions, dialog_body, field_hint, form_error, icon, open_modal,
};
use crate::i18n::{t, t_with};
use crate::store::{failed, pick, settings, store};
use crate::theme::{FS_BODY, FS_META, FS_MICRO, RADIUS_SM, tokens};
use dustbunny_core::settings::Settings;
use gpui::{
    App, AppContext as _, Context, Entity, FontWeight, IntoElement, Render, Role, SharedString,
    Subscription, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;

const PRESETS: [&str; 5] = ["node_modules", ".git", "target", ".venv", "*.log"];

fn matches_preset(pattern: &str, preset: &str) -> bool {
    pattern == preset
        || pattern
            .strip_prefix("**/")
            .is_some_and(|rest| rest == preset || rest.strip_suffix("/**") == Some(preset))
}

fn is_folder(pattern: &str) -> bool {
    let bytes = pattern.as_bytes();
    pattern.starts_with('/')
        || pattern.starts_with("~/")
        || (bytes.len() > 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\'))
}

/// The scanning options shared by this dialog and Settings.
pub struct ScanFields {
    pub draft: Settings,
    /// Drawn as the rows of a settings card.
    card: bool,
    pattern: Entity<InputState>,
    error: Option<SharedString>,
    _typed: Subscription,
}

impl ScanFields {
    pub fn new(card: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t(cx, "settings.excludePlaceholder");
        let pattern = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let _typed =
            cx.subscribe_in(
                &pattern,
                window,
                |this: &mut Self, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.commit(window, cx),
                    InputEvent::Change => {
                        this.error = None;
                        cx.notify();
                    }
                    _ => {}
                },
            );
        Self {
            draft: settings(cx).clone(),
            card,
            pattern,
            error: None,
            _typed,
        }
    }

    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.pattern.read(cx).value();
        if self.add(typed.trim(), cx) {
            self.pattern
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn add(&mut self, pattern: &str, cx: &mut Context<Self>) -> bool {
        cx.notify();
        if pattern.is_empty() {
            return false;
        }
        if globset::Glob::new(pattern).is_err() {
            self.error = Some(t(cx, "settings.excludeInvalidPattern"));
            return false;
        }
        self.error = None;
        if !self.draft.exclude_patterns.iter().any(|it| it == pattern) {
            self.draft.exclude_patterns.push(pattern.to_owned());
        }
        true
    }

    fn toggle_preset(&mut self, preset: &str, cx: &mut Context<Self>) {
        let patterns = &mut self.draft.exclude_patterns;
        let before = patterns.len();
        patterns.retain(|pattern| !matches_preset(pattern, preset));
        if patterns.len() == before {
            patterns.push(preset.to_owned());
        }
        self.error = None;
        cx.notify();
    }

    fn pick_folder(&mut self, cx: &mut Context<Self>) {
        let picked = pick(t(cx, "settings.excludeAddFolder"), true, cx);
        cx.spawn(async move |this, cx| {
            if let Ok(Some(folder)) = picked.await {
                let _ = this.update(cx, |this, cx| this.add(&folder.display().to_string(), cx));
            }
        })
        .detach();
    }

    fn switch(
        &self,
        key: &'static str,
        checked: bool,
        set: fn(&mut Settings, bool),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let label = t(cx, key);
        let this = cx.weak_entity();
        div()
            .flex_row_dir(cx)
            .items_center()
            .justify_between()
            .gap(px(16.))
            .min_h(px(32.))
            .when(self.card, |this| {
                this.px(px(16.)).py(px(14.)).font_weight(FontWeight::MEDIUM)
            })
            .text_size(FS_BODY)
            .child(label.clone())
            .child(
                Switch::new(key, label, checked).on_change(move |checked, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        set(&mut this.draft, checked);
                        cx.notify();
                    });
                }),
            )
    }

    fn preset(&self, preset: &'static str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut patterns = self.draft.exclude_patterns.iter();
        let active = patterns.any(|pattern| matches_preset(pattern, preset));
        let colors = tokens(cx).clone();
        let ink = if active {
            colors.text
        } else {
            colors.text_soft
        };
        control(preset, None, cx)
            .accessibility_label(preset)
            .aria_toggled(active.into())
            .h(px(24.))
            .px(px(10.))
            .gap(px(4.))
            .rounded_full()
            .bg(if active {
                colors.row_selected
            } else {
                colors.control_bg
            })
            .text_size(FS_MICRO)
            .text_color(ink)
            .hover(|style| style.bg(colors.control_bg_hover))
            .when(active, |this| {
                this.child(icon("check-bold", px(12.), colors.text))
            })
            .child(preset)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_preset(preset, cx)))
    }

    fn pattern_row(&self, pattern: &str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let mark = if is_folder(pattern) {
            "folder-bold"
        } else {
            "funnel-simple-bold"
        };
        let target = pattern.to_owned();
        let label = t_with(cx, "settings.excludeRemove", &[("pattern", pattern)]);
        div()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .px(px(10.))
            .py(px(4.))
            .child(icon(mark, px(14.), colors.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(FS_META)
                    .child(crate::format::ltr(pattern)),
            )
            .child(
                IconButton::new(SharedString::from(target.clone()), "x-bold", label)
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.draft.exclude_patterns.retain(|it| *it != target);
                        cx.notify();
                    })),
            )
    }
}

impl Render for ScanFields {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draft = &self.draft;
        let (hidden, cross, live) = (
            draft.include_hidden,
            draft.cross_filesystems,
            draft.live_updates,
        );
        let typed = !self.pattern.read(cx).value().trim().is_empty();
        let presets: Vec<_> = PRESETS
            .map(|preset| self.preset(preset, cx).into_any_element())
            .into();
        let rows: Vec<_> = self
            .draft
            .exclude_patterns
            .iter()
            .map(|pattern| self.pattern_row(pattern, cx).into_any_element())
            .collect();
        let patterns = t(cx, "settings.excludePatterns");
        let card = self.card;
        div()
            .flex()
            .flex_col()
            .when(!card, |this| this.gap(px(8.)))
            .child(self.switch(
                "settings.includeHidden",
                hidden,
                |draft, on| draft.include_hidden = on,
                cx,
            ))
            .child(self.switch(
                "settings.crossFilesystems",
                cross,
                |draft, on| draft.cross_filesystems = on,
                cx,
            ))
            .child(self.switch(
                "settings.liveUpdates",
                live,
                |draft, on| draft.live_updates = on,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .map(|this| {
                        if card {
                            this.px(px(16.)).py(px(14.))
                        } else {
                            this.mt(px(8.))
                        }
                    })
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .justify_between()
                            .text_size(FS_BODY)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .when(card, |this| this.font_weight(FontWeight::MEDIUM))
                                    .child(patterns.clone())
                                    .when(card, |this| {
                                        this.child(
                                            field_hint(t(cx, "settings.excludeHint"), cx)
                                                .font_weight(FontWeight::NORMAL),
                                        )
                                    }),
                            )
                            .child(
                                IconButton::new(
                                    "exclude-folder",
                                    "folder-plus-bold",
                                    t(cx, "settings.excludeAddFolder"),
                                )
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| this.pick_folder(cx))),
                            ),
                    )
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .flex_wrap()
                            .gap(px(6.))
                            .id("exclude-presets")
                            .role(Role::Group)
                            .aria_label(t(cx, "settings.excludePresetsLabel"))
                            .children(presets),
                    )
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(TextField::new(&self.pattern, patterns)),
                            )
                            .child(
                                Button::new("exclude-add", t(cx, "settings.excludeAdd"))
                                    .small()
                                    .disabled(!typed)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.commit(window, cx)),
                                    ),
                            ),
                    )
                    .children(self.error.clone().map(|error| form_error(error, cx)))
                    .when(!rows.is_empty(), |this| {
                        this.child(
                            div()
                                .id("exclude-list")
                                .max_h(px(180.))
                                .overflow_y_scrollbar()
                                .py(px(4.))
                                .rounded(RADIUS_SM)
                                .bg(tokens(cx).surface_sunken)
                                .children(rows),
                        )
                    }),
            )
    }
}

pub struct ScanSettingsDialog {
    fields: Entity<ScanFields>,
    feedback: Entity<Feedback>,
    saving: bool,
}

pub fn open(window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|cx| ScanSettingsDialog {
        fields: cx.new(|cx| ScanFields::new(false, window, cx)),
        feedback: cx.new(|_| Feedback::default()),
        saving: false,
    });
    open_modal(dialog, window, cx);
}

impl ScanSettingsDialog {
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.saving = true;
        cx.notify();
        let draft = self.fields.read(cx).draft.clone();
        let saved = store(cx).update(cx, |store, cx| {
            store.change_settings(
                move |settings| {
                    settings.include_hidden = draft.include_hidden;
                    settings.cross_filesystems = draft.cross_filesystems;
                    settings.live_updates = draft.live_updates;
                    settings.exclude_patterns = draft.exclude_patterns;
                },
                cx,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            let saved = saved.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.saving = false;
                cx.notify();
                match saved {
                    Ok(()) => window.close_dialog(cx),
                    Err(error) => {
                        let message = failed(t(cx, "settings.saveError"), error.message);
                        this.feedback
                            .update(cx, |feedback, cx| feedback.notify(None, message, cx));
                    }
                }
            });
        })
        .detach();
    }
}

impl Modal for ScanSettingsDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        DialogFrame {
            width: px(520.),
            busy: self.saving,
            feedback: Some(self.feedback.clone()),
            ..DialogFrame::new(t(cx, "home.scanSettings"))
        }
    }
}

impl Render for ScanSettingsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .child(dialog_body().child(self.fields.clone()))
            .child(
                dialog_actions(cx)
                    .child(
                        Button::new("cancel", t(cx, "common.cancel"))
                            .variant(ButtonVariant::Ghost)
                            .disabled(self.saving)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("save", t(cx, "common.save"))
                            .variant(ButtonVariant::Primary)
                            .loading(self.saving)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_is_found_in_every_form_it_is_written() {
        for pattern in ["target", "**/target", "**/target/**"] {
            assert!(matches_preset(pattern, "target"));
        }
        assert!(!matches_preset("targets", "target"));
        assert!(is_folder("~/Movies") && is_folder(r"D:\Games"));
        assert!(!is_folder("*.log") && !is_folder("D:"));
    }
}
