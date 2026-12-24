//! A scan's History tab: the runs of its place, and what changed since one.

use super::compare::CompareDetail;
use crate::components::{
    ConfirmRequest, EmptyState, ExportTarget, Feedback, Hint, Hinted as _, IconButton,
    Illustration, JustifyDir as _, LoadingShape, LoadingState, MenuEntry, MenuItem, confirm,
    context_menu, control, form_error, icon, rail_panel, row_feedback, size_figure,
};
use crate::format::{bytes, clock, date_of, epoch, month_day, percent};
use crate::i18n::{t, t_with};
use crate::services::history::{
    HistoryComparisonResponse, HistoryEntry, comparison_export, history_compare, history_delete,
    history_pin,
};
use crate::services::{ApiResult, Services};
use crate::store::{Loaded, call, entry_roots, failed, load, location_key, store};
use crate::theme::{FS_MICRO, RADIUS_MD, RADIUS_SM, tokens};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, IntoElement, Render,
    SharedString, Subscription, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::scroll::ScrollableElement as _;

pub struct HistoryPanel {
    scan: String,
    /// Empty when only the recorded history of the run is known.
    roots: Vec<String>,
    picked: Option<String>,
    pair: Option<(String, String)>,
    comparison: Loaded<HistoryComparisonResponse>,
    detail: Option<Entity<CompareDetail>>,
    rows: Entity<Feedback>,
    _store: Subscription,
}

/// This place's runs, newest first.
fn runs_of(entries: &[HistoryEntry], scan: &str, roots: &[String]) -> Vec<HistoryEntry> {
    let own = |entry: &HistoryEntry| location_key(&entry.meta.id, entry_roots(entry));
    let recorded = entries.iter().find(|entry| entry.meta.id == scan).map(own);
    let key = match recorded {
        Some(key) if roots.is_empty() => key,
        _ => location_key(scan, roots.iter().map(String::as_str)),
    };
    let mut runs: Vec<_> = entries
        .iter()
        .filter(|it| own(it) == key)
        .cloned()
        .collect();
    runs.sort_by(|a, b| b.meta.created_at.cmp(&a.meta.created_at));
    runs
}

/// The run to compare with: the picked one, else the run before the current
/// one, else the nearest newer one.
fn compared<'a>(
    runs: &'a [HistoryEntry],
    scan: &str,
    picked: Option<&str>,
) -> Option<&'a HistoryEntry> {
    let others = || runs.iter().filter(|run| run.meta.id != scan);
    let current = runs.iter().position(|run| run.meta.id == scan);
    others()
        .find(|run| Some(run.meta.id.as_str()) == picked)
        .or_else(|| runs.get(current? + 1))
        .or_else(|| others().next())
}

impl HistoryPanel {
    pub fn new(scan: String, roots: Vec<String>, cx: &mut Context<Self>) -> Self {
        store(cx).update(cx, |store, cx| store.load_history(cx));
        let mut this = Self {
            scan,
            roots,
            picked: None,
            pair: None,
            comparison: Loaded::default(),
            detail: None,
            rows: cx.new(|_| Feedback::default()),
            _store: cx.observe(&store(cx), |this: &mut Self, _, cx| {
                this.compare(cx);
                cx.notify();
            }),
        };
        this.compare(cx);
        this
    }

    fn runs(&self, cx: &App) -> Vec<HistoryEntry> {
        let store = store(cx);
        let entries = store.read(cx).shared.history.data.clone();
        entries.map_or(Vec::new(), |entries| {
            runs_of(&entries, &self.scan, &self.roots)
        })
    }

