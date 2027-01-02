use super::marks::{item_title, runtime_mark, runtime_name, wire};
use super::review::RuntimeReview;
use crate::components::{
    Button, ButtonVariant, EmptyState, Feedback, FeedbackTone, Hint, Hinted as _, IconButton,
    Illustration, LoadingShape, LoadingState, Message, Notice, NoticeTone, NoticeVariant,
    SearchField, Segment, SegmentedControl, Select, SelectOption, SelectionBar, TagTone, cut_text,
    reveal_label, row_feedback, selection_summary, spinner, tag, toolbar, toolbar_skeleton,
};
use crate::features::cleanup::item_count;
use crate::features::parts::{
    Check, GroupRow, ItemRow, all_check, card_feedback, list_card, measuring, query,
    refresh_button, section_head, selected_note, tile,
};
use crate::format::{ago, bytes, count, ltr};
use crate::i18n::{t, t_count, t_with};
use crate::services::Event;
use crate::services::open::reveal_path;
use crate::services::runtimes::runtimes_probe;
use crate::store::{call, failed, store};
use crate::theme::{FONT_MONO, FS_MICRO, RADIUS_SM, tokens};
use dustbunny_core::cleanup::SafetyLevel;
use dustbunny_core::runtimes::{
    RuntimeGroup, RuntimeItem, RuntimeItemKind, RuntimeKind, RuntimeStatus,
};
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, IntoElement, ParentElement as _,
    Render, Role, SharedString, Subscription, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

const REFRESH: &str = "runtimes.refresh";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    Ai,
    Containers,
    Sdks,
}

const FAMILIES: [(Family, &str); 3] = [
    (Family::Ai, "runtimes.sectionAi"),
    (Family::Containers, "runtimes.sectionContainers"),
    (Family::Sdks, "runtimes.sectionSdks"),
];

