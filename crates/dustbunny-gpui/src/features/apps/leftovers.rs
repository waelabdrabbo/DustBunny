use crate::components::{
    Button, ButtonVariant, CleanupSummary, DeleteReview, EmptyState, Feedback, FeedbackTone,
    IconButton, Illustration, LoadingShape, LoadingState, Message, Notice, NoticeTone,
    NoticeVariant, ReviewGroup, ReviewItem, SearchField, SelectionBar, TagTone, cut_text, icon,
    open_modal, reveal_label, selection_mark, selection_summary, tag, toolbar, toolbar_skeleton,
};
use crate::features::cleanup::{failures, item_count};
use crate::features::parts::{
    Check, GroupRow, ItemRow, card_feedback, list_card, path_text, query, refresh_button,
    review_ends, review_fails, review_runs, review_tile, selected_note, tile,
};
use crate::format::{bytes, count, ltr};
use crate::i18n::{t, t_count, t_with};
use crate::services::ApiResult;
use crate::services::apps::{apps_clean_orphaned_leftovers, apps_orphaned_leftovers};
use crate::services::open::reveal_path;
use crate::store::{Loaded, call, failed, load, load_then, remove, settings, store};
use crate::theme::{FS_MICRO, tokens};
use dustbunny_core::cleanup::CleanupResult;
use dustbunny_core::macos_extensions::{OrphanedLeftoverGroup, OrphanedLeftoverItem};
use dustbunny_core::settings::DeleteMode;
use gpui::{
    AnyElement, AnyWindowHandle, AppContext as _, Context, Entity, IntoElement, ParentElement as _,
    Render, Role, SharedString, Subscription, WeakEntity, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

const SLOT: &str = "apps.leftovers";

/// What apps that are gone left in the Library.
pub struct Leftovers {
    groups: Loaded<Vec<OrphanedLeftoverGroup>>,
    search: Entity<InputState>,
    selected: HashSet<String>,
    expanded: HashSet<String>,
    review: WeakEntity<DeleteReview>,
    executing: bool,
    feedback: Entity<Feedback>,
    _subscriptions: [Subscription; 3],
}

fn names(group: &OrphanedLeftoverGroup, query: &str) -> bool {
    group.name.to_lowercase().contains(query) || group.id.to_lowercase().contains(query)
}

fn holds(group: &OrphanedLeftoverGroup, query: &str) -> bool {
    let mut items = group.items.iter();
    names(group, query) || items.any(|item| item.path.to_lowercase().contains(query))
}

impl Leftovers {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t(cx, "apps.searchPlaceholder");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let feedback = cx.new(|_| Feedback::default());
        let mut this = Self {
            groups: Loaded::default(),
            selected: HashSet::new(),
            expanded: HashSet::new(),
            review: WeakEntity::new_invalid(),
            executing: false,
            _subscriptions: [
                cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }),
                cx.observe(&feedback, |_, _, cx| cx.notify()),
                cx.subscribe(&store(cx), |this: &mut Self, _, event, cx| {
                    if matches!(event, crate::services::Event::SmartDelete(_)) {
                        this.load(cx);
                    }
                }),
            ],
            search,
            feedback,
        };
        this.load(cx);
        this
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        load(self, |this| &mut this.groups, cx, apps_orphaned_leftovers);
    }

    fn tell(&self, message: Message, cx: &mut Context<Self>) {
        self.feedback.update(cx, |feedback, cx| {
            feedback.notify(Some(SLOT.into()), message, cx);
        });
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        load_then(
            self,
            |this| &mut this.groups,
            cx,
            apps_orphaned_leftovers,
            |this, cx| {
                if this.groups.error.is_none() {
                    let done = t(cx, "apps.leftoversRefreshed");
                    this.tell(Message::new(FeedbackTone::Success).text(done), cx);
                }
            },
        );
        cx.notify();
    }

    fn items(&self) -> impl Iterator<Item = &OrphanedLeftoverItem> {
        let groups = self.groups.data.iter().flat_map(|groups| groups.iter());
        groups.flat_map(|group| &group.items)
    }

    fn chosen(&self) -> Vec<(&OrphanedLeftoverGroup, Vec<&OrphanedLeftoverItem>)> {
        let groups = self.groups.data.iter().flat_map(|groups| groups.iter());
        groups
            .filter_map(|group| {
                let picked: Vec<_> = group
                    .items
                    .iter()
                    .filter(|item| self.selected.contains(&item.path))
                    .collect();
                (!picked.is_empty()).then_some((group, picked))
            })
            .collect()
    }

    fn toggle(&mut self, path: &str, cx: &mut Context<Self>) {
        if !self.selected.remove(path) {
            self.selected.insert(path.to_owned());
        }
        cx.notify();
    }

    fn reveal(&mut self, path: String, cx: &mut Context<Self>) {
        call(
            cx,
            move |_| reveal_path(&PathBuf::from(path)).map_err(|error| error.to_string()),
            |this, result, cx| {
                if let Err(error) = result {
                    this.tell(failed(t(cx, "errors.generic"), error), cx);
                }
            },
        );
    }

    fn open_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.chosen();
        if self.executing || chosen.is_empty() {
            return;
        }
        let groups: Vec<_> = chosen
            .into_iter()
            .map(|(group, items)| ReviewGroup {
                key: group.id.clone().into(),
                title: group.name.clone().into(),
                aside: None,
                subtitle: Some(ltr(&group.id).into()),
                visual: Some(Rc::new(|cx| review_tile("package-bold", cx))),
                size: bytes(items.iter().map(|item| item.allocated).sum()).into(),
                items: items
                    .into_iter()
                    .map(|item| ReviewItem {
                        key: item.path.clone().into(),
                        path: item.path.clone(),
                        display: None,
                        safety: Some("review".into()),
                        tag: Some(item.location.clone().into()),
                        note: None,
                        size: bytes(item.allocated).into(),
                    })
                    .collect(),
            })
            .collect();
        let total = self.chosen_bytes();
        let execute = cx.weak_entity();
        let review = cx.new(|cx| {
            let mut review =
                DeleteReview::new(settings(cx).delete_mode, move |mode, window, cx| {
                    let _ = execute.update(cx, |this, cx| this.execute(mode, window, cx));
                });
            review.groups = groups;
            review.total_bytes = total;
            review
        });
        self.review = review.downgrade();
        open_modal(review, window, cx);
    }

    fn chosen_bytes(&self) -> u64 {
        let chosen = self
            .items()
            .filter(|item| self.selected.contains(&item.path));
        chosen.map(|item| item.allocated).sum()
    }

    fn execute(&mut self, mode: DeleteMode, window: &Window, cx: &mut Context<Self>) {
        let paths: Vec<_> = self
            .items()
            .filter(|item| self.selected.contains(&item.path))
            .map(|item| item.path.clone())
            .collect();
        if self.executing || paths.is_empty() {
            return;
        }
        self.executing = true;
        review_runs(&self.review, cx);
        let before = self.items().map(|item| item.allocated).sum();
        let window = window.window_handle();
        // Held so the run is reported even when nothing else keeps it.
        let held = cx.entity();
        remove(
            cx,
            move |app| apps_clean_orphaned_leftovers(app, paths, mode, true),
            move |this, result, cx| {
                let _ = &held;
                this.finished(mode, before, result, window, cx);
            },
        );
    }

    fn finished(
        &mut self,
        mode: DeleteMode,
        before: u64,
        result: ApiResult<CleanupResult>,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        self.executing = false;
        cx.notify();
        let result = match result {
            Ok(result) => result,
            Err(error) => return review_fails(&self.review, error.message, cx),
        };
        self.selected.clear();
        self.load(cx);
        let mut summary = CleanupSummary::new(
            mode,
            result.removed as u64,
            result.failed as u64,
            result.bytes,
        );
        summary.before_bytes = before;
        summary.errors = failures(result.errors);
        review_ends(window, summary, cx);
    }

    fn group(
        &self,
        group: &OrphanedLeftoverGroup,
        query: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = tokens(cx).muted;
        let open = self.expanded.contains(&group.id) || (!query.is_empty() && !names(group, query));
        let paths: Rc<[String]> = group.items.iter().map(|item| item.path.clone()).collect();
        let picked = paths
            .iter()
            .filter(|it| self.selected.contains(*it))
            .count();
        let all = picked > 0 && picked == paths.len();
        let (check, opener, id) = (cx.weak_entity(), cx.weak_entity(), group.id.clone());
        let total = group.items.len() as u64;
        let rows = group.items.iter().map(|item| self.row(item, cx)).collect();
        GroupRow::new(
            group.id.clone(),
            group.name.clone(),
            open,
            Check {
                label: group.name.clone().into(),
                on: all,
                partial: picked > 0 && !all,
                disabled: false,
                toggle: Rc::new(move |_, cx| {
                    let _ = check.update(cx, |this, cx| {
                        for path in paths.iter() {
                            if all {
                                this.selected.remove(path);
                            } else {
                                this.selected.insert(path.clone());
                            }
                        }
                        cx.notify();
                    });
                }),
            },
            tile(icon("package-bold", px(16.), muted), cx),
            bytes(group.total_bytes),
            move |_, cx| {
                let _ = opener.update(cx, |this, cx| {
                    if !this.expanded.remove(&id) {
                        this.expanded.insert(id.clone());
                    }
                    cx.notify();
                });
            },
        )
        .extras((picked > 0).then(|| {
            let picked = picked as u64;
            selected_note(t_count(
                cx,
                "runtimes.groupSelected",
                picked,
                &[("formatted", &count(picked))],
            ))
        }))
        .subtitle(Some(
            div()
                .flex_row_dir(cx)
                .gap(px(6.))
                .text_size(FS_MICRO)
                .text_color(muted)
                .child(div().flex_none().child(t_count(
                    cx,
                    "runtimes.groupItems",
                    total,
                    &[("formatted", &count(total))],
                )))
                .child("·")
                .child(cut_text("id", ltr(&group.id), ltr(&group.id)))
                .into_any_element(),
        ))
        .rows(rows)
        .into_any_element()
    }

    fn row(&self, item: &OrphanedLeftoverItem, cx: &mut Context<Self>) -> AnyElement {
        let (check, path) = (cx.weak_entity(), item.path.clone());
        let shown = item.path.clone();
        ItemRow::new(
            item.path.clone(),
            Check {
                label: item.path.clone().into(),
                on: self.selected.contains(&item.path),
                partial: false,
                disabled: false,
                toggle: Rc::new(move |_, cx| {
                    let _ = check.update(cx, |this, cx| this.toggle(&path, cx));
                }),
            },
            div()
                .min_w_0()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(8.))
                .child(path_text(&item.path, 72))
                .child(tag(item.location.clone(), TagTone::Quiet, cx)),
            bytes(item.allocated),
        )
        .action(Some(
            IconButton::new("reveal", "folder-open-bold", reveal_label(cx))
                .small()
                .on_click(cx.listener(move |this, _, _, cx| this.reveal(shown.clone(), cx)))
                .into_any_element(),
        ))
        .into_any_element()
    }

    fn footer(&self, cx: &mut Context<Self>) -> SelectionBar {
        let chosen = self.chosen();
        if chosen.is_empty() {
            let total = self.items().count() as u64;
            let bar = SelectionBar::new().hint(t(cx, "apps.footerHint"));
            if total == 0 {
                return bar;
            }
            return bar
                .label(item_count(total, cx))
                .value(bytes(self.items().map(|item| item.allocated).sum()));
        }
        let muted = tokens(cx).muted;
        let names: Vec<SharedString> = chosen
            .iter()
            .map(|(group, _)| group.name.clone().into())
            .collect();
        let marks = names
            .iter()
            .take(10)
            .map(|_| selection_mark(icon("package-bold", px(12.), muted), cx).into_any_element());
        SelectionBar::new()
            .value(bytes(self.chosen_bytes()))
            .hint(div().children(selection_summary(&names, marks.collect(), cx)))
            .child(
                Button::new("clear", t(cx, "common.clear"))
                    .variant(ButtonVariant::Ghost)
                    .small()
                    .disabled(self.executing)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selected.clear();
                        cx.notify();
                    })),
            )
            .child(
                Button::new("review", t(cx, "cleanup.review"))
                    .variant(ButtonVariant::Primary)
                    .small()
                    .loading(self.executing)
                    .on_click(cx.listener(|this, _, window, cx| this.open_review(window, cx))),
            )
    }
}

