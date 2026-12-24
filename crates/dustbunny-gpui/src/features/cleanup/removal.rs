//! The one way files leave a scan: the plan is built and checked by the core,
//! shown for review, then carried out by its token.

use crate::components::{
    CleanupFailure, CleanupProgress, CleanupResult, CleanupSummary, DeleteReview, IconButton,
    ReviewItem, TextButton, open_modal, review_path, review_warning,
};
use crate::features::scan::kept;
use crate::format::{bytes, count};
use crate::i18n::{t, t_count};
use crate::services::cleanup::{
    CleanupExecuteRequest, CleanupPreviewRequest, CleanupSelection, cleanup_activity,
    cleanup_execute, cleanup_preview,
};
use crate::services::open::open_trash;
use crate::services::{ApiError, ApiResult, Event};
use crate::store::{call, failed, remove, store};
use crate::theme::{FS_MICRO, RADIUS_SM, tokens};
use dustbunny_core::cleanup::{CleanupCategory, CleanupPlan, SafetyLevel};
use dustbunny_core::settings::DeleteMode;
use dustbunny_core::tree::NodeId;
use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, IntoElement as _, ParentElement as _,
    SharedString, Subscription, WeakEntity, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use gpui_component::scroll::ScrollableElement as _;
use std::collections::HashSet;
use std::rc::Rc;

/// An entry chosen for removal.
#[derive(Clone)]
pub struct Target {
    pub node_id: NodeId,
    pub category: CleanupCategory,
    pub safety: SafetyLevel,
    pub path: String,
    pub tag: Option<SharedString>,
    /// The path of the copy a duplicate's group keeps.
    pub kept: Option<String>,
}

/// What a finished run left behind for its caller.
pub struct Removed {
    gone: Vec<NodeId>,
}

type OnDone = Rc<dyn Fn(&Removed, &mut Window, &mut App)>;
type OnDrop = Rc<dyn Fn(&[NodeId], &mut Window, &mut App)>;

pub struct Request {
    pub scan: String,
    pub targets: Vec<Target>,
    pub mode: DeleteMode,
    /// The size the result compares with, or the plan's own.
    pub before_bytes: Option<u64>,
    /// The folders the result's history is counted for, or none to leave it
    /// out. No folders means all of them.
    pub scope: Option<Vec<String>>,
    /// Lets rows be taken out of the review; hears which ones were.
    pub on_drop: Option<OnDrop>,
    pub on_done: OnDone,
}

struct Removal {
    request: Request,
    plan: Option<CleanupPlan>,
    review: WeakEntity<DeleteReview>,
    window: AnyWindowHandle,
    run: u64,
    _progress: Subscription,
}

pub fn safety_name(safety: SafetyLevel) -> &'static str {
    match safety {
        SafetyLevel::Safe => "safe",
        SafetyLevel::Review => "review",
        SafetyLevel::Risky => "risky",
    }
}

/// The kept copy goes together with one of its extras.
fn takes_every_copy(targets: &[Target]) -> bool {
    let paths: HashSet<_> = targets.iter().map(|target| &target.path).collect();
    targets.iter().any(|target| {
        let kept = target.kept.as_ref();
        kept.is_some_and(|kept| *kept != target.path && paths.contains(kept))
    })
}

/// Opens the review at once and builds its plan behind it.
pub fn review_removal(request: Request, window: &mut Window, cx: &mut App) {
    if request.targets.is_empty() {
        return;
    }
    let mode = request.mode;
    let handle = window.window_handle();
    let removal = cx.new(|cx| Removal {
        request,
        plan: None,
        review: WeakEntity::new_invalid(),
        window: handle,
        run: 0,
        _progress: cx.subscribe(&store(cx), |this: &mut Removal, _, event: &Event, cx| {
            this.heard(event, cx);
        }),
    });
    let (execute, retry) = (removal.clone(), removal.clone());
    let review = cx.new(|cx| {
        let mut review = DeleteReview::new(mode, move |mode, _, cx| {
            execute.update(cx, |removal, cx| removal.execute(mode, cx));
        });
        review.loading = Some(t(cx, "cleanup.preflight"));
        review.on_retry = None;
        review
    });
    removal.update(cx, |removal, cx| {
        removal.review = review.downgrade();
        removal.preview(cx);
    });
    if retry.read(cx).request.on_drop.is_some() {
        review.update(cx, |review, _| {
            review.on_remove = Some(Rc::new(move |key, window, cx| {
                if let Ok(id) = key.parse() {
                    drop_rows(&retry, &[id], window, cx);
                }
            }));
        });
    }
    open_modal(review, window, cx);
}