fn family(runtime: RuntimeKind) -> Family {
    match runtime {
        RuntimeKind::Ollama
        | RuntimeKind::LmStudio
        | RuntimeKind::HuggingFace
        | RuntimeKind::ComfyUi
        | RuntimeKind::LocalAi => Family::Ai,
        RuntimeKind::Xcode | RuntimeKind::PackageManager => Family::Sdks,
        _ => Family::Containers,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Size,
    Recent,
}

fn arrange(items: &mut [RuntimeItem], sort: Sort) {
    items.sort_by(|left, right| {
        let first = match sort {
            Sort::Size => right.bytes.cmp(&left.bytes),
            Sort::Recent => right.mtime.unwrap_or(0).cmp(&left.mtime.unwrap_or(0)),
        };
        first.then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
}

fn group_key(group: &RuntimeGroup) -> String {
    match &group.location {
        Some(location) => format!("{}:{location}", wire(group.runtime)),
        None => wire(group.runtime),
    }
}

/// What a bulk checkbox takes: a runtime in use is only chosen by hand.
fn free_ids<'a>(items: impl IntoIterator<Item = &'a RuntimeItem>) -> Rc<[String]> {
    let free = items.into_iter().filter(|item| !item.in_use);
    free.map(|item| item.id.clone()).collect()
}

pub struct RuntimesPanel {
    search: Entity<InputState>,
    sort: Sort,
    family: Option<Family>,
    safety: Option<SafetyLevel>,
    selected: HashSet<String>,
    expanded: HashSet<String>,
    refreshing: bool,
    /// A refresh answered from saved sizes and is still measuring.
    awaiting: bool,
    feedback: Entity<Feedback>,
    _subscriptions: [Subscription; 4],
}

impl RuntimesPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        store(cx).update(cx, |store, cx| store.load_runtimes(cx));
        let placeholder = t(cx, "runtimes.searchPlaceholder");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let feedback = cx.new(|_| Feedback::default());
        Self {
            sort: Sort::Size,
            family: None,
            safety: None,
            selected: HashSet::new(),
            expanded: HashSet::new(),
            refreshing: false,
            awaiting: false,
            _subscriptions: [
                cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }),
                cx.observe(&feedback, |_, _, cx| cx.notify()),
                cx.observe(&store(cx), |this: &mut Self, _, cx| {
                    let groups = Self::groups(cx);
                    let known: HashSet<&str> =
                        items(&groups).map(|item| item.id.as_str()).collect();
                    this.selected.retain(|id| known.contains(id.as_str()));
                    cx.notify();
                }),
                cx.subscribe(&store(cx), |this: &mut Self, _, event: &Event, cx| {
                    if matches!(event, Event::RuntimesUpdated(_)) {
                        this.awaiting = false;
                        cx.notify();
                    }
                }),
            ],
            search,
            feedback,
        }
    }

    fn groups(cx: &App) -> Rc<Vec<RuntimeGroup>> {
        let runtimes = &store(cx).read(cx).shared.runtimes;
        runtimes.data.clone().unwrap_or_default()
    }

    fn tell(&self, slot: impl Into<SharedString>, message: Message, cx: &mut Context<Self>) {
        self.feedback.update(cx, |feedback, cx| {
            feedback.notify(Some(slot.into()), message, cx);
        });
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.refreshing = true;
        // Set before the read: the measuring pass can finish ahead of it.
        self.awaiting = true;
        cx.notify();
        call(
            cx,
            |app| runtimes_probe(app, Some(true)),
            |this, result, cx| {
                this.refreshing = false;
                let message = match result {
                    Ok(groups) => {
                        this.awaiting &= !groups.is_empty();
                        if this.awaiting || groups.is_empty() {
                            store(cx).update(cx, |store, cx| store.set_runtimes(groups, cx));
                        }
                        Message::new(FeedbackTone::Success).text(t(cx, "runtimes.refreshed"))
                    }
                    Err(error) => {
                        this.awaiting = false;
                        failed(t(cx, "runtimes.errorTitle"), error.message)
                    }
                };
                this.tell(REFRESH, message, cx);
                cx.notify();
            },
        );
    }

    fn reveal(&mut self, path: String, slot: String, cx: &mut Context<Self>) {
        call(
            cx,
            move |_| reveal_path(&PathBuf::from(path)).map_err(|error| error.to_string()),
            move |this, result, cx| {
                if let Err(error) = result {
                    this.tell(slot, failed(t(cx, "errors.generic"), error), cx);
                }
            },
        );
    }

    fn reveal_button(
        &self,
        path: Option<&String>,
        slot: String,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let path = path?.clone();
        Some(
            IconButton::new("reveal", "folder-open-bold", reveal_label(cx))
                .small()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.reveal(path.clone(), slot.clone(), cx);
                }))
                .into_any_element(),
        )
    }

    /// A checkbox over several items at once.
    fn check_many(&self, ids: Rc<[String]>, section: &str, cx: &mut Context<Self>) -> Check {
        let picked = ids.iter().filter(|id| self.selected.contains(*id)).count();
        let on = picked > 0 && picked == ids.len();
        let this = cx.weak_entity();
        Check {
            label: t_with(cx, "runtimes.selectAllIn", &[("section", section)]),
            on,
            partial: picked > 0 && !on,
            disabled: ids.is_empty(),
            toggle: Rc::new(move |_, cx| {
                let _ = this.update(cx, |this, cx| {
                    for id in ids.iter() {
                        if on {
                            this.selected.remove(id);
                        } else {
                            this.selected.insert(id.clone());
                        }
                    }
                    cx.notify();
                });
            }),
        }
    }

    /// The group as the search and the safety filter leave it.
    fn filtered(&self, group: &RuntimeGroup, query: &str, cx: &App) -> Option<RuntimeGroup> {
        let has = |text: &str| text.to_lowercase().contains(query);
        let named = query.is_empty()
            || has(&runtime_name(group.runtime, cx))
            || group.location.as_deref().is_some_and(has);
        let mut found = group.clone();
        found.items.retain(|item| {
            self.safety.is_none_or(|safety| item.safety == safety)
                && (named
                    || has(&item_title(item.kind, &item.name, cx))
                    || has(&item.name)
                    || item.detail.as_deref().is_some_and(has)
                    || item.path.as_deref().is_some_and(has))
        });
        let narrowed = !query.is_empty() || self.safety.is_some();
        let bare = named && self.safety.is_none() && group.items.is_empty();
        if narrowed && found.items.is_empty() && !bare {
            return None;
        }
        arrange(&mut found.items, self.sort);
        Some(found)
    }

    fn head(&self, groups: &[RuntimeGroup], cx: &mut Context<Self>) -> Div {
        let present: Vec<_> = FAMILIES
            .into_iter()
            .filter(|(kind, _)| groups.iter().any(|group| family(group.runtime) == *kind))
            .collect();
        let (by_family, by_safety, by_sort) =
            (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let families = (present.len() > 1).then(|| {
            let all = Segment::new(None, t(cx, "runtimes.categoryAll"));
            let rest = present
                .iter()
                .map(|(kind, key)| Segment::new(Some(*kind), t(cx, key)));
            SegmentedControl::new(
                "runtimes-category",
                t(cx, "runtimes.categoryFilterLabel"),
                self.family,
                std::iter::once(all).chain(rest),
                move |value, _, cx| {
                    let _ = by_family.update(cx, |this, cx| {
                        this.family = value;
                        cx.notify();
                    });
                },
            )
            .in_toolbar()
        });
        let safeties = [
            (None, "runtimes.safetyAll"),
            (Some(SafetyLevel::Safe), "cleanup.safetySafe"),
            (Some(SafetyLevel::Review), "cleanup.safetyReview"),
            (Some(SafetyLevel::Risky), "cleanup.safetyRisky"),
        ];
        let sorts = [
            (Sort::Size, "runtimes.sortSize"),
            (Sort::Recent, "runtimes.sortRecent"),
        ];
        let waits = items(groups).any(|item| item.measuring);
        toolbar(true, cx)
            .child(div().flex_1().min_w(px(180.)).child(SearchField::new(
                &self.search,
                t(cx, "runtimes.searchLabel"),
            )))
            .children(families)
            .child(
                Select::new(
                    "runtimes-safety",
                    t(cx, "runtimes.safetyFilterLabel"),
                    self.safety,
                    safeties.map(|(value, key)| SelectOption::new(value, t(cx, key))),
                    move |value, _, cx| {
                        let _ = by_safety.update(cx, |this, cx| {
                            this.safety = value;
                            cx.notify();
                        });
                    },
                )
                .icon("shield-check-bold")
                .compact(),
            )
            .child(
                Select::new(
                    "runtimes-sort",
                    t(cx, "apps.sortLabel"),
                    self.sort,
                    sorts.map(|(value, key)| SelectOption::new(value, t(cx, key))),
                    move |value, _, cx| {
                        let _ = by_sort.update(cx, |this, cx| {
                            this.sort = value;
                            cx.notify();
                        });
                    },
                )
                .icon("sort-ascending-bold")
                .compact(),
            )
            .when(waits, |this| {
                this.child(measuring(t(cx, "runtimes.measuring"), cx))
            })
            .child(refresh_button(
                t(cx, "runtimes.refresh"),
                self.refreshing || self.awaiting,
                false,
                cx,
                cx.listener(|this, _, _, cx| this.refresh(cx)),
            ))
    }

    fn group(&self, group: &RuntimeGroup, cx: &mut Context<Self>) -> AnyElement {
        let muted = tokens(cx).muted;
        let key = group_key(group);
        let slot = format!("group:{key}");
        let name = runtime_name(group.runtime, cx);
        let kind = family(group.runtime);
        let open = self.expanded.contains(&key);
        let ids = free_ids(&group.items);
        let picked = ids.iter().filter(|id| self.selected.contains(*id)).count() as u64;
        let total = group.items.len() as u64;
        let badge = (kind == Family::Containers).then(|| {
            let (tone, text) = match group.status {
                RuntimeStatus::Ready => (TagTone::Live, "runtimes.daemonRunning"),
                RuntimeStatus::TimedOut => (TagTone::Warning, "runtimes.daemonTimedOut"),
                RuntimeStatus::Failed => (TagTone::Danger, "runtimes.daemonFailed"),
                RuntimeStatus::DaemonStopped => (TagTone::Warning, "runtimes.daemonStopped"),
            };
            tag(t(cx, text), tone, cx).into_any_element()
        });
        let chosen = (picked > 0).then(|| {
            selected_note(t_count(
                cx,
                "runtimes.groupSelected",
                picked,
                &[("formatted", &count(picked))],
            ))
        });
        let subtitle = (total > 0).then(|| {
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
                .children(group.location.as_ref().map(|location| {
                    div()
                        .min_w_0()
                        .flex_row_dir(cx)
                        .gap(px(6.))
                        .child("·")
                        .child(cut_text("location", ltr(location), ltr(location)))
                }))
                .into_any_element()
        });
        let size = if group.items.iter().any(|item| item.measuring) {
            spinner(px(10.), muted).into_any_element()
        } else {
            bytes(group.total_bytes).into_any_element()
        };
        let status = (group.status != RuntimeStatus::Ready).then(|| {
            let text = format!("runtimes.status.{}", wire(group.status));
            div()
                .px(px(16.))
                .pb(px(8.))
                .child(
                    Notice::new(NoticeVariant::Note, NoticeTone::Warning)
                        .icon("warning-bold")
                        .body(Some(t_with(cx, &text, &[("runtime", &name)]))),
                )
                .into_any_element()
        });
        let note = match kind {
            _ if total > 0 => None,
            Family::Containers if group.status != RuntimeStatus::Ready => None,
            Family::Containers => Some("runtimes.nothingToPrune"),
            _ => Some("runtimes.nothingStored"),
        };
        let note = note.map(|note| {
            div()
                .px(px(16.))
                .py(px(8.))
                .text_size(FS_MICRO)
                .text_color(muted)
                .child(t(cx, note))
                .into_any_element()
        });
        let below: Vec<_> = row_feedback(&self.feedback, slot.clone().into(), cx)
            .map(IntoElement::into_any_element)
            .into_iter()
            .chain(status)
            .chain(note)
            .collect();
        let rows = group.items.iter().map(|item| self.item(item, cx)).collect();
        let (this, toggled) = (cx.weak_entity(), key.clone());
        GroupRow::new(
            key,
            name.clone(),
            open,
            self.check_many(ids, &name, cx),
            tile(runtime_mark(group.runtime, cx), cx),
            size,
            move |_, cx| {
                let _ = this.update(cx, |this, cx| {
                    if !this.expanded.remove(&toggled) {
                        this.expanded.insert(toggled.clone());
                    }
                    cx.notify();
                });
            },
        )
        .idle(total == 0)
        .extras(badge.into_iter().chain(chosen))
        .subtitle(subtitle)
        .action(self.reveal_button(group.location.as_ref(), slot, cx))
        .below((!below.is_empty()).then(|| div().children(below).into_any_element()))
        .rows(rows)
        .into_any_element()
    }

    fn item(&self, item: &RuntimeItem, cx: &mut Context<Self>) -> AnyElement {
        let colors = tokens(cx).clone();
        let title = item_title(item.kind, &item.name, cx);
        let plain = matches!(item.kind, RuntimeItemKind::Model | RuntimeItemKind::Dataset);
        let mut meta: Vec<AnyElement> = Vec::new();
        meta.extend(item.detail.clone().map(IntoElement::into_any_element));
        if let Some(total) = item.count {
            let key = format!("runtimes.count.{}", wire(item.kind));
            let text = t_count(cx, &key, total, &[("formatted", &count(total))]);
            let text = if text == key {
                count(total).into()
            } else {
                text
            };
            meta.push(text.into_any_element());
        }
        if let Some(when) = item.mtime.filter(|when| *when > 0) {
            let when = ago(when, cx);
            meta.push(t_with(cx, "runtimes.modified", &[("when", &when)]).into_any_element());
        }
        if item.shared_bytes > 0 {
            let size = bytes(item.shared_bytes);
            let text = t_with(cx, "runtimes.sharedLayers", &[("size", &size)]);
            let note = div().text_color(colors.warning).child(text);
            meta.push(note.into_any_element());
        }
        if let Some(line) = &item.command {
            meta.push(command(line, cx).into_any_element());
        }
        let size = if item.measuring {
            spinner(px(12.), colors.muted).into_any_element()
        } else {
            bytes(item.bytes).into_any_element()
        };
        let (this, id) = (cx.weak_entity(), item.id.clone());
        ItemRow::new(
            item.id.clone(),
            Check {
                label: t_with(cx, "runtimes.selectItem", &[("name", &title)]),
                on: self.selected.contains(&item.id),
                partial: false,
                disabled: false,
                toggle: Rc::new(move |_, cx| {
                    let _ = this.update(cx, |this, cx| {
                        if !this.selected.remove(&id) {
                            this.selected.insert(id.clone());
                        }
                        cx.notify();
                    });
                }),
            },
            div()
                .min_w_0()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(6.))
                .child(div().min_w_0().truncate().child(if plain {
                    ltr(&title).into()
                } else {
                    title.clone()
                }))
                .when(item.safety == SafetyLevel::Risky, |this| {
                    this.child(tag(t(cx, "apps.safetyRisky"), TagTone::Danger, cx))
                })
                .when(item.in_use, |this| {
                    this.child(tag(t(cx, "runtimes.inUse"), TagTone::Warning, cx))
                }),
            size,
        )
        .meta(meta)
        .action(self.reveal_button(item.path.as_ref(), item.id.clone(), cx))
        .below(
            row_feedback(&self.feedback, item.id.clone().into(), cx)
                .map(IntoElement::into_any_element),
        )
        .into_any_element()
    }

    fn footer(&self, groups: &[RuntimeGroup], cx: &mut Context<Self>) -> SelectionBar {
        let chosen: Vec<&RuntimeItem> = items(groups)
            .filter(|item| self.selected.contains(&item.id))
            .collect();
        let inventory: u64 = items(groups).map(|item| item.bytes).sum();
        if chosen.is_empty() {
            let total = items(groups).count() as u64;
            let bar = SelectionBar::new().hint(t(cx, "cleanup.selectHint"));
            if total == 0 {
                return bar;
            }
            let bar = bar.label(item_count(total, cx));
            let unknown = inventory == 0 && items(groups).any(|item| item.measuring);
            return if unknown {
                bar
            } else {
                bar.value(bytes(inventory))
            };
        }
        let owners: Vec<&RuntimeGroup> = groups
            .iter()
            .filter(|group| {
                let mut items = group.items.iter();
                items.any(|item| self.selected.contains(&item.id))
            })
            .collect();
        let names: Vec<_> = owners
            .iter()
            .map(|group| runtime_name(group.runtime, cx))
            .collect();
        let marks = owners
            .iter()
            .take(10)
            .map(|group| runtime_mark(group.runtime, cx).into_any_element());
        let waits = chosen.iter().any(|item| item.measuring);
        let ids: Vec<String> = chosen.iter().map(|item| item.id.clone()).collect();
        let review = Button::new("review", t(cx, "runtimes.review"))
            .variant(ButtonVariant::Primary)
            .small()
            .disabled(waits)
            .on_click(move |_, window, cx| {
                RuntimeReview::open(ids.clone(), inventory, window, cx);
            });
        let review = if waits {
            div()
                .id("review-hint")
                .child(review)
                .hinted(Hint::sentence(t(cx, "runtimes.measuring")), None)
                .into_any_element()
        } else {
            review.into_any_element()
        };
        SelectionBar::new()
            .value(bytes(chosen.iter().map(|item| item.bytes).sum()))
            .hint(div().children(selection_summary(&names, marks.collect(), cx)))
            .child(
                Button::new("clear", t(cx, "common.clear"))
                    .variant(ButtonVariant::Ghost)
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selected.clear();
                        cx.notify();
                    })),
            )
            .child(review)
    }

    /// The sections with their groups, and the title that stays above them.
    fn body(
        &self,
        groups: &[RuntimeGroup],
        cx: &mut Context<Self>,
    ) -> (Option<Div>, Vec<AnyElement>) {
        let query = query(&self.search, cx);
        let mut sections = Vec::new();
        for (kind, title) in FAMILIES {
            if self.family.is_some_and(|only| only != kind) {
                continue;
            }
            let shown: Vec<_> = groups
                .iter()
                .filter(|group| family(group.runtime) == kind)
                .filter_map(|group| self.filtered(group, &query, cx))
                .collect();
            if !shown.is_empty() {
                sections.push((t(cx, title), shown));
            }
        }
        let several = sections.len() > 1;
        let heading = match sections.as_slice() {
            [] => None,
            [(title, _)] => Some(title.clone()),
            _ => Some(t(cx, "runtimes.title")),
        };
        let heading = heading.map(|title| {
            let shown = sections.iter().flat_map(|(_, shown)| shown);
            let ids = free_ids(shown.flat_map(|group| &group.items));
            let check = self.check_many(ids, &title, cx);
            section_head(title, all_check(check, cx), cx)
        });
        let sections = sections
            .into_iter()
            .map(|(title, shown)| {
                let ids = free_ids(shown.iter().flat_map(|group| &group.items));
                let head = several.then(|| {
                    let check = self.check_many(ids, &title, cx);
                    section_head(title.clone(), all_check(check, cx), cx)
                });
                div()
                    .id(title.clone())
                    .role(Role::Region)
                    .aria_label(title)
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .pb(px(8.))
                    .children(head)
                    .children(shown.iter().map(|group| self.group(group, cx)))
                    .into_any_element()
            })
            .collect();
        (heading, sections)
    }
}