    /// Reads the comparison older run first, whichever of the two is current.
    fn compare(&mut self, cx: &mut Context<Self>) {
        let runs = self.runs(cx);
        let current = runs.iter().find(|run| run.meta.id == self.scan);
        let other = compared(&runs, &self.scan, self.picked.as_deref());
        let pair = current.zip(other).map(|(a, b)| {
            let (a, b) = (&a.meta, &b.meta);
            let (base, target) = if b.created_at <= a.created_at {
                (b, a)
            } else {
                (a, b)
            };
            (base.id.clone(), target.id.clone())
        });
        if pair == self.pair {
            return;
        }
        self.pair = pair.clone();
        self.detail = None;
        self.comparison.reset();
        if let Some((base, target)) = pair {
            load(
                self,
                |this| &mut this.comparison,
                cx,
                move |app| history_compare(app, base, target),
            );
        }
    }

    /// Changes one recorded run, then reads the list again.
    fn act(
        &self,
        id: String,
        work: impl FnOnce(&Services, String) -> ApiResult<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let slot = SharedString::from(id.clone());
        call(
            cx,
            move |app| work(app, id),
            move |this, result, cx| match result {
                Ok(()) => store(cx).update(cx, |store, cx| store.load_history(cx)),
                Err(error) => {
                    let message = failed(t(cx, "errors.history"), error.message);
                    this.rows
                        .update(cx, |rows, cx| rows.notify(Some(slot), message, cx));
                }
            },
        );
    }

    fn pin(&self, id: String, pinned: bool, cx: &mut Context<Self>) {
        let work = move |app: &Services, id| history_pin(app, id, pinned).map(|_| ());
        self.act(id, work, cx);
    }