/// Takes rows out of the review, and closes it with the last one.
fn drop_rows(removal: &Entity<Removal>, ids: &[NodeId], window: &mut Window, cx: &mut App) {
    let (on_drop, left) = removal.update(cx, |removal, cx| {
        let request = &mut removal.request;
        request
            .targets
            .retain(|target| !ids.contains(&target.node_id));
        let left = request.targets.len();
        let on_drop = request.on_drop.clone();
        if let Some(plan) = &mut removal.plan {
            plan.items.retain(|item| !ids.contains(&item.node_id));
            plan.blocked.retain(|item| !ids.contains(&item.node_id));
            plan.total_allocated = plan.items.iter().map(|item| item.allocated).sum();
        }
        removal.show(cx);
        if left > 0 {
            removal.preview(cx);
        }
        (on_drop, left)
    });
    if let Some(on_drop) = on_drop {
        on_drop(ids, window, cx);
    }
    if left == 0 {
        window.close_dialog(cx);
    }
}

impl Removal {
    fn on_review(&self, cx: &mut App, change: impl FnOnce(&mut DeleteReview)) {
        let _ = self.review.update(cx, |review, cx| {
            change(review);
            cx.notify();
        });
    }

    fn preview(&mut self, cx: &mut Context<Self>) {
        self.run += 1;
        let run = self.run;
        let known = self.plan.is_some();
        let label = t(cx, "cleanup.preflight");
        self.on_review(cx, |review| {
            review.refreshing = known;
            review.loading = (!known).then_some(label);
            review.error = None;
            review.on_retry = None;
        });
        let request = CleanupPreviewRequest {
            scan_id: self.request.scan.clone(),
            items: self
                .request
                .targets
                .iter()
                .map(|target| CleanupSelection {
                    node_id: target.node_id,
                    category: target.category,
                    safety: target.safety,
                })
                .collect(),
        };
        call(
            cx,
            move |app| cleanup_preview(app, request),
            move |this, plan, cx| {
                if this.run == run {
                    this.planned(plan, cx);
                }
            },
        );
    }

    fn planned(&mut self, plan: ApiResult<CleanupPlan>, cx: &mut Context<Self>) {
        let plan = match plan {
            Ok(plan) if plan.items.is_empty() && plan.blocked.is_empty() => {
                Err(ApiError::from(t(cx, "inspector.broken").to_string()))
            }
            plan => plan,
        };
        match plan {
            Ok(plan) => {
                self.plan = Some(plan);
                self.on_review(cx, |review| {
                    review.loading = None;
                    review.refreshing = false;
                });
                self.show(cx);
            }
            Err(error) => {
                self.plan = None;
                let this = cx.weak_entity();
                self.on_review(cx, move |review| {
                    review.loading = None;
                    review.refreshing = false;
                    review.error = Some(error.message.into());
                    review.on_retry = Some(Rc::new(move |_, cx| {
                        let _ = this.update(cx, |this, cx| this.preview(cx));
                    }));
                });
            }
        }
    }