fn items(groups: &[RuntimeGroup]) -> impl Iterator<Item = &RuntimeItem> {
    groups.iter().flat_map(|group| &group.items)
}

pub fn command(line: &[String], cx: &App) -> Div {
    let colors = tokens(cx);
    div()
        .max_w_full()
        .truncate()
        .px(px(6.))
        .py(px(1.))
        .rounded(RADIUS_SM)
        .bg(colors.surface_sunken)
        .text_color(colors.text)
        .text_size(FS_MICRO)
        .font_family(FONT_MONO)
        .child(ltr(line.join(" ")))
}

impl Render for RuntimesPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let runtimes = store(cx).read(cx).shared.runtimes.clone();
        let card = list_card("runtimes-list", t(cx, "runtimes.title"), cx);
        let Some(groups) = runtimes.data else {
            let Some(error) = runtimes.error else {
                return card
                    .child(toolbar_skeleton(&[220., 136., 96., 28.], cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .child(LoadingState::new(
                                t(cx, "runtimes.probing"),
                                LoadingShape::TallRows,
                                4,
                            )),
                    )
                    .child(SelectionBar::new())
                    .into_any_element();
            };
            return card
                .justify_center()
                .child(
                    EmptyState::new(t(cx, "runtimes.errorTitle"))
                        .illustration(Illustration::Error)
                        .detail(error.message)
                        .large()
                        .bare()
                        .action(
                            Button::new("retry", t(cx, "common.retry"))
                                .variant(ButtonVariant::Primary)
                                .on_click(|_, _, cx| {
                                    store(cx).update(cx, |store, cx| store.load_runtimes(cx));
                                }),
                        ),
                )
                .into_any_element();
        };
        if groups.is_empty() {
            return card
                .justify_center()
                .child(
                    EmptyState::new(t(cx, "runtimes.emptyTitle"))
                        .illustration(Illustration::DevRuntimes)
                        .body(t(cx, "runtimes.emptyBody"))
                        .large()
                        .bare()
                        .action(
                            Button::new("refresh", t(cx, "runtimes.refresh"))
                                .loading(self.refreshing)
                                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                        ),
                )
                .children(card_feedback(&self.feedback, REFRESH, cx))
                .into_any_element();
        }
        let (heading, sections) = self.body(&groups, cx);
        let body = if sections.is_empty() {
            EmptyState::new(t(cx, "runtimes.noMatches"))
                .illustration(Illustration::SearchEmpty)
                .action(
                    Button::new("clear-filters", t(cx, "apps.clearFilters")).on_click(cx.listener(
                        |this, _, window, cx| {
                            (this.safety, this.family) = (None, None);
                            this.search
                                .update(cx, |search, cx| search.set_value("", window, cx));
                            cx.notify();
                        },
                    )),
                )
                .into_any_element()
        } else {
            div().children(sections).into_any_element()
        };
        card.child(self.head(&groups, cx))
            .children(card_feedback(&self.feedback, REFRESH, cx))
            .children(heading)
            .child(
                div()
                    .id("runtimes-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(body),
            )
            .child(self.footer(&groups, cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, bytes: u64, mtime: i64, in_use: bool) -> RuntimeItem {
        RuntimeItem {
            id: name.into(),
            runtime: RuntimeKind::Ollama,
            kind: RuntimeItemKind::Model,
            name: name.into(),
            detail: None,
            bytes,
            measuring: false,
            shared_bytes: 0,
            count: None,
            mtime: Some(mtime),
            safety: SafetyLevel::Safe,
            default_selected: false,
            command: None,
            path: None,
            requires_daemon: false,
            in_use,
        }
    }

    #[test]
    fn models_sort_by_size_or_age_and_a_bulk_check_skips_what_is_in_use() {
        let mut found = [
            item("b", 5, 3, false),
            item("a", 5, 1, true),
            item("c", 9, 2, false),
        ];
        let names = |items: &[RuntimeItem]| -> Vec<String> {
            items.iter().map(|item| item.name.clone()).collect()
        };
        arrange(&mut found, Sort::Size);
        assert_eq!(names(&found), ["c", "a", "b"]);
        arrange(&mut found, Sort::Recent);
        assert_eq!(names(&found), ["b", "c", "a"]);
        assert_eq!(*free_ids(&found), ["b".to_owned(), "c".to_owned()]);
    }
}
