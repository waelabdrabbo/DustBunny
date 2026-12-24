//! What past cleanups removed, and what grew back.

use super::panel::category_label;
use crate::components::{
    Button, ButtonVariant, DialogFrame, DisclosureItem, EmptyState, Feedback, FeedbackPlace,
    FeedbackTone, Illustration, LoadingShape, LoadingState, Message, Modal, SearchField,
    SectionHeading, Segment, SegmentedControl, Select, SelectOption, Stat, StatLayout, TagTone,
    TextButton, dialog_close, dialog_content, dialog_title, error_state, field_hint,
    inline_feedback, open_modal, reveal_label, stat_list, tag, toolbar,
};
use crate::format::{ago_of, bytes, compact_path, count, ltr};
use crate::i18n::{t, t_count, t_with};
use crate::services::cleanup::{
    cleanup_activity, cleanup_ignore_add, cleanup_ignore_remove, cleanup_journal,
    cleanup_journal_export, cleanup_receipts,
};
use crate::services::open::reveal_path;
use crate::store::{Loaded, call, failed, load, pick_new, settings, store};
use crate::theme::{FS_BODY, FS_META, FS_MICRO, tokens};
use dustbunny_core::cleanup::{
    CleanupActivity, CleanupCategory, CleanupJournalEntry, CleanupJournalPage,
};
use dustbunny_core::export::ExportFormat;
use dustbunny_core::receipts::{CleanupReceipts, RefillCandidate};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, IntoElement, ParentElement as _,
    Render, SharedString, Subscription, Window, div, prelude::*, px, relative,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;
use std::collections::HashSet;
use std::path::Path;

const PAGE: usize = 25;
/// Paths a session lists before it only counts the rest.
const SHOWN_PATHS: usize = 50;
const SHOWN_CATEGORIES: usize = 8;
const EXPORT_SLOT: &str = "cleanup-history-export";
const IGNORE_SLOT: &str = "cleanup-receipts-ignore";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Mode(&'static str),
    Category(&'static str),
}

impl Filter {
    fn takes(self, entry: &CleanupJournalEntry) -> bool {
        match self {
            Self::All => true,
            Self::Mode(mode) => entry.mode == mode,
            Self::Category(name) => {
                let mut items = entry.items.iter();
                entry.category.as_deref() == Some(name)
                    || items.any(|item| item.category.is_some_and(|it| it.as_str() == name))
            }
        }
    }
}

fn found(entry: &CleanupJournalEntry, query: &str) -> bool {
    let has = |text: &str| text.to_lowercase().contains(query);
    has(&entry.mode)
        || entry.category.as_deref().is_some_and(has)
        || entry.items.iter().any(|item| has(&item.path))
}

fn known_category(name: &str, cx: &App) -> Option<SharedString> {
    let key = match name {
        "app_uninstall" => "historyCatAppUninstall",
        "app_reset" => "historyCatAppReset",
        name => {
            let category = serde_json::from_value::<CleanupCategory>(name.into()).ok()?;
            return Some(category_label(category, cx));
        }
    };
    Some(t(cx, &format!("cleanup.{key}")))
}

fn receipt_category(name: &str, cx: &App) -> SharedString {
    let key = match name {
        "runtime_cleanup" => "receiptsCatRuntime",
        "project_artifacts" => "receiptsCatProjectArtifacts",
        "app_extensions" => "receiptsCatAppExtensions",
        "app_binaries" => "receiptsCatAppBinaries",
        "app_localizations" => "receiptsCatAppLocalizations",
        "domain_cleaners" => "receiptsCatDomainCleaners",
        "hygiene_rules" => "receiptsCatHygieneRules",
        "reclaim_offload" => "receiptsCatReclaimOffload",
        "reclaim_archive" => "receiptsCatReclaimArchive",
        name => match known_category(name, cx) {
            Some(label) => return label,
            None => "receiptsCatOther",
        },
    };
    t(cx, &format!("cleanup.{key}"))
}

struct CleanupHistory {
    roots: Vec<String>,
    limit: usize,
    search: Entity<InputState>,
    filter: Filter,
    impact: bool,
    open: HashSet<String>,
    activity: Loaded<CleanupActivity>,
    receipts: Loaded<CleanupReceipts>,
    journal: Loaded<CleanupJournalPage>,
    exporting: bool,
    ignoring: bool,
    feedback: Entity<Feedback>,
    _subscriptions: [Subscription; 2],
}

/// Opens the record of cleanups under `roots`, or of all of them.
pub(super) fn open_history(roots: Vec<String>, window: &mut Window, cx: &mut App) {
    let placeholder = t(cx, "cleanup.historySearchPlaceholder");
    let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    let dialog = cx.new(|cx| {
        let mut this = CleanupHistory {
            roots: roots
                .into_iter()
                .filter(|root| !root.trim().is_empty())
                .collect(),
            limit: PAGE,
            filter: Filter::All,
            impact: false,
            open: HashSet::new(),
            activity: Loaded::default(),
            receipts: Loaded::default(),
            journal: Loaded::default(),
            exporting: false,
            ignoring: false,
            feedback: cx.new(|_| Feedback::default()),
            _subscriptions: [
                cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }),
                cx.observe(&store(cx), |_, _, cx| cx.notify()),
            ],
            search,
        };
        let roots = this.roots.clone();
        load(
            &mut this,
            |this| &mut this.activity,
            cx,
            move |app| cleanup_activity(app, Some(roots)),
        );
        this.load_receipts(cx);
        this.load_journal(cx);
        this
    });
    open_modal(dialog, window, cx);
}