    fn show(&self, cx: &mut Context<Self>) {
        let Some(plan) = &self.plan else {
            return;
        };
        let tag = |id| {
            let mut targets = self.request.targets.iter();
            targets.find(|target| target.node_id == id)?.tag.clone()
        };
        let items: Vec<_> = plan
            .items
            .iter()
            .map(|item| ReviewItem {
                key: item.node_id.to_string().into(),
                path: item.path.clone(),
                display: None,
                safety: Some(safety_name(item.safety).into()),
                tag: tag(item.node_id),
                size: bytes(item.allocated).into(),
                note: None,
            })
            .collect();
        let mut warnings: Vec<_> = plan.warnings.iter().map(SharedString::from).collect();
        if takes_every_copy(&self.request.targets) {
            warnings.push(t(cx, "cleanup.duplicateAllSelected"));
        }
        let mut targets = self.request.targets.iter();
        if targets.any(|target| target.category == CleanupCategory::AppLeftovers) {
            warnings.push(t(cx, "cleanup.leftoverWarning"));
        }
        let total = plan.total_allocated;
        let notes = (!plan.blocked.is_empty()).then(|| self.blocked(plan, cx));
        self.on_review(cx, move |review| {
            review.items = items.into();
            review.total_bytes = total;
            review.warnings = warnings;
            review.notes = notes;
        });
    }

    /// What the plan refuses to touch, with why.
    fn blocked(&self, plan: &CleanupPlan, cx: &Context<Self>) -> crate::components::Visual {
        let this = cx.weak_entity();
        let blocked = plan.blocked.clone();
        let all = plan.items.is_empty();
        let removable = self.request.on_drop.is_some();
        Rc::new(move |cx| {
            let total = blocked.len() as u64;
            let notice = if all {
                t(cx, "cleanup.allBlocked")
            } else {
                let formatted = count(total);
                t_count(
                    cx,
                    "cleanup.blockedNotice",
                    total,
                    &[("formatted", &formatted)],
                )
            };
            let drop = |ids: Vec<NodeId>| {
                let this = this.clone();
                move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                    if let Some(this) = this.upgrade() {
                        drop_rows(&this, &ids, window, cx);
                    }
                }
            };
            let ids = blocked.iter().map(|item| item.node_id).collect();
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(12.))
                .py(px(10.))
                .rounded(RADIUS_SM)
                .bg(tokens(cx).surface_sunken)
                .child(
                    div()
                        .flex_row_dir(cx)
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(review_warning(notice, cx).flex_1())
                        .when(removable, |this| {
                            this.child(
                                TextButton::new("drop-blocked", t(cx, "cleanup.deselectProtected"))
                                    .on_click(drop(ids)),
                            )
                        }),
                )
                .child(
                    div()
                        .id("blocked")
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .max_h(px(120.))
                        .overflow_y_scrollbar()
                        .children(blocked.iter().map(|item| {
                            let shown = ReviewItem {
                                key: format!("blocked-{}", item.node_id).into(),
                                path: item.path.clone(),
                                ..ReviewItem::default()
                            };
                            div()
                                .id(shown.key.clone())
                                .flex_none()
                                .flex_row_dir(cx)
                                .items_center()
                                .gap(px(8.))
                                .text_size(FS_MICRO)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.))
                                        .child(div().flex().child(review_path(&shown)))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_color(tokens(cx).muted)
                                                .child(item.reason.clone()),
                                        ),
                                )
                                .when(removable, |this| {
                                    let label = t(cx, "cleanup.removeFromReview");
                                    this.child(
                                        IconButton::new("drop", "x-bold", label)
                                            .small()
                                            .on_click(drop(vec![item.node_id])),
                                    )
                                })
                        })),
                )
                .into_any_element()
        })
    }

    fn heard(&mut self, event: &Event, cx: &mut Context<Self>) {
        let Event::CleanupProgress {
            token,
            done,
            total,
            entries,
        } = event
        else {
            return;
        };
        if self.plan.as_ref().is_some_and(|plan| plan.token == *token) {
            let progress = CleanupProgress {
                done: *done,
                total: *total,
                entries: *entries,
            };
            self.on_review(cx, |review| {
                if review.executing {
                    review.progress = Some(progress);
                }
            });
        }
    }

    fn execute(&mut self, mode: DeleteMode, cx: &mut Context<Self>) {
        let Some(plan) = &self.plan else {
            return;
        };
        let request = CleanupExecuteRequest {
            token: plan.token.clone(),
            permanent: mode == DeleteMode::Permanent,
            confirmed: true,
        };
        let review = self.review.clone();
        cx.defer(move |cx| {
            let _ = review.update(cx, |review, cx| {
                review.executing = true;
                review.error = None;
                cx.notify();
            });
        });
        let scope = self.request.scope.clone();
        // Held so the run is reported even when nothing else keeps it.
        let this = cx.entity();
        remove(
            cx,
            move |app| {
                let result = cleanup_execute(app, request)?;
                let activity = scope.and_then(|roots| {
                    let roots = (!roots.is_empty()).then_some(roots);
                    cleanup_activity(app, roots).ok()
                });
                Ok((result, activity))
            },
            move |removal, result, cx| {
                let _ = &this;
                removal.finished(mode, result, cx);
            },
        );
    }

    fn finished(
        &mut self,
        mode: DeleteMode,
        result: ApiResult<(
            dustbunny_core::cleanup::CleanupResult,
            Option<dustbunny_core::cleanup::CleanupActivity>,
        )>,
        cx: &mut Context<Self>,
    ) {
        self.on_review(cx, |review| {
            review.executing = false;
            review.progress = None;
        });
        let (result, activity) = match result {
            Ok(result) => result,
            Err(error) => {
                self.on_review(cx, |review| review.error = Some(error.message.into()));
                return;
            }
        };
        let Some(plan) = self.plan.take() else {
            return;
        };
        let left: HashSet<_> = result.errors.iter().map(|error| &error.path).collect();
        let gone = plan.items.iter().filter(|item| !left.contains(&item.path));
        let removed = Removed {
            gone: gone.map(|item| item.node_id).collect(),
        };
        let mut summary = CleanupSummary::new(
            mode,
            result.removed as u64,
            result.failed as u64,
            result.bytes,
        );
        summary.before_bytes = self.request.before_bytes.unwrap_or(plan.total_allocated);
        summary.errors = failures(result.errors);
        kept(&self.request.scan, cx, |scan| {
            scan.queue.retain(|row| !removed.gone.contains(&row.id));
        });
        store(cx).update(cx, |store, cx| {
            store.load_history(cx);
            store.load_volumes(cx);
        });
        let on_done = self.request.on_done.clone();
        let window = self.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                window.close_dialog(cx);
                show_result(summary, activity, window, cx);
                on_done(&removed, window, cx);
            });
        });
    }
}

