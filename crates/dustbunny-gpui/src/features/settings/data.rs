//! Cleanup & data, and the Dust Index.

use super::{
    Busy, KEEP_DAYS, KEEP_SCANS, SettingsDialog, folder_list, index_is_stale, index_stamp,
};
use crate::components::{
    Button, ButtonVariant, ConfirmRequest, IconButton, LiveState, Notice, NoticeTone,
    NoticeVariant, Segment, SegmentedControl, SettingsGroup, SettingsRow, confirm, field_hint,
    form_error, icon, live_mark, progress_bar, reveal_label, spinner, sr_status,
};
use crate::format::{ago_of, bytes, count, ltr};
use crate::i18n::{t, t_with};
use crate::services::alerts::now_unix;
use crate::services::history::history_clear;
use crate::services::index::{IndexStatus, index_build, index_clear};
use crate::services::open::reveal_path;
use crate::store::{call, copy_paths, pick, services, settings, store};
use crate::theme::{FONT_MONO, FS_MICRO, tokens};
use dustbunny_core::settings::DeleteMode;
use gpui::{AnyElement, Context, IntoElement, SharedString, Window, div, prelude::*, px};
use gpui_base::LogicalStyledExt as _;
use std::time::Duration;

/// A read-only fact with its glyph, name and value.
fn fact(
    glyph: &str,
    label: SharedString,
    value: String,
    cx: &Context<SettingsDialog>,
) -> gpui::Div {
    let colors = tokens(cx);
    div()
        .flex_1()
        .min_w_0()
        .flex_row_dir(cx)
        .items_start()
        .gap(px(10.))
        .text_size(FS_MICRO)
        .text_color(colors.muted)
        .child(icon(glyph, px(16.), colors.muted).mt(px(2.)))
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(label)
                .child(
                    div()
                        .truncate()
                        .font_family(FONT_MONO)
                        .text_color(colors.text)
                        .child(value),
                ),
        )
}