impl CleanupHistory {
    fn load_receipts(&mut self, cx: &mut Context<Self>) {
        let roots = self.roots.clone();
        load(
            self,
            |this| &mut this.receipts,
            cx,
            move |app| cleanup_receipts(app, Some(roots)),
        );
    }

    fn load_journal(&mut self, cx: &mut Context<Self>) {
        let (roots, limit) = (self.roots.clone(), self.limit);
        load(
            self,
            |this| &mut this.journal,
            cx,
            move |app| cleanup_journal(app, Some(0), Some(limit), Some(roots)),
        );
    }

    fn tell(&self, slot: &'static str, message: Message, cx: &mut App) {
        self.feedback.update(cx, |feedback, cx| {
            feedback.notify(Some(slot.into()), message, cx);
        });
    }

    fn export(&mut self, format: ExportFormat, cx: &mut Context<Self>) {
        let name = format!("dustbunny-cleanup-history.{}", format.extension());
        let picked = pick_new(&name, cx);
        self.exporting = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| match picked {
                Ok(Some(path)) => this.write(path.display().to_string(), format, cx),
                Ok(None) => {
                    this.exporting = false;
                    cx.notify();
                }
                Err(error) => {
                    this.exporting = false;
                    this.tell(EXPORT_SLOT, failed(t(cx, "errors.generic"), error), cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn write(&mut self, path: String, format: ExportFormat, cx: &mut Context<Self>) {
        let roots = self.roots.clone();
        call(
            cx,
            move |app| cleanup_journal_export(app, path, format, Some(roots)),
            |this, result, cx| {
                this.exporting = false;
                let message = match result {
                    Ok(stats) => {
                        let (rows, size) = (count(stats.rows as u64), bytes(stats.bytes_written));
                        let path = stats.path;
                        Message::new(FeedbackTone::Success)
                            .title(t(cx, "export.successTitle"))
                            .text(t_with(
                                cx,
                                "export.successBody",
                                &[("rows", &rows), ("size", &size)],
                            ))
                            .action(reveal_label(cx), move |_, cx| {
                                let path = path.clone();
                                cx.background_spawn(async move {
                                    let _ = reveal_path(Path::new(&path));
                                })
                                .detach();
                            })
                    }
                    Err(error) => failed(t(cx, "errors.generic"), error.message),
                };
                this.tell(EXPORT_SLOT, message, cx);
                cx.notify();
            },
        );
    }

    /// Keeps a path that grows back out of later cleanups, or lets it in again.
    fn set_ignored(&mut self, path: String, ignored: bool, cx: &mut Context<Self>) {
        self.ignoring = true;
        cx.notify();
        let asked = path.clone();
        call(
            cx,
            move |app| {
                if ignored {
                    cleanup_ignore_add(app, asked)
                } else {
                    cleanup_ignore_remove(app, asked)
                }
            },
            move |this, result, cx| {
                this.ignoring = false;
                match result {
                    Ok(settings) => {
                        store(cx).update(cx, |store, cx| {
                            store.settings = settings;
                            cx.notify();
                        });
                        if ignored {
                            let (view, undone) = (cx.weak_entity(), path.clone());
                            let message = Message::new(FeedbackTone::Success)
                                .title(t(cx, "cleanup.ignored"))
                                .text(path)
                                .action(t(cx, "cleanup.undo"), move |_, cx| {
                                    let path = undone.clone();
                                    let _ = view.update(cx, |this, cx| {
                                        this.feedback.update(cx, |feedback, cx| {
                                            feedback.dismiss(&Some(IGNORE_SLOT.into()), cx);
                                        });
                                        this.set_ignored(path, false, cx);
                                    });
                                });
                            this.tell(IGNORE_SLOT, message, cx);
                        }
                    }
                    Err(error) => {
                        let message = failed(t(cx, "errors.generic"), error.message);
                        this.tell(IGNORE_SLOT, message, cx);
                    }
                }
                cx.notify();
            },
        );
    }

    fn nothing(&self, cx: &App) -> EmptyState {
        let kind = if self.roots.is_empty() {
            "history"
        } else {
            "historyScope"
        };
        EmptyState::new(t(cx, &format!("cleanup.{kind}EmptyTitle")))
            .body(t(cx, &format!("cleanup.{kind}EmptyBody")))
            .illustration(Illustration::History)
    }

    fn filters(&self, cx: &mut Context<Self>) -> Div {
        let mut options = vec![
            (Filter::All, "historyFilterAll"),
            (Filter::Mode("trash"), "journalModeTrash"),
            (Filter::Mode("permanent"), "journalModePermanent"),
            (Filter::Category("app_uninstall"), "historyCatAppUninstall"),
            (Filter::Category("app_reset"), "historyCatAppReset"),
            (Filter::Category("manual"), "catManual"),
        ];
        if self.roots.is_empty() {
            options.insert(3, (Filter::Mode("trash_empty"), "journalModeTrashEmpty"));
        }
        let options: Vec<_> = options
            .into_iter()
            .map(|(value, key)| SelectOption::new(value, t(cx, &format!("cleanup.{key}"))))
            .collect();
        let this = cx.weak_entity();
        toolbar(false, cx)
            .gap(px(12.))
            .mb(px(8.))
            .child(div().flex_1().min_w(px(180.)).child(SearchField::new(
                &self.search,
                t(cx, "cleanup.historySearchLabel"),
            )))
            .child(
                Select::new(
                    "history-filter",
                    t(cx, "cleanup.historyFilterLabel"),
                    self.filter,
                    options,
                    move |filter, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.filter = filter;
                            cx.notify();
                        });
                    },
                )
                .compact(),
            )
    }

    fn session(
        &self,
        index: usize,
        entry: &CleanupJournalEntry,
        cx: &mut Context<Self>,
    ) -> DisclosureItem {
        let colors = tokens(cx).clone();
        let key = format!("{}-{}-{}-{index}", entry.at, entry.mode, entry.bytes);
        let (mode, tone) = match entry.mode.as_str() {
            "trash" => ("journalModeTrash", TagTone::Neutral),
            "permanent" => ("journalModePermanent", TagTone::Danger),
            "trash_empty" => ("journalModeTrashEmpty", TagTone::Warning),
            _ => ("journalModeUnknown", TagTone::Quiet),
        };
        let mode = t(cx, &format!("cleanup.{mode}"));
        let category = entry.category.as_deref();
        let category = category.and_then(|name| known_category(name, cx));
        let (removed, size) = (count(entry.removed as u64), bytes(entry.bytes));
        let mut counts = t_with(
            cx,
            "cleanup.historySessionCounts",
            &[("removed", &removed), ("size", &size)],
        )
        .to_string();
        if entry.failed > 0 {
            let lost = count(entry.failed as u64);
            let lost = t_with(cx, "cleanup.historyFailed", &[("count", &lost)]);
            counts = format!("{counts} · {lost}");
        }
        let when = ago_of(&entry.at, cx);
        let label = format!("{mode}, {when}, {counts}");
        let summary = div()
            .flex_1()
            .min_w_0()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .child(tag(mode, tone, cx))
            .children(category.map(|name| tag(name, TagTone::Quiet, cx)))
            .child(div().text_color(colors.muted).child(when))
            .child(div().flex_1())
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_color(colors.text_soft)
                    .child(counts),
            );
        let (this, toggled) = (cx.weak_entity(), key.clone());
        let item = DisclosureItem::new(
            key.clone(),
            label,
            self.open.contains(&key),
            summary,
            move |open, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    if open {
                        this.open.insert(toggled.clone());
                    } else {
                        this.open.remove(&toggled);
                    }
                    cx.notify();
                });
            },
        );
        if entry.items.is_empty() {
            return item;
        }
        let more = entry.items.len().saturating_sub(SHOWN_PATHS) as u64;
        let paths = entry.items.iter().take(SHOWN_PATHS).map(|path| {
            div()
                .flex_row_dir(cx)
                .items_center()
                .justify_between()
                .gap(px(12.))
                .text_size(FS_MICRO)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(colors.muted)
                        .child(ltr(&path.path)),
                )
                .child(div().flex_none().child(bytes(path.allocated)))
        });
        item.content(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .px(px(12.))
                .pt(px(6.))
                .pb(px(10.))
                .children(paths)
                .when(more > 0, |this| {
                    let formatted = count(more);
                    let text = t_count(cx, "reclaim.moreItems", more, &[("formatted", &formatted)]);
                    this.child(div().mt(px(6.)).text_center().child(field_hint(text, cx)))
                }),
        )
    }

    fn sessions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut parts = Vec::new();
        if let Some(activity) = &self.activity.data
            && activity.session_count > 0
        {
            let stat = |key: &str, value: String| Stat {
                label: t(cx, key),
                value: value.into(),
                ..Stat::default()
            };
            let totals = [
                stat("cleanup.historyTrashed", bytes(activity.trashed_bytes)),
                stat("cleanup.historyReclaimed", bytes(activity.deleted_bytes)),
                stat(
                    "cleanup.historySessions",
                    count(activity.session_count as u64),
                ),
            ];
            let band = stat_list(totals, StatLayout::Band, cx).flex_none();
            parts.push(band.mb(px(12.)).into_any_element());
        }
        let journal = self.journal.data.clone();
        let entries = journal.as_ref().map_or(&[][..], |page| &page.entries);
        if !entries.is_empty() {
            parts.push(self.filters(cx).into_any_element());
        }
        let query = self.search.read(cx).value().trim().to_lowercase();
        let shown: Vec<_> = entries
            .iter()
            .filter(|entry| self.filter.takes(entry) && found(entry, &query))
            .collect();
        let list = if let (None, Some(error)) = (&journal, &self.journal.error) {
            let this = cx.weak_entity();
            error_state(
                t(cx, "errors.generic"),
                error.message.clone(),
                cx,
                move |_, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.load_journal(cx);
                        cx.notify();
                    });
                },
            )
            .into_any_element()
        } else if journal.is_none() {
            LoadingState::new(t(cx, "common.loading"), LoadingShape::Rows, 5).into_any_element()
        } else if entries.is_empty() {
            self.nothing(cx).into_any_element()
        } else if shown.is_empty() {
            EmptyState::new(t(cx, "cleanup.historyNoMatches"))
                .illustration(Illustration::SearchEmpty)
                .into_any_element()
        } else {
            let rows: Vec<_> = shown
                .into_iter()
                .enumerate()
                .map(|(index, entry)| self.session(index, entry, cx))
                .collect();
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(rows)
                .into_any_element()
        };
        let more = journal.is_some_and(|page| page.has_more);
        parts.push(
            div()
                .id("history-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .pe(px(12.), cx)
                .child(list)
                .when(more, |this| {
                    this.child(
                        div().mt(px(10.)).pb(px(10.)).flex().justify_center().child(
                            Button::new("more", t(cx, "cleanup.historyLoadMore"))
                                .variant(ButtonVariant::Ghost)
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.limit += PAGE;
                                    this.load_journal(cx);
                                })),
                        ),
                    )
                })
                .into_any_element(),
        );
        parts
    }

    fn refill(&self, candidate: &RefillCandidate, cx: &mut Context<Self>) -> impl IntoElement {
        let days = (candidate.interval_days.round() as u64).max(1);
        let key = if days == 1 {
            "cleanup.receiptsRefillMetaOne"
        } else {
            "cleanup.receiptsRefillMeta"
        };
        let (times, size) = (
            count(candidate.cleaned as u64),
            bytes(candidate.repeat_bytes),
        );
        let meta = t_with(
            cx,
            key,
            &[("count", &times), ("size", &size), ("days", &count(days))],
        );
        let ignored = settings(cx).protect_user_paths.contains(&candidate.path);
        let path = candidate.path.clone();
        div()
            .id(SharedString::from(candidate.path.clone()))
            .flex_row_dir(cx)
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .truncate()
                            .text_size(FS_BODY)
                            .child(ltr(compact_path(&candidate.path, 72))),
                    )
                    .child(
                        div()
                            .text_size(FS_META)
                            .text_color(tokens(cx).muted)
                            .child(meta),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .when(candidate.present_now, |this| {
                        this.child(tag(t(cx, "cleanup.receiptsBackNow"), TagTone::Warning, cx))
                    })
                    .map(|this| {
                        if ignored {
                            return this.child(tag(
                                t(cx, "cleanup.receiptsIgnored"),
                                TagTone::Quiet,
                                cx,
                            ));
                        }
                        this.child(
                            TextButton::new("ignore", t(cx, "cleanup.receiptsIgnore"))
                                .disabled(self.ignoring)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_ignored(path.clone(), true, cx);
                                })),
                        )
                    }),
            )
    }

    fn impact(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(receipts) = self.receipts.data.clone() else {
            let state = match &self.receipts.error {
                Some(error) => {
                    let this = cx.weak_entity();
                    error_state(
                        t(cx, "errors.generic"),
                        error.message.clone(),
                        cx,
                        move |_, cx| {
                            let _ = this.update(cx, |this, cx| {
                                this.load_receipts(cx);
                                cx.notify();
                            });
                        },
                    )
                    .into_any_element()
                }
                None => LoadingState::new(t(cx, "common.loading"), LoadingShape::Rows, 4)
                    .into_any_element(),
            };
            return vec![state];
        };
        if receipts.entry_count == 0 {
            return vec![self.nothing(cx).into_any_element()];
        }
        let colors = tokens(cx).clone();
        let stat = |key: &str, size: u64| Stat {
            label: t(cx, key),
            value: bytes(size).into(),
            ..Stat::default()
        };
        let totals = [
            stat("cleanup.receiptsFreed", receipts.confirmed_freed_bytes),
            stat("cleanup.historyTrashed", receipts.trashed_bytes),
            stat("cleanup.receiptsRefilled", receipts.refill_bytes),
        ];
        let sizes = receipts.categories.iter().map(|row| row.bytes);
        let largest = sizes.max().unwrap_or(1).max(1) as f64;
        let categories = receipts.categories.iter().take(SHOWN_CATEGORIES);
        let categories = categories.map(|row| {
            let share = (row.bytes as f64 / largest).max(0.02) as f32;
            let (size, times) = (bytes(row.bytes), count(row.cleaned as u64));
            let meta = t_with(
                cx,
                "cleanup.receiptsCategoryMeta",
                &[("size", &size), ("count", &times)],
            );
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(10.))
                .text_size(FS_META)
                .child(
                    div()
                        .flex_none()
                        .w(px(150.))
                        .truncate()
                        .child(receipt_category(&row.category, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .flex_row_dir(cx)
                        .h(px(6.))
                        .rounded_full()
                        .bg(colors.surface_sunken)
                        .child(
                            div()
                                .h_full()
                                .w(relative(share))
                                .rounded_full()
                                .bg(colors.accent),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .text_color(colors.muted)
                        .child(meta),
                )
        });
        let section = || div().flex_none().flex().flex_col().gap(px(8.));
        let mut heading = SectionHeading::new(t(cx, "cleanup.receiptsCameBack")).compact();
        if receipts.refill_count > 0 {
            heading = heading.count(count(receipts.refill_count as u64));
        }
        let by_category = (!receipts.categories.is_empty()).then(|| {
            let total = count(receipts.categories.len() as u64);
            let title = t(cx, "cleanup.receiptsByCategory");
            section()
                .child(SectionHeading::new(title).count(total).compact())
                .children(categories)
        });
        let refills: Vec<_> = receipts
            .refills
            .iter()
            .map(|candidate| self.refill(candidate, cx).into_any_element())
            .collect();
        vec![
            stat_list(totals, StatLayout::Band, cx)
                .flex_none()
                .mb(px(12.))
                .into_any_element(),
            div()
                .id("impact-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .gap(px(16.))
                .pe(px(12.), cx)
                .pb(px(8.))
                .children(by_category)
                .child(
                    section()
                        .child(heading)
                        .when(refills.is_empty(), |this| {
                            this.child(field_hint(t(cx, "cleanup.receiptsNoRefills"), cx))
                        })
                        .children(refills),
                )
                .child(field_hint(t(cx, "cleanup.receiptsNote"), cx).flex_none())
                .into_any_element(),
        ]
    }
}

impl Modal for CleanupHistory {
    fn frame(&self, window: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t(cx, "cleanup.historyTitle"));
        frame.bare = true;
        frame.width = px(620.);
        frame.height = Some((window.viewport_size().height - px(100.)).min(px(640.)));
        frame.feedback = Some(self.feedback.clone());
        frame
    }
}

impl Render for CleanupHistory {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let page = self.journal.data.as_ref();
        let has_entries = page.is_some_and(|page| !page.entries.is_empty());
        let activity = self.activity.data.as_ref();
        let has_views = has_entries || activity.is_some_and(|it| it.session_count > 0);
        let export = |id: &'static str, key: &str, format, cx: &mut Context<Self>| {
            TextButton::new(id, t(cx, key))
                .disabled(self.exporting)
                .on_click(cx.listener(move |this, _, _, cx| this.export(format, cx)))
        };
        let head = div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .justify_between()
            .gap(px(16.))
            .mb(px(14.))
            .child(dialog_title(t(cx, "cleanup.historyTitle")))
            .child(
                div()
                    .flex_none()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .when(has_entries, |this| {
                        this.child(export(
                            "csv",
                            "cleanup.historyExportCsv",
                            ExportFormat::Csv,
                            cx,
                        ))
                        .child(export(
                            "json",
                            "cleanup.historyExportJson",
                            ExportFormat::Json,
                            cx,
                        ))
                    })
                    .child(dialog_close(false, cx)),
            );
        let scope = (!self.roots.is_empty()).then(|| {
            let roots = ltr(compact_path(&self.roots.join(", "), 72));
            div()
                .flex_1()
                .min_w_0()
                .flex_row_dir(cx)
                .gap(px(4.))
                .text_size(FS_META)
                .text_color(colors.muted)
                .child(div().flex_none().child(t(cx, "cleanup.historyScope")))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(colors.text_soft)
                        .child(roots),
                )
        });
        let this = cx.weak_entity();
        let views = has_views.then(|| {
            SegmentedControl::new(
                "history-views",
                t(cx, "cleanup.viewLabel"),
                self.impact,
                [
                    Segment::new(false, t(cx, "cleanup.viewSessions")),
                    Segment::new(true, t(cx, "cleanup.viewImpact")),
                ],
                move |impact, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.impact = impact;
                        cx.notify();
                    });
                },
            )
        });
        let has_top = scope.is_some() || views.is_some();
        let body = if self.impact && has_views {
            self.impact(cx)
        } else {
            self.sessions(cx)
        };
        let notes = [EXPORT_SLOT, IGNORE_SLOT].map(|slot| {
            inline_feedback(
                &self.feedback,
                Some(slot.into()),
                FeedbackPlace::Section,
                cx,
            )
            .map(|note| div().flex_none().mt(px(8.)).child(note))
        });
        dialog_content()
            .flex_1()
            .child(head)
            .when(has_top, |this| {
                this.child(
                    div()
                        .flex_none()
                        .flex_row_dir(cx)
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .pb(px(12.))
                        .children(scope)
                        .children(views),
                )
            })
            .children(body)
            .children(notes.into_iter().flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dustbunny_core::cleanup::CleanupJournalItem;

    #[test]
    fn a_session_is_found_by_mode_category_and_path() {
        let entry = CleanupJournalEntry {
            at: String::new(),
            scan_id: String::new(),
            mode: "trash".into(),
            category: None,
            bytes: 0,
            removed: 1,
            failed: 0,
            items: vec![CleanupJournalItem {
                path: "/Users/me/Old.dmg".into(),
                category: Some(CleanupCategory::Manual),
                allocated: 0,
            }],
        };
        assert!(Filter::All.takes(&entry));
        assert!(Filter::Mode("trash").takes(&entry));
        assert!(!Filter::Mode("trash_empty").takes(&entry));
        assert!(Filter::Category("manual").takes(&entry));
        assert!(!Filter::Category("app_reset").takes(&entry));
        assert!(found(&entry, "old.dmg") && found(&entry, "") && !found(&entry, "zip"));
    }
}