pub fn failures(errors: Vec<dustbunny_core::cleanup::CleanupFailure>) -> Vec<CleanupFailure> {
    let shown = |error: dustbunny_core::cleanup::CleanupFailure| CleanupFailure {
        path: error.path,
        message: error.message.into(),
    };
    errors.into_iter().map(shown).collect()
}

/// Shows what a run did, over whatever page it ran from.
pub fn show_result(
    summary: CleanupSummary,
    activity: Option<dustbunny_core::cleanup::CleanupActivity>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<CleanupResult> {
    let result = cx.new(|cx| {
        let feedback = cx.weak_entity();
        let mut result = CleanupResult::new(
            summary,
            move |_, cx| {
                let Some(feedback) = feedback.upgrade() else {
                    return;
                };
                let feedback = feedback.read(cx).feedback.clone();
                show_trash(&feedback, cx);
            },
            cx,
        );
        result.activity = activity;
        result
    });
    open_modal(result.clone(), window, cx);
    result
}

pub fn show_trash(feedback: &Entity<crate::components::Feedback>, cx: &mut App) {
    feedback.update(cx, |_, cx| {
        call(
            cx,
            |_| open_trash().map_err(|error| error.to_string()),
            |feedback, result, cx| {
                if let Err(error) = result {
                    let message = failed(t(cx, "errors.generic"), error);
                    feedback.notify(None, message, cx);
                }
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(path: &str) -> Target {
        Target {
            node_id: 1,
            category: CleanupCategory::Duplicates,
            safety: SafetyLevel::Review,
            path: path.to_owned(),
            tag: None,
            kept: Some("/a".to_owned()),
        }
    }

    #[test]
    fn only_the_kept_copy_with_an_extra_takes_every_copy() {
        assert!(takes_every_copy(&[copy("/a"), copy("/b")]));
        assert!(!takes_every_copy(&[copy("/a")]));
        assert!(!takes_every_copy(&[copy("/b"), copy("/c")]));
    }
}