impl SettingsDialog {
    /// Asks for a folder and hands it on.
    fn add_folder(
        &mut self,
        title: &'static str,
        slot: &'static str,
        cx: &mut Context<Self>,
        add: fn(&mut Self, String, &mut Context<Self>),
    ) {
        let picked = pick(t(cx, title), true, cx);
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| match picked {
                Ok(Some(folder)) => add(this, folder.display().to_string(), cx),
                Ok(None) => {}
                Err(error) => this.tell(slot, "errors.generic", error, cx),
            });
        })
        .detach();
    }

    fn copy_data_dir(&mut self, path: String, cx: &mut Context<Self>) {
        copy_paths(&[path], cx);
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn clear_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sure = confirm(
            ConfirmRequest {
                title: t(cx, "settings.clearHistoryTitle"),
                message: t(cx, "settings.clearHistoryBody"),
                ok_label: t(cx, "settings.clearHistory"),
                danger: true,
            },
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if sure.await {
                let _ = this.update(cx, |this, cx| {
                    this.run(
                        (Busy::History, "history", "errors.generic"),
                        history_clear,
                        |this, _, cx| {
                            this.load_usage(cx);
                            store(cx).update(cx, |store, cx| store.load_history(cx));
                        },
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    fn safety(&self, cx: &mut Context<Self>) -> SettingsGroup {
        let this = cx.weak_entity();
        let mode = SegmentedControl::new(
            "delete-mode",
            t(cx, "settings.deleteMode"),
            settings(cx).delete_mode,
            [
                Segment::new(DeleteMode::Trash, t(cx, "settings.trash")),
                Segment::new(DeleteMode::Permanent, t(cx, "settings.permanent")),
            ],
            move |mode, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.change(move |settings| settings.delete_mode = mode, cx);
                });
            },
        );
        let paths = settings(cx).protect_user_paths.clone();
        let add = IconButton::new(
            "add-protected",
            "folder-plus-bold",
            t(cx, "settings.addProtectedPath"),
        )
        .small()
        .on_click(cx.listener(|this, _, _, cx| {
            this.add_folder(
                "settings.addProtectedPath",
                "protected",
                cx,
                |this, folder, cx| {
                    this.change(
                        move |settings| {
                            if !settings.protect_user_paths.contains(&folder) {
                                settings.protect_user_paths.push(folder);
                            }
                        },
                        cx,
                    );
                },
            );
        }));
        let list = folder_list(
            "protected-paths",
            &paths,
            (
                "settings.protectedPathsEmpty",
                "settings.removeProtectedPath",
            ),
            cx,
            |this, path, cx| {
                let path = path.to_owned();
                this.change(
                    move |settings| settings.protect_user_paths.retain(|it| *it != path),
                    cx,
                );
            },
        );
        SettingsGroup::new(t(cx, "settings.cleanup"))
            .child(
                SettingsRow::new(t(cx, "settings.deleteMode"))
                    .hint(t(cx, "settings.permanentWarning"))
                    .child(mode),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .pb(px(14.))
                    .child(
                        SettingsRow::new(t(cx, "settings.protectedPaths"))
                            .hint(t(cx, "settings.protectedPathsHint"))
                            .child(add),
                    )
                    .child(
                        div()
                            .px(px(16.))
                            .mt(px(-4.))
                            .children(self.note("protected", cx))
                            .child(list),
                    ),
            )
    }

    fn storage(&self, cx: &mut Context<Self>) -> SettingsGroup {
        let dir = services(cx).store.paths.root.display().to_string();
        let (copy, reveal) = (dir.clone(), dir.clone());
        let (glyph, label) = if self.copied {
            ("check-bold", t(cx, "common.pathCopied"))
        } else {
            ("copy-bold", t(cx, "shortcuts.copyPath"))
        };
        let usage = match self.usage.data.as_deref() {
            Some((records, size)) => ltr(format!("{} · {}", count(*records as u64), bytes(*size))),
            None => "—".to_owned(),
        };
        let row = || {
            div()
                .flex_row_dir(cx)
                .items_center()
                .justify_between()
                .gap(px(16.))
                .px(px(16.))
                .py(px(14.))
        };
        let folder = row()
            .child(fact(
                "database-bold",
                t(cx, "settings.dataDir"),
                ltr(&dir),
                cx,
            ))
            .child(
                div()
                    .flex_none()
                    .flex_row_dir(cx)
                    .gap(px(8.))
                    .child(
                        IconButton::new("copy-data-dir", glyph, label)
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_data_dir(copy.clone(), cx)
                            })),
                    )
                    .child(
                        IconButton::new("reveal-data-dir", "folder-open-bold", reveal_label(cx))
                            .small()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                let path = reveal.clone();
                                call(
                                    cx,
                                    move |_| reveal_path(path.as_ref()),
                                    |this: &mut Self, result, cx| {
                                        if let Err(error) = result {
                                            let text = error.to_string();
                                            this.tell("data-dir", "errors.generic", text, cx);
                                        }
                                    },
                                );
                            })),
                    ),
            )
            .when(self.copied, |this| {
                this.child(sr_status(t(cx, "common.pathCopied")))
            });
        let records = row()
            .child(fact(
                "hard-drive-bold",
                t(cx, "settings.snapshots"),
                usage,
                cx,
            ))
            .child(field_hint(t(cx, "settings.storageHint"), cx));
        SettingsGroup::new(t(cx, "settings.historyStorage"))
            .child(
                div()
                    .flex_row_dir(cx)
                    .gap(px(12.))
                    .px(px(16.))
                    .py(px(14.))
                    .child(self.number(KEEP_SCANS, false, cx))
                    .child(self.number(KEEP_DAYS, false, cx)),
            )
            .child(folder)
            .children(self.note("data-dir", cx))
            .child(records)
    }

    fn danger(&self, cx: &mut Context<Self>) -> SettingsGroup {
        let clearing = self.busy.contains(&Busy::History);
        let empty = self.usage.data.as_deref().is_none_or(|usage| usage.0 == 0);
        let mut row = SettingsRow::new(t(cx, "settings.dangerZone"))
            .hint(t(cx, "settings.dangerDescription"));
        if let Some(note) = self.note("history", cx) {
            row = row.note(note);
        }
        SettingsGroup::new(t(cx, "settings.dangerZoneTitle")).child(
            row.child(
                Button::new("clear-history", t(cx, "settings.clearHistoryAction"))
                    .variant(ButtonVariant::DangerGhost)
                    .small()
                    .loading(clearing)
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, window, cx| this.clear_history(window, cx))),
            ),
        )
    }

    pub(super) fn cleanup(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        vec![
            self.safety(cx).into_any_element(),
            self.storage(cx).into_any_element(),
            self.danger(cx).into_any_element(),
        ]
    }

    fn build_index(&mut self, cx: &mut Context<Self>) {
        let roots = self.roots.clone();
        self.run(
            (Busy::Index, "index-build", "errors.generic"),
            move |app| index_build(app, Some(roots)),
            |_, _, cx| {
                // The build reports through events, which can be ahead of this answer.
                let status = services(cx).index_status();
                store(cx).update(cx, |store, cx| store.set_index(status, cx));
            },
            cx,
        );
    }

    fn clear_index(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sure = confirm(
            ConfirmRequest {
                title: t(cx, "settings.clearIndexTitle"),
                message: t(cx, "settings.clearIndexBody"),
                ok_label: t(cx, "settings.clear"),
                danger: true,
            },
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if sure.await {
                let _ = this.update(cx, |this, cx| {
                    this.run(
                        (Busy::Index, "index-clear", "errors.generic"),
                        index_clear,
                        |this, status, cx| {
                            this.roots.clear();
                            store(cx).update(cx, |store, cx| store.set_index(status, cx));
                        },
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    fn build_button(
        &self,
        id: &'static str,
        index: &IndexStatus,
        cx: &mut Context<Self>,
    ) -> Button {
        let building = index.state == "building" || self.busy.contains(&Busy::Index);
        let key = if index.state == "ready" {
            "settings.rebuild"
        } else {
            "settings.build"
        };
        Button::new(id, t(cx, key))
            .small()
            .loading(building)
            .disabled(building || index.live_state == "syncing")
            .on_click(cx.listener(|this, _, _, cx| this.build_index(cx)))
    }

    fn index_line(&self, index: &IndexStatus, cx: &Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let ready = index.state == "ready";
        let (key, ink) = match index.state.as_str() {
            "ready" => ("settings.ready", colors.positive),
            "building" => ("settings.building", colors.accent_text),
            "error" => ("settings.notBuilt", colors.negative),
            _ => ("settings.notBuilt", colors.muted),
        };
        let word = |mark: AnyElement, text: SharedString, ink| {
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .py(px(4.))
                .text_color(ink)
                .child(mark)
                .child(text)
        };
        let stale = index_is_stale(index, now_unix());
        let behind = index.live_state == "out_of_sync";
        let when = index_stamp(index).map(|stamp| ago_of(stamp, cx));
        div()
            .flex_1()
            .min_w_0()
            .flex_row_dir(cx)
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .text_size(FS_MICRO)
            .text_color(colors.muted)
            .child(word(
                icon("database-bold", px(13.), ink).into_any_element(),
                t(cx, key),
                ink,
            ))
            .when(ready && index.live_state == "watching", |this| {
                this.child(word(
                    live_mark(LiveState::Watching, cx),
                    t(cx, "settings.indexLive"),
                    colors.positive,
                ))
            })
            .when(ready && index.live_state == "syncing", |this| {
                this.child(word(
                    spinner(px(12.), colors.accent_text),
                    t(cx, "settings.indexSyncing"),
                    colors.accent_text,
                ))
            })
            .children(index.totals.as_ref().map(|totals| {
                let (files, size) = (count(totals.files.into()), bytes(totals.allocated));
                t_with(
                    cx,
                    "settings.indexProgress",
                    &[("files", &files), ("size", &size)],
                )
            }))
            .children(when.clone().filter(|_| !stale || behind).map(|when| {
                let synced = index.updated_at.is_some() && index.updated_at != index.built_at;
                let key = if synced {
                    "settings.lastSynced"
                } else {
                    "settings.lastBuilt"
                };
                format!("{} {when}", t(cx, key))
            }))
            .when(stale, |this| {
                let text = if behind {
                    t(cx, "search.indexOutOfSync")
                } else {
                    let age = when.unwrap_or_default();
                    t_with(cx, "search.indexStale", &[("age", &age)])
                };
                this.child(
                    div()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(6.))
                        .text_color(colors.warning)
                        .child(icon("warning-bold", px(13.), colors.warning))
                        .child(text),
                )
            })
    }

    fn index_status(&self, index: &IndexStatus, cx: &mut Context<Self>) -> AnyElement {
        let clear = Button::new("clear-index", t(cx, "settings.clear"))
            .variant(ButtonVariant::DangerGhost)
            .small()
            .disabled(index.state != "ready" || index.live_state == "syncing")
            .on_click(cx.listener(|this, _, window, cx| this.clear_index(window, cx)));
        let progress = index
            .progress
            .as_ref()
            .filter(|_| index.state == "building");
        div()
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
                    .child(self.index_line(index, cx))
                    .child(
                        div()
                            .flex_none()
                            .flex_row_dir(cx)
                            .gap(px(8.))
                            .child(self.build_button("build-index", index, cx))
                            .child(clear),
                    ),
            )
            .children(self.note("index-build", cx))
            .children(self.note("index-clear", cx))
            .children(progress.map(|progress| {
                let share = self.index_share as f32;
                let (files, size) = (
                    count(progress.total_files.into()),
                    bytes(progress.allocated),
                );
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_size(FS_MICRO)
                    .text_color(tokens(cx).muted)
                    .child(progress_bar(
                        "index-progress",
                        share,
                        t(cx, "search.indexBuildingTitle"),
                        cx,
                    ))
                    .child(t_with(
                        cx,
                        "settings.indexProgress",
                        &[("files", &files), ("size", &size)],
                    ))
            }))
            .children(index.error.clone().map(|error| form_error(error, cx)))
            .into_any_element()
    }

    fn index_roots(&self, index: &IndexStatus, cx: &mut Context<Self>) -> AnyElement {
        let add = IconButton::new("add-root", "folder-plus-bold", t(cx, "settings.addRoot"))
            .small()
            .on_click(cx.listener(|this, _, _, cx| {
                this.add_folder("settings.addRoot", "index-build", cx, |this, folder, cx| {
                    if !this.roots.contains(&folder) {
                        this.roots.push(folder);
                        cx.notify();
                    }
                });
            }));
        let list = folder_list(
            "index-roots",
            &self.roots,
            ("settings.indexRootsEmpty", "settings.removeRoot"),
            cx,
            |this, path, cx| {
                this.roots.retain(|root| root != path);
                cx.notify();
            },
        );
        let saved = index.roots.iter().map(|root| &root.display_path);
        let dirty = !self.roots.iter().eq(saved);
        let notice = dirty.then(|| {
            Notice::new(NoticeVariant::Note, NoticeTone::Neutral)
                .body(Some(t(cx, "settings.indexRootsDirty")))
                .child(
                    self.build_button("build-roots", index, cx)
                        .variant(ButtonVariant::Primary),
                )
        });
        div()
            .flex()
            .flex_col()
            .pb(px(14.))
            .child(SettingsRow::new(t(cx, "settings.indexRoots")).child(add))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(16.))
                    .mt(px(-4.))
                    .child(list)
                    .children(notice),
            )
            .into_any_element()
    }

    pub(super) fn indexing(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(index) = self.index.clone() else {
            return Vec::new();
        };
        let auto_sync = settings(cx).index_auto_sync;
        vec![
            SettingsGroup::new(t(cx, "settings.indexSection"))
                .child(self.index_status(&index, cx))
                .child(
                    SettingsRow::new(t(cx, "settings.indexAutoSync")).child(self.switch(
                        "settings.indexAutoSync",
                        auto_sync,
                        cx,
                        |this, on, cx| {
                            this.change(move |settings| settings.index_auto_sync = on, cx);
                        },
                    )),
                )
                .child(self.index_roots(&index, cx))
                .into_any_element(),
        ]
    }
}