impl Render for Leftovers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = query(&self.search, cx);
        let waiting = self.groups.is_waiting();
        let found = self.groups.data.clone().unwrap_or_default();
        let body = if waiting {
            LoadingState::new(t(cx, "apps.measuring"), LoadingShape::TallRows, 6).into_any_element()
        } else if let Some(error) = &self.groups.error {
            EmptyState::new(t(cx, "errors.generic"))
                .illustration(Illustration::Error)
                .body(error.message.clone())
                .large()
                .action(
                    Button::new("retry", t(cx, "common.retry"))
                        .variant(ButtonVariant::Primary)
                        .on_click(cx.listener(|this, _, _, cx| this.load(cx))),
                )
                .into_any_element()
        } else {
            let groups: Vec<_> = found
                .iter()
                .filter(|group| query.is_empty() || holds(group, &query))
                .map(|group| self.group(group, &query, cx))
                .collect();
            if !groups.is_empty() {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .pb(px(8.))
                    .children(groups)
                    .into_any_element()
            } else if found.is_empty() || query.is_empty() {
                EmptyState::new(t(cx, "apps.leftoversEmpty"))
                    .illustration(Illustration::Clean)
                    .body(t(cx, "apps.leftoversEmptyBody"))
                    .large()
                    .into_any_element()
            } else {
                EmptyState::new(t(cx, "cleanup.historyNoMatches"))
                    .illustration(Illustration::SearchEmpty)
                    .large()
                    .action(
                        Button::new("clear", t(cx, "common.clear")).on_click(cx.listener(
                            |this, _, window, cx| {
                                this.search
                                    .update(cx, |search, cx| search.set_value("", window, cx));
                                cx.notify();
                            },
                        )),
                    )
                    .into_any_element()
            }
        };
        let head = if waiting {
            toolbar_skeleton(&[28.], cx)
        } else {
            toolbar(true, cx)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(180.))
                        .child(SearchField::new(&self.search, t(cx, "apps.searchLabel"))),
                )
                .child(refresh_button(
                    t(cx, "apps.refresh"),
                    self.groups.is_loading(),
                    false,
                    cx,
                    cx.listener(|this, _, _, cx| this.refresh(cx)),
                ))
        };
        let smart = store(cx).read(cx).shared.smart_delete.clone();
        let smart = smart.map(|(app, left)| {
            div().flex_none().px(px(16.)).py(px(8.)).child(
                Notice::new(NoticeVariant::Inline, NoticeTone::Neutral)
                    .icon("package-bold")
                    .title(Some(t_with(cx, "apps.smartDeleteTitle", &[("name", &app)])))
                    .body(Some(t_with(
                        cx,
                        "apps.smartDeleteBody",
                        &[("count", &count(left as u64))],
                    )))
                    .child(
                        IconButton::new("dismiss", "x-bold", t(cx, "common.dismiss"))
                            .small()
                            .on_click(|_, _, cx| {
                                store(cx).update(cx, |store, cx| {
                                    store.shared.smart_delete = None;
                                    cx.notify();
                                });
                            }),
                    ),
            )
        });
        list_card("apps-leftovers", t(cx, "apps.viewLeftovers"), cx)
            .child(head)
            .children(card_feedback(&self.feedback, SLOT, cx))
            .children(smart)
            .child(
                div()
                    .id("leftovers-scroll")
                    .role(Role::List)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(body),
            )
            .child(self.footer(cx))
    }
}