    fn delete(&self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let answer = confirm(
            ConfirmRequest {
                title: t(cx, "history.delete"),
                message: t(cx, "history.deleteConfirm"),
                ok_label: t(cx, "common.delete"),
                danger: true,
            },
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await {
                let _ = this.update(cx, |this, cx| this.act(id, history_delete, cx));
            }
        })
        .detach();
    }

    fn row(&self, run: &HistoryEntry, picked: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = tokens(cx).clone();
        let meta = &run.meta;
        let (id, pinned) = (meta.id.clone(), meta.pinned);
        let slot = SharedString::from(id.clone());
        let current = id == self.scan;
        let at = epoch(&meta.created_at).unwrap_or_default();
        let covered = percent(meta.coverage.scope_completeness, 1);
        let size = bytes(meta.totals.allocated);
        let mut spoken = vec![
            date_of(&meta.created_at, cx),
            size.clone(),
            t_with(cx, "home.coverageLabel", &[("percent", &covered)]).to_string(),
        ];
        if pinned {
            spoken.push(t(cx, "history.pinned").to_string());
        }
        let pin_label = t(
            cx,
            if pinned {
                "history.unpin"
            } else {
                "history.pin"
            },
        );
        let actions = {
            let (pin, delete) = (id.clone(), id.clone());
            div()
                .flex_none()
                .flex_row_dir(cx)
                .gap(px(2.))
                .invisible()
                .group_hover("history-run", |style| style.visible())
                .child(
                    IconButton::new(
                        SharedString::from(format!("pin-{id}")),
                        if pinned {
                            "push-pin-slash-bold"
                        } else {
                            "push-pin-bold"
                        },
                        pin_label.clone(),
                    )
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.pin(pin.clone(), !pinned, cx);
                    })),
                )
                .child(
                    IconButton::new(
                        SharedString::from(format!("delete-{id}")),
                        "trash-bold",
                        t(cx, "history.delete"),
                    )
                    .small()
                    .disabled(current)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.delete(delete.clone(), window, cx);
                    })),
                )
        };
        let pick = id.clone();
        let row = control(SharedString::from(format!("run-{id}")), None, cx)
            .accessibility_label(spoken.join(", "))
            .aria_selected(picked || current)
            .group("history-run")
            .w_full()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(14.))
            .px(px(8.))
            .py(px(10.))
            .rounded(RADIUS_SM)
            .when(picked || current, |this| this.bg(colors.row_selected))
            .when(!picked && !current, |this| {
                this.hover(|style| style.bg(colors.row_hover))
            })
            .when(!current, |this| {
                this.on_click(cx.listener(move |this, _, _, cx| {
                    this.picked = Some(pick.clone());
                    this.compare(cx);
                    cx.notify();
                }))
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(62.))
                    .flex()
                    .flex_col()
                    .items_start_dir(cx)
                    .text_size(FS_MICRO)
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(4.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(month_day(at, cx))
                            .children(pinned.then(|| {
                                div()
                                    .id("pin")
                                    .child(icon("push-pin-fill", px(11.), colors.muted))
                                    .hinted(Hint::sentence(t(cx, "history.pinHint")), None)
                            })),
                    )
                    .child(div().text_color(colors.muted).child(clock(at, cx))),
            )
            .child(actions)
            .child(size_figure(size, Some(covered.into()), false, cx));
        let this = cx.weak_entity();
        let menu = move |cx: &App| -> Vec<MenuEntry> {
            let (pin, delete) = (this.clone(), this.clone());
            let (pin_id, delete_id) = (id.clone(), id.clone());
            vec![
                MenuItem::new(pin_label.clone(), move |_, cx| {
                    let _ = pin.update(cx, |this, cx| this.pin(pin_id.clone(), !pinned, cx));
                })
                .into(),
                MenuEntry::Separator,
                MenuItem::new(t(cx, "history.delete"), move |window, cx| {
                    let _ = delete.update(cx, |this, cx| {
                        this.delete(delete_id.clone(), window, cx);
                    });
                })
                .icon("trash-bold")
                .danger()
                .disabled(current)
                .into(),
            ]
        };
        div()
            .child(context_menu(
                div()
                    .id(SharedString::from(format!("run-menu-{slot}")))
                    .child(row),
                menu,
            ))
            .children(row_feedback(&self.rows, slot, cx))
            .into_any_element()
    }

    fn comparison(&mut self, runs: &[HistoryEntry], cx: &mut Context<Self>) -> AnyElement {
        let empty = |key: &str| {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .justify_center()
                .child(EmptyState::new(t(cx, key)).illustration(Illustration::Compare))
                .into_any_element()
        };
        let Some((base, target)) = self.pair.clone() else {
            return if runs.iter().any(|run| run.meta.id == self.scan) {
                empty("history.noOtherRuns")
            } else {
                empty("history.currentNotRecorded")
            };
        };
        let at = |id: &str| {
            let run = runs.iter().find(|run| run.meta.id == id);
            run.map_or(String::new(), |run| date_of(&run.meta.created_at, cx))
        };
        let title = format!("{} → {}", at(&base), at(&target));
        if self.detail.is_none()
            && let Some(answer) = &self.comparison.data
        {
            let data = answer.comparison.clone();
            self.detail = Some(cx.new(|_| CompareDetail::new(data)));
        }
        let head = div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .justify_between()
            .gap(px(12.))
            .mb(px(12.))
            .child(
                div()
                    .text_size(FS_MICRO)
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .when(self.detail.is_some(), |this| {
                this.child(
                    IconButton::new(
                        "export-comparison",
                        "export-bold",
                        t(cx, "export.menuAction"),
                    )
                    .on_click(move |_, window, cx| {
                        let (base, target) = (base.clone(), target.clone());
                        crate::features::export::open(
                            ExportTarget::Comparison,
                            "dustbunny-comparison",
                            move |app, choice, path| {
                                let (base, target) = (base.clone(), target.clone());
                                comparison_export(app, base, target, path, choice.format)
                            },
                            window,
                            cx,
                        );
                    }),
                )
            });
        let body = match (&self.detail, &self.comparison.error) {
            (Some(detail), _) => detail.clone().into_any_element(),
            (_, Some(error)) => form_error(error.message.clone(), cx).into_any_element(),
            _ => {
                LoadingState::new(t(cx, "common.loading"), LoadingShape::Rows, 3).into_any_element()
            }
        };
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(head)
            .child(body)
            .into_any_element()
    }
}

impl Render for HistoryPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let history = store(cx).read(cx).shared.history.clone();
        let runs = self.runs(cx);
        let other = compared(&runs, &self.scan, self.picked.as_deref());
        let other = other.map(|run| run.meta.id.clone());
        let rows: Vec<_> = runs
            .iter()
            .map(|run| self.row(run, Some(&run.meta.id) == other.as_ref(), cx))
            .collect();
        let loading = |rows| LoadingState::new(t(cx, "common.loading"), LoadingShape::Rows, rows);
        let waiting = history.is_waiting();
        let list = rail_panel(t(cx, "history.title"), cx)
            .flex_none()
            .w(px(264.))
            .child(
                div()
                    .id("history-runs")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(rows)
                    .when(waiting, |this| this.child(loading(3)))
                    .when(history.data.is_some() && runs.is_empty(), |this| {
                        this.child(
                            EmptyState::new(t(cx, "history.empty"))
                                .illustration(Illustration::History)
                                .body(t(cx, "history.emptyBody")),
                        )
                    }),
            );
        let pane = match &history.error {
            Some(error) if history.data.is_none() => {
                form_error(error.message.clone(), cx).into_any_element()
            }
            _ if waiting => loading(4).into_any_element(),
            _ => self.comparison(&runs, cx),
        };
        div()
            .size_full()
            .min_h_0()
            .flex_row_dir(cx)
            .gap(px(16.))
            .child(list)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .p(px(20.))
                    .rounded(RADIUS_MD)
                    .bg(colors.surface)
                    .shadow(colors.shadow_card.clone())
                    .child(pane),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(id: &str, day: u32, root: &str) -> HistoryEntry {
        let root = json!({
            "display_path": root,
            "path_b64": "",
            "volume_id": null,
            "is_volume_root": false,
        });
        let meta = json!({
            "format": 1,
            "tree_format": 1,
            "id": id,
            "app_version": "",
            "created_at": format!("2026-01-{day:02}T00:00:00Z"),
            "finished_at": null,
            "updated_at": null,
            "status": "complete",
            "roots": [root],
            "scope": {
                "roots": [],
                "exclude_patterns": [],
                "include_hidden": false,
                "cross_filesystems": false,
                "follow_symlinks": false,
            },
            "options": dustbunny_core::scan::ScanOptions::default(),
            "totals": { "logical": 0, "allocated": 0, "files": 0, "dirs": 0 },
            "coverage": {
                "scope_completeness": 1.0,
                "volume_coverage": null,
                "confidence": "high",
                "issue_count": 0,
                "canceled": false,
            },
            "duration_ms": 0,
            "pinned": false,
            "live": dustbunny_core::store::LiveStateMeta::default(),
        });
        HistoryEntry {
            meta: serde_json::from_value(meta).unwrap(),
            available: false,
        }
    }

    #[test]
    fn a_place_compares_with_the_run_before_unless_one_is_picked() {
        let entries = [
            run("first", 1, "/a"),
            run("other", 2, "/b"),
            run("third", 3, "/a"),
            run("last", 4, "/a"),
        ];
        let runs = runs_of(&entries, "third", &["/a".to_owned()]);
        let ids: Vec<_> = runs.iter().map(|run| run.meta.id.as_str()).collect();
        assert_eq!(ids, ["last", "third", "first"]);
        let with = |scan, picked| compared(&runs, scan, picked).map(|run| run.meta.id.as_str());
        assert_eq!(with("third", None), Some("first"));
        assert_eq!(with("third", Some("last")), Some("last"));
        assert_eq!(with("third", Some("gone")), Some("first"));
        assert_eq!(with("first", None), Some("last"));
        assert_eq!(compared(&runs[..1], "last", None).map(|_| ()), None);
    }
}
