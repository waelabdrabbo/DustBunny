//! What a scan found that can go: categories, their entries, and the choice of
//! what to remove.

use super::duplicates::Duplicates;
use super::history::open_history;
use super::removal::{Request, Target, review_removal};
use super::trash::{TrashChanged, TrashPane};
use crate::components::{
    Button, ButtonVariant, Checkbox, DialogFrame, EmptyState, ExportTarget, Feedback,
    FeedbackPlace, FeedbackTone, Hint, Hinted as _, IconButton, Illustration, InlineLoading,
    ListNav, MenuEntry, MenuItem, Message, Modal, RailHead, RowMarkSize, SearchField, Segment,
    SegmentedControl, Select, SelectOption, SelectionBar, TagTone, context_menu, control,
    dialog_actions, dialog_body, dialog_content, icon, inline_feedback, open_modal, progress_bar,
    rail_footer, rail_panel, reveal_label, row_mark, selection_mark, selection_summary,
    size_figure, skeleton, tag, toolbar,
};
use crate::features::export;
use crate::format::{ago_of, bytes, count, day, ltr};
use crate::i18n::{t, t_count, t_with};
use crate::services::cleanup::{
    cleanup_export, cleanup_ignore_add, cleanup_ignore_remove, cleanup_scan,
};
use crate::services::open::reveal_path;
use crate::services::reclaim::reclaim_evict_cloud;
use crate::services::{ApiResult, Event};
use crate::store::{Loaded, call, copy_paths, failed, load_then, settings, store};
use crate::theme::{FS_BODY, FS_HEADING, FS_META, FS_MICRO, RADIUS_MD, RADIUS_SM, tokens};
use dustbunny_core::cleanup::{CleanupCategory as Category, CleanupScan, SafetyLevel};
use dustbunny_core::filetypes::FileType;
use dustbunny_core::settings::Settings;
use dustbunny_core::tree::NodeId;
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, EventEmitter, FontWeight, IntoElement,
    KeyDownEvent, KeystrokeEvent, ParentElement as _, Render, Role, ScrollStrategy, SharedString,
    Subscription, UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use gpui_component::input::{InputEvent, InputState};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

const RAIL_WIDTH: f32 = 264.;
pub(super) const ROW_HEIGHT: f32 = 52.;

const ORDER: [Category; 15] = [
    Category::Caches,
    Category::Logs,
    Category::DeveloperArtifacts,
    Category::AiTools,
    Category::AppLeftovers,
    Category::SystemData,
    Category::Installers,
    Category::Temp,
    Category::OldDownloads,
    Category::OldFiles,
    Category::Duplicates,
    Category::CloudLocalCopies,
    Category::Structural,
    Category::LargeFiles,
    Category::Trash,
];

/// The words for a category in the translation keys, e.g. `catCaches`.
fn category_name(category: Category) -> &'static str {
    match category {
        Category::DeveloperArtifacts => "DeveloperArtifacts",
        Category::Caches => "Caches",
        Category::Logs => "Logs",
        Category::Temp => "Temp",
        Category::AiTools => "AiTools",
        Category::AppLeftovers => "AppLeftovers",
        Category::SystemData => "SystemData",
        Category::Installers => "Installers",
        Category::OldDownloads => "OldDownloads",
        Category::OldFiles => "OldFiles",
        Category::Duplicates => "Duplicates",
        Category::Structural => "Structural",
        Category::CloudLocalCopies => "CloudLocalCopies",
        Category::LargeFiles => "LargeFiles",
        Category::Trash => "Trash",
        Category::Manual => "Manual",
    }
}

pub(super) fn category_label(category: Category, cx: &App) -> SharedString {
    t(cx, &format!("cleanup.cat{}", category_name(category)))
}

fn category_hint(category: Category, cx: &App) -> SharedString {
    let name = match category {
        Category::DeveloperArtifacts => "Developer",
        Category::OldDownloads => "Downloads",
        category => category_name(category),
    };
    t(cx, &format!("cleanup.def{name}"))
}

pub(super) fn category_icon(category: Category) -> &'static str {
    match category {
        Category::DeveloperArtifacts => "code-bold",
        Category::Caches | Category::LargeFiles => "hard-drive-bold",
        Category::Logs => "scroll-bold",
        Category::Temp => "sparkle-bold",
        Category::AiTools => "robot-bold",
        Category::AppLeftovers => "ghost-bold",
        Category::SystemData => "cpu-bold",
        Category::Installers => "package-bold",
        Category::OldDownloads => "download-simple-bold",
        Category::OldFiles => "clock-bold",
        Category::Duplicates => "copy-bold",
        Category::Structural => "folder-simple-dashed-bold",
        Category::CloudLocalCopies => "cloud-arrow-up-bold",
        Category::Trash | Category::Manual => "trash-bold",
    }
}

pub fn item_count(total: u64, cx: &App) -> SharedString {
    let key = if total == 1 {
        "cleanup.itemCountOne"
    } else {
        "cleanup.itemCountMany"
    };
    t_with(cx, key, &[("count", &count(total))])
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Kind {
    #[default]
    All,
    Video,
    Image,
    Other,
}

impl Kind {
    pub(super) fn of(file: FileType) -> Self {
        match file {
            FileType::Video => Self::Video,
            FileType::Image => Self::Image,
            _ => Self::Other,
        }
    }

    pub(super) fn takes(self, file: FileType) -> bool {
        self == Self::All || self == Self::of(file)
    }
}

/// What the Cleanup page scanned, for the rail's footer. A scan's own page has
/// that in its header.
#[derive(Clone)]
pub struct ScanContext {
    pub scope: SharedString,
    pub root_path: String,
    /// Not the home folder, so the scope reads as a path.
    pub custom_root: bool,
    pub scanned_at: String,
    pub total_files: u64,
    pub busy: bool,
    pub on_rescan: Rc<dyn Fn(&mut App)>,
    pub on_choose: Rc<dyn Fn(&mut App)>,
}

/// An entry that can be chosen, from the scan or from a duplicate search.
pub(super) struct Choice<'a> {
    pub id: NodeId,
    pub name: &'a str,
    pub path: &'a str,
    pub category: Category,
    pub safety: SafetyLevel,
    pub bytes: u64,
    /// The copy its duplicate group keeps; its own path when it is that copy.
    pub kept: Option<&'a str>,
}

/// Files left, so whatever drew them has to be read again.
pub struct Cleaned;

impl EventEmitter<Cleaned> for CleanupPanel {}

pub struct CleanupPanel {
    pub(super) id: String,
    roots: Vec<String>,
    context: Option<ScanContext>,
    pub(super) scan: Loaded<CleanupScan>,
    pub(super) category: Option<Category>,
    pub(super) selected: HashSet<NodeId>,
    pub(super) kind: Kind,
    pub(super) search: Entity<InputState>,
    ignored: HashSet<String>,
    error: Option<SharedString>,
    /// Indexes into the scan's items that the list shows.
    visible: Vec<usize>,
    kinds: Vec<Kind>,
    total: (u64, u64),
    pub(super) duplicates: Duplicates,
    trash: Entity<TrashPane>,
    evicting: bool,
    pub(super) feedback: Entity<Feedback>,
    pub(super) nav: ListNav,
    scroll: UniformListScrollHandle,
    _subscriptions: [Subscription; 4],
}

impl CleanupPanel {
    pub fn new(
        id: String,
        roots: Vec<String>,
        context: Option<ScanContext>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = t(cx, "cleanup.searchPlaceholder");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let feedback = cx.new(|_| Feedback::default());
        let trash = cx.new(|cx| TrashPane::new(feedback.clone(), window, cx));
        let subscriptions = [
            cx.observe(&trash, |_, _, cx| cx.notify()),
            cx.subscribe(&trash, |this, _, _: &TrashChanged, cx| this.reload(cx)),
            cx.subscribe(&search, |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.refresh(cx);
                }
            }),
            cx.subscribe(&store(cx), |this: &mut Self, _, event: &Event, cx| {
                if let Event::DuplicatesProgress { scan_id, progress } = event
                    && *scan_id == this.id
                {
                    this.duplicates.heard(progress);
                    cx.notify();
                }
            }),
        ];
        let mut this = Self {
            id,
            roots,
            context,
            scan: Loaded::default(),
            category: None,
            selected: HashSet::new(),
            kind: Kind::All,
            search,
            ignored: HashSet::new(),
            error: None,
            visible: Vec::new(),
            kinds: Vec::new(),
            total: (0, 0),
            duplicates: Duplicates::new(settings(cx)),
            trash,
            evicting: false,
            feedback,
            nav: ListNav::default(),
            scroll: UniformListScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        this.reload(cx);
        this.adopt_cached(false, cx);
        this
    }

    pub fn set_context(&mut self, context: ScanContext, cx: &mut Context<Self>) {
        self.context = Some(context);
        cx.notify();
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let id = self.id.clone();
        load_then(
            self,
            |this| &mut this.scan,
            cx,
            move |app| cleanup_scan(app, id),
            |this, cx| {
                if this.category.is_none()
                    && let Some(scan) = &this.scan.data
                {
                    let listed: Vec<_> = scan.categories.iter().map(|it| it.category).collect();
                    let first = ORDER.iter().find(|category| listed.contains(category));
                    this.category = first.copied().or(listed.first().copied());
                }
                this.enter_category(cx);
                this.refresh(cx);
            },
        );
    }

    fn enter_category(&mut self, cx: &mut Context<Self>) {
        if self.category == Some(Category::Trash) {
            self.trash.update(cx, |trash, cx| trash.open(cx));
        }
    }

    /// Works out what the list shows after its inputs changed.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let found = |values: &[&str]| {
            query.is_empty() || values.iter().any(|it| it.to_lowercase().contains(&query))
        };
        let Some(scan) = self.scan.data.clone() else {
            return;
        };
        let items = || {
            let items = scan.items.iter().enumerate();
            items.filter(|(_, item)| !self.ignored.contains(&item.path))
        };
        self.total = items().fold((0, 0), |(total, size), (_, item)| {
            (total + 1, size + item.allocated)
        });
        let own = |category| Some(category) == self.category;
        let mut kinds: Vec<Kind> = if own(Category::Duplicates) {
            self.duplicates.kinds()
        } else {
            let own = items().filter(|(_, item)| own(item.category));
            own.map(|(_, item)| Kind::of(item.file_type)).collect()
        };
        kinds.sort_by_key(|kind| *kind as u8);
        kinds.dedup();
        if self.kind != Kind::All && !kinds.contains(&self.kind) {
            self.kind = Kind::All;
        }
        let kind = self.kind;
        self.visible = items()
            .filter(|(_, item)| own(item.category) && kind.takes(item.file_type))
            .filter(|(_, item)| found(&[&item.name, &item.path]))
            .map(|(index, _)| index)
            .collect();
        self.kinds = kinds;
        self.duplicates.filter(kind, found);
        cx.notify();
    }

    pub(super) fn choices(&self) -> Vec<Choice<'_>> {
        let members = self.duplicates.choices();
        let searched = !members.is_empty();
        let listed = self.scan.data.iter().flat_map(|scan| &scan.items);
        let listed = listed.filter(|item| {
            !self.ignored.contains(&item.path)
                && !(searched && item.category == Category::Duplicates)
        });
        let listed = listed.map(|item| Choice {
            id: item.node_id,
            name: &item.name,
            path: &item.path,
            category: item.category,
            safety: item.safety,
            bytes: item.allocated,
            kept: item.duplicate.as_ref().map(|it| it.kept_path.as_str()),
        });
        listed.chain(members).collect()
    }

    fn chosen(&self) -> Vec<Choice<'_>> {
        let mut chosen = self.choices();
        chosen.retain(|choice| self.selected.contains(&choice.id));
        chosen
    }

    pub(super) fn toggle(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if !self.selected.remove(&id) {
            self.selected.insert(id);
        }
        cx.notify();
    }

    pub(super) fn fail(&mut self, error: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.error = Some(error.into());
        cx.notify();
    }

    pub(super) fn reveal(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        call(
            cx,
            move |_| reveal_path(&path).map_err(|error| error.to_string()),
            |this, result, cx| {
                if let Err(error) = result {
                    this.fail(error, cx);
                }
            },
        );
    }

    fn ignore(&mut self, path: String, cx: &mut Context<Self>) {
        self.ignored.insert(path.clone());
        self.refresh(cx);
        let asked = path.clone();
        call(
            cx,
            move |app| cleanup_ignore_add(app, asked),
            move |this, result, cx| match result {
                Ok(settings) => {
                    this.set_settings(settings, cx);
                    this.reload(cx);
                    let undo = (cx.weak_entity(), path.clone());
                    let message = Message::new(FeedbackTone::Success)
                        .title(t(cx, "cleanup.ignored"))
                        .text(path)
                        .action(t(cx, "cleanup.undo"), move |_, cx| {
                            let (panel, path) = undo.clone();
                            let _ = panel.update(cx, |this, cx| this.unignore(path, cx));
                        });
                    this.tell("cleanup-ignore", message, cx);
                }
                Err(error) => {
                    this.ignored.remove(&path);
                    this.refresh(cx);
                    this.fail(error.message, cx);
                }
            },
        );
    }

    fn unignore(&mut self, path: String, cx: &mut Context<Self>) {
        self.feedback.update(cx, |feedback, cx| {
            feedback.dismiss(&Some("cleanup-ignore".into()), cx);
        });
        self.ignored.remove(&path);
        self.refresh(cx);
        let asked = path.clone();
        call(
            cx,
            move |app| cleanup_ignore_remove(app, asked),
            move |this, result, cx| match result {
                Ok(settings) => {
                    this.set_settings(settings, cx);
                    this.reload(cx);
                }
                Err(error) => {
                    this.ignored.insert(path);
                    this.refresh(cx);
                    this.fail(error.message, cx);
                }
            },
        );
    }

    fn set_settings(&self, settings: Settings, cx: &mut Context<Self>) {
        store(cx).update(cx, |store, cx| {
            store.settings = settings;
            cx.notify();
        });
    }

    pub(super) fn tell(&self, slot: &'static str, message: Message, cx: &mut App) {
        self.feedback.update(cx, |feedback, cx| {
            feedback.notify(Some(slot.into()), message, cx);
        });
    }

    pub(super) fn slot(&self, slot: &'static str, cx: &App) -> Option<Div> {
        let message = inline_feedback(
            &self.feedback,
            Some(slot.into()),
            FeedbackPlace::Section,
            cx,
        )?;
        Some(div().flex_none().px(px(16.)).py(px(8.)).child(message))
    }

    /// Opens the review of everything selected.
    pub fn review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let targets: Vec<_> = self
            .chosen()
            .into_iter()
            .map(|choice| Target {
                node_id: choice.id,
                category: choice.category,
                safety: choice.safety,
                tag: choice.kept.map(|kept| {
                    let kept = kept == choice.path;
                    t(
                        cx,
                        if kept {
                            "cleanup.duplicateOriginalBadge"
                        } else {
                            "cleanup.duplicateExtraBadge"
                        },
                    )
                }),
                path: choice.path.to_owned(),
                kept: choice.kept.map(str::to_owned),
            })
            .collect();
        let (dropped, done) = (cx.weak_entity(), cx.weak_entity());
        let request = Request {
            scan: self.id.clone(),
            targets,
            mode: settings(cx).delete_mode,
            before_bytes: Some(self.total.1),
            scope: Some(self.roots.clone()),
            on_drop: Some(Rc::new(move |ids, _, cx| {
                let _ = dropped.update(cx, |this, cx| {
                    this.selected.retain(|id| !ids.contains(id));
                    cx.notify();
                });
            })),
            on_done: Rc::new(move |_, _, cx| {
                let _ = done.update(cx, |this, cx| {
                    this.selected.clear();
                    this.adopt_cached(true, cx);
                    this.changed(cx);
                });
            }),
        };
        review_removal(request, window, cx);
    }

    /// Files left the disk: reads everything that listed them again.
    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        self.reload(cx);
        self.trash.update(cx, |trash, cx| trash.reload(cx));
        cx.emit(Cleaned);
        cx.notify();
    }

    fn evict(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<_> = self
            .chosen()
            .iter()
            .filter(|choice| choice.category == Category::CloudLocalCopies)
            .map(|choice| choice.id)
            .collect();
        if ids.is_empty() || self.evicting {
            return;
        }
        self.evicting = true;
        cx.notify();
        let id = self.id.clone();
        call(
            cx,
            move |app| reclaim_evict_cloud(app, id, ids),
            |this, result, cx| {
                this.evicting = false;
                let message = match result {
                    Ok(result) => {
                        this.selected.clear();
                        this.changed(cx);
                        crate::features::scan::evicted(&result, cx)
                    }
                    Err(error) => failed(t(cx, "reclaim.evictFailed"), error.message),
                };
                this.tell("cleanup-cloud-evict", message, cx);
                cx.notify();
            },
        );
    }

    /// The page's keys: Mod+Enter reviews the selection.
    pub fn typed(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        let typing = event.context_stack.iter().any(|it| it.contains("Input"));
        let pressed = event.keystroke.key == "enter" && event.keystroke.modifiers.secondary(cx);
        if pressed
            && !typing
            && !self.chosen().is_empty()
            && self.category != Some(Category::CloudLocalCopies)
            && !window.has_active_dialog(cx)
        {
            self.review(window, cx);
        }
    }

    pub(super) fn item_menu(
        &self,
        id: NodeId,
        path: &str,
        cx: &Context<Self>,
    ) -> impl Fn(&App) -> Vec<MenuEntry> + 'static {
        let this = cx.weak_entity();
        let path = path.to_owned();
        move |cx| {
            let act = |label, run: fn(&mut Self, NodeId, String, &mut Context<Self>)| {
                let (this, path) = (this.clone(), path.clone());
                MenuEntry::from(MenuItem::new(label, move |_, cx| {
                    let _ = this.update(cx, |this, cx| run(this, id, path.clone(), cx));
                }))
            };
            let checked = this
                .upgrade()
                .is_some_and(|this| this.read(cx).selected.contains(&id));
            let toggle = if checked {
                "cleanup.deselect"
            } else {
                "cleanup.select"
            };
            vec![
                act(reveal_label(cx), |this, _, path, cx| {
                    this.reveal(PathBuf::from(path), cx);
                }),
                act(t(cx, "shortcuts.copyPath"), |_, _, path, cx| {
                    copy_paths(&[path], cx);
                }),
                MenuEntry::Separator,
                act(t(cx, toggle), |this, id, _, cx| this.toggle(id, cx)),
                act(t(cx, "cleanup.ignorePath"), |this, _, path, cx| {
                    this.ignore(path, cx);
                }),
            ]
        }
    }

    fn set_category(&mut self, category: Category, cx: &mut Context<Self>) {
        if self.category != Some(category) {
            self.category = Some(category);
            self.nav = ListNav::default();
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
            self.enter_category(cx);
            self.refresh(cx);
        }
    }

    fn rail(&self, cx: &mut Context<Self>) -> Div {
        let colors = tokens(cx).clone();
        let Some(scan) = &self.scan.data else {
            return div();
        };
        let mut chosen: BTreeMap<&str, u64> = BTreeMap::new();
        for choice in self.chosen() {
            *chosen.entry(choice.category.as_str()).or_default() += choice.bytes;
        }
        let mut caption = item_count(self.total.0, cx).to_string();
        if let Some(context) = &self.context {
            let formatted = count(context.total_files);
            let files = t_count(
                cx,
                "cleanup.scannedFiles",
                context.total_files,
                &[("formatted", &formatted)],
            );
            caption = format!("{caption} · {files}");
        }
        let tool =
            |id: &'static str, glyph, key: &str| IconButton::new(id, glyph, t(cx, key)).small();
        let head = RailHead::new(t(cx, "cleanup.suggestions"), bytes(self.total.1))
            .caption(caption)
            .action(
                tool("rules", "sliders-horizontal-bold", "cleanup.rulesAction").on_click(
                    cx.listener(|this, _, window, cx| {
                        let panel = cx.weak_entity();
                        let store = store(cx);
                        let feedback = this.feedback.clone();
                        let dialog = cx.new(|cx| RulesDialog {
                            panel,
                            feedback,
                            _store: cx.observe(&store, |_, _, cx| cx.notify()),
                        });
                        open_modal(dialog, window, cx);
                    }),
                ),
            )
            .action(
                tool(
                    "history",
                    "clock-counter-clockwise-bold",
                    "cleanup.historyAction",
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    open_history(this.roots.clone(), window, cx);
                })),
            )
            .action(
                tool("export", "download-simple-bold", "export.shortAction").on_click(cx.listener(
                    |this, _, window, cx| {
                        let id = this.id.clone();
                        export::open(
                            ExportTarget::Cleanup,
                            "dustbunny-cleanup",
                            move |app, choice, path| {
                                cleanup_export(app, id.clone(), path, choice.format)
                            },
                            window,
                            cx,
                        );
                    },
                )),
            );
        let rows: Vec<_> = ORDER
            .into_iter()
            .filter_map(|category| {
                let mut found = scan.categories.iter();
                let size = found.find(|it| it.category == category).map(|it| it.bytes);
                if size.is_none() && category != Category::Duplicates {
                    return None;
                }
                let active = self.category == Some(category);
                let label = category_label(category, cx);
                let picked = chosen.get(category.as_str()).copied().unwrap_or(0);
                let note: SharedString = if category == Category::Duplicates {
                    self.duplicates.rail_note(cx)
                } else {
                    format!("{} / {}", bytes(picked), bytes(size.unwrap_or(0))).into()
                };
                let share = self.duplicates.search_share();
                let searching = share.filter(|_| category == Category::Duplicates);
                let ink = if active { colors.text } else { colors.muted };
                let hover = colors.clone();
                Some(
                    control(SharedString::from(category.as_str()), None, cx)
                        .accessibility_label(label.clone())
                        .aria_selected(active)
                        .debug_selector(move || format!("category-{}", category.as_str()))
                        .w_full()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(8.))
                        .p(px(8.))
                        .rounded(RADIUS_SM)
                        .text_color(ink)
                        .when(active, |this| this.bg(colors.active))
                        .when(!active, |this| {
                            this.hover(|style| style.bg(hover.row_hover).text_color(hover.text))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_category(category, cx);
                        }))
                        .child(row_mark(
                            icon(category_icon(category), px(15.), ink),
                            RowMarkSize::Bare,
                            cx,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(FS_META)
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(FS_MICRO)
                                        .text_color(colors.muted)
                                        .child(note),
                                )
                                .children(searching.map(|share| {
                                    let label = t(cx, "cleanup.duplicatesSearching");
                                    div().mt(px(4.)).child(progress_bar(
                                        "searching",
                                        share,
                                        label,
                                        cx,
                                    ))
                                })),
                        ),
                )
            })
            .collect();
        let foot = self.context.as_ref().map(|context| {
            let (choose, again) = (context.on_choose.clone(), context.on_rescan.clone());
            let scope = if context.custom_root {
                ltr(&context.scope).into()
            } else {
                context.scope.clone()
            };
            let when = ago_of(&context.scanned_at, cx);
            rail_footer(cx)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .id("scope")
                                .truncate()
                                .text_color(colors.text_soft)
                                .font_weight(FontWeight::MEDIUM)
                                .child(scope)
                                .hinted(Hint::value(ltr(&context.root_path)), None),
                        )
                        .child(div().truncate().child(t_with(
                            cx,
                            "cleanup.scannedWhen",
                            &[("when", &when)],
                        ))),
                )
                .child(
                    div()
                        .flex_none()
                        .flex_row_dir(cx)
                        .gap(px(2.))
                        .child(
                            tool("choose", "folder-open-bold", "common.chooseFolder")
                                .disabled(context.busy)
                                .on_click(move |_, _, cx| choose(cx)),
                        )
                        .child(
                            tool("rescan", "arrow-clockwise-bold", "scan.rescan")
                                .disabled(context.busy)
                                .on_click(move |_, _, cx| again(cx)),
                        ),
                )
        });
        div().flex_none().w(px(RAIL_WIDTH)).h_full().child(
            rail_panel(t(cx, "cleanup.categories"), cx)
                .child(head)
                .child(
                    div()
                        .id("categories")
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .flex_auto()
                        .min_h_0()
                        .overflow_y_scroll()
                        .children(rows),
                )
                .children(foot),
        )
    }

    /// The entries "select" takes: the safe ones, or else all but the risky.
    fn select_targets(&self) -> (bool, Vec<NodeId>) {
        let Some(scan) = &self.scan.data else {
            return (false, Vec::new());
        };
        let items = || self.visible.iter().map(|index| &scan.items[*index]);
        let safe: Vec<_> = items()
            .filter(|item| item.safety == SafetyLevel::Safe)
            .map(|item| item.node_id)
            .collect();
        if !safe.is_empty() {
            return (true, safe);
        }
        let rest = items().filter(|item| item.safety != SafetyLevel::Risky);
        (false, rest.map(|item| item.node_id).collect())
    }

    pub(super) fn select_buttons(
        &self,
        label: &str,
        clear: &str,
        targets: Vec<NodeId>,
        all: Vec<NodeId>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let full = targets.iter().all(|id| self.selected.contains(id));
        let none = !all.iter().any(|id| self.selected.contains(id));
        let mut buttons = Vec::new();
        if !targets.is_empty() {
            buttons.push(
                IconButton::new("select-all", "selection-all-bold", t(cx, label))
                    .small()
                    .disabled(full)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected.extend(targets.iter().copied());
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        if !all.is_empty() {
            buttons.push(
                IconButton::new("select-none", "selection-slash-bold", t(cx, clear))
                    .small()
                    .disabled(none)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected.retain(|id| !all.contains(id));
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        buttons
    }

    fn ledger_head(&self, cx: &mut Context<Self>) -> Div {
        let muted = tokens(cx).muted;
        let category = self.category;
        let mut note = None;
        let mut waiting = false;
        let actions = match (category, &self.scan.data) {
            (Some(Category::Duplicates), _) => {
                note = self.duplicates.summary(cx);
                self.duplicate_buttons(cx)
            }
            (Some(Category::Trash), _) if self.trash.read(cx).shown() => {
                self.trash.update(cx, |trash, cx| {
                    waiting = trash.is_waiting();
                    note = trash.summary(cx);
                    trash.head_buttons(cx)
                })
            }
            (_, Some(scan)) => {
                let items = self.visible.iter().map(|index| &scan.items[*index]);
                let size = items.clone().map(|item| item.allocated).sum();
                let total = item_count(self.visible.len() as u64, cx);
                note = Some(format!("{total} · {}", bytes(size)).into());
                let (safe, targets) = self.select_targets();
                let label = if safe {
                    "cleanup.selectSafe"
                } else {
                    "cleanup.selectAllItems"
                };
                let all = items.map(|item| item.node_id).collect();
                self.select_buttons(label, "cleanup.deselectAll", targets, all, cx)
            }
            _ => Vec::new(),
        };
        let title = match category {
            Some(category) => category_label(category, cx),
            None => t(cx, "cleanup.items"),
        };
        div()
            .flex_none()
            .flex_row_dir(cx)
            .justify_between()
            .gap(px(16.))
            .px(px(16.))
            .py(px(14.))
            .child(
                div()
                    .min_w_0()
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(4.))
                            .child(
                                div()
                                    .id("ledger-title")
                                    .role(Role::Heading)
                                    .aria_level(2)
                                    .truncate()
                                    .text_size(FS_HEADING)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .children(category.map(|category| {
                                div()
                                    .id("about")
                                    .child(
                                        IconButton::new(
                                            "about",
                                            "info-bold",
                                            t(cx, "cleanup.aboutCategory"),
                                        )
                                        .small()
                                        .tooltip(false),
                                    )
                                    .hinted(Hint::sentence(category_hint(category, cx)), None)
                            })),
                    )
                    .when(waiting, |this| {
                        this.child(div().mt(px(6.)).child(skeleton(px(132.).into(), 8., cx)))
                    })
                    .children(note.map(|note: SharedString| {
                        div()
                            .mt(px(2.))
                            .text_size(FS_MICRO)
                            .text_color(muted)
                            .child(note)
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .flex_row_dir(cx)
                    .items_start()
                    .gap(px(6.))
                    .children(actions),
            )
    }

    pub(super) fn list_tools(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.weak_entity();
        let kinds = (self.kinds.len() > 1).then(|| {
            let kinds = std::iter::once(Kind::All).chain(self.kinds.iter().copied());
            let segments: Vec<_> = kinds
                .map(|kind| {
                    let key = match kind {
                        Kind::All => "cleanup.filterAll",
                        Kind::Video => "cleanup.filterVideos",
                        Kind::Image => "cleanup.filterImages",
                        Kind::Other => "cleanup.filterOther",
                    };
                    Segment::new(kind, t(cx, key))
                })
                .collect();
            SegmentedControl::new(
                "kinds",
                t(cx, "cleanup.filterLabel"),
                self.kind,
                segments,
                move |kind, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.kind = kind;
                        this.refresh(cx);
                    });
                },
            )
            .in_toolbar()
        });
        toolbar(true, cx)
            .bg(tokens(cx).surface_sunken.alpha(0.35))
            .child(div().flex_1().min_w(px(180.)).child(SearchField::new(
                &self.search,
                t(cx, "cleanup.searchPlaceholder"),
            )))
            .children(kinds)
    }

    /// Why a list is empty, with a way out when a filter did it.
    pub(super) fn nothing(&self, unfiltered: bool, cx: &mut Context<Self>) -> Div {
        let narrowed = self.kind != Kind::All || !self.search.read(cx).value().trim().is_empty();
        let mut state = EmptyState::new(t(
            cx,
            if narrowed && unfiltered {
                "cleanup.noMatches"
            } else {
                "cleanup.noItems"
            },
        ))
        .illustration(Illustration::SearchEmpty);
        if narrowed && unfiltered {
            state = state.action(
                Button::new("clear-filters", t(cx, "cleanup.clearFilters")).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.kind = Kind::All;
                        this.search
                            .update(cx, |search, cx| search.set_value("", window, cx));
                        this.refresh(cx);
                    },
                )),
            );
        }
        div().flex_1().p(px(16.)).child(state)
    }

    fn list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(current), Some(scan)) = (self.nav.focused(window), self.scan.data.clone()) else {
            return;
        };
        let visible = self.visible.clone();
        let name = |index: usize| scan.items[visible[index]].name.clone();
        let next = self
            .nav
            .target(&event.keystroke, current, visible.len(), name);
        if let Some(next) = next {
            self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
            self.nav.focus(next, window, cx);
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
        }
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(scan) = &self.scan.data else {
            return div().into_any_element();
        };
        if self.visible.is_empty() {
            let any = scan
                .items
                .iter()
                .any(|item| Some(item.category) == self.category);
            return self.nothing(any, cx).into_any_element();
        }
        let category = self.category;
        let truncated = category.is_some_and(|it| scan.truncated_categories.contains(&it));
        let rows = uniform_list(
            "cleanup-items",
            self.visible.len(),
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                range.map(|index| this.row(index, cx)).collect::<Vec<_>>()
            }),
        );
        div()
            .id("cleanup-list")
            .role(Role::List)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_key_down(cx.listener(Self::list_key))
            .child(rows.track_scroll(&self.scroll).flex_1().min_h_0())
            .when(truncated, |this| {
                this.child(
                    div()
                        .flex_none()
                        .p(px(12.))
                        .text_center()
                        .text_size(FS_META)
                        .text_color(tokens(cx).muted)
                        .child(t(cx, "cleanup.truncated")),
                )
            })
            .into_any_element()
    }

    fn row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let colors = tokens(cx).clone();
        let Some(scan) = self.scan.data.clone() else {
            return div().into_any_element();
        };
        let Some(item) = self.visible.get(index).and_then(|at| scan.items.get(*at)) else {
            return div().into_any_element();
        };
        let id = item.node_id;
        let checked = self.selected.contains(&id);
        let glyph = if item.is_dir {
            "folder-bold"
        } else {
            "file-x-bold"
        };
        let modified = match item.mtime {
            time if time > 0 => day(time, cx),
            _ => "—".to_owned(),
        };
        let label = format!("{} {}", t(cx, "cleanup.select"), item.name);
        let focus = self.nav.row(index, cx);
        let row = div()
            .id(("item", id))
            .role(Role::ListItem)
            .h(px(ROW_HEIGHT))
            .mx(px(4.))
            .flex_row_dir(cx)
            .items_center()
            .rounded(RADIUS_SM)
            .map(|this| {
                if checked {
                    this.bg(colors.row_selected)
                } else {
                    this.hover(|style| style.bg(colors.row_hover))
                }
            })
            .child(
                div().flex_none().ps(px(12.), cx).child(
                    Checkbox::new("check", label.clone(), checked)
                        .on_change(cx.processor(move |this, _, _, cx| this.toggle(id, cx))),
                ),
            )
            .child(
                control("main", Some(&focus), cx)
                    .accessibility_label(label)
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(12.))
                    .ps(px(10.), cx)
                    .pe(px(12.), cx)
                    .rounded(RADIUS_SM)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(id, cx)))
                    .child(row_mark(
                        icon(glyph, px(15.), colors.muted),
                        RowMarkSize::Bare,
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().text_size(FS_META).child(item.name.clone()))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(FS_MICRO)
                                    .text_color(colors.muted)
                                    .child(ltr(&item.path)),
                            ),
                    )
                    .when(item.safety == SafetyLevel::Risky, |this| {
                        this.child(tag(t(cx, "cleanup.risky"), TagTone::Danger, cx))
                    })
                    .child(
                        size_figure(bytes(item.allocated), Some(modified.into()), true, cx)
                            .min_w(px(85.)),
                    ),
            );
        div()
            .pb(px(2.))
            .child(context_menu(row, self.item_menu(id, &item.path, cx)))
            .into_any_element()
    }

    fn selection_bar(&self, cx: &mut Context<Self>) -> Option<SelectionBar> {
        let chosen = self.chosen();
        let listed = match self.category {
            Some(Category::Duplicates) => self.duplicates.has_groups(),
            Some(Category::Trash) if self.trash.read(cx).shown() => false,
            category => self.scan.data.as_ref().is_some_and(|scan| {
                scan.items
                    .iter()
                    .any(|item| Some(item.category) == category)
            }),
        };
        if chosen.is_empty() {
            return listed
                .then(|| SelectionBar::new().hint(div().child(t(cx, "cleanup.selectHint"))));
        }
        let muted = tokens(cx).muted;
        let cloud = self.category == Some(Category::CloudLocalCopies);
        let size: u64 = chosen.iter().map(|choice| choice.bytes).sum();
        let names: Vec<SharedString> = chosen
            .iter()
            .map(|choice| SharedString::from(choice.name.to_owned()))
            .collect();
        let icons = chosen.iter().take(10).map(|choice| {
            let glyph = icon(category_icon(choice.category), px(12.), muted);
            selection_mark(glyph, cx).into_any_element()
        });
        let hint = div()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .children(selection_summary(&names, icons.collect(), cx))
            .when(cloud, |this| {
                this.child(tag(t(cx, "reclaim.keepsCloudCopy"), TagTone::Quiet, cx))
            });
        let act = if cloud {
            Button::new("evict", t(cx, "reclaim.evictAction"))
                .loading(self.evicting)
                .on_click(cx.listener(|this, _, _, cx| this.evict(cx)))
        } else {
            Button::new("review", t(cx, "cleanup.review"))
                .on_click(cx.listener(|this, _, window, cx| this.review(window, cx)))
        };
        Some(
            SelectionBar::new()
                .value(bytes(size))
                .hint(hint)
                .child(
                    Button::new("clear", t(cx, "common.clear"))
                        .variant(ButtonVariant::Ghost)
                        .small()
                        .disabled(self.evicting)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.selected.clear();
                            cx.notify();
                        })),
                )
                .child(act.variant(ButtonVariant::Primary).small()),
        )
    }

    fn clean(&self, cx: &App) -> EmptyState {
        let state = EmptyState::new(t(cx, "cleanup.emptyTitle"))
            .body(t(cx, "cleanup.emptyBody"))
            .illustration(Illustration::Clean)
            .large();
        let Some(context) = &self.context else {
            return state;
        };
        let (again, choose) = (context.on_rescan.clone(), context.on_choose.clone());
        state
            .action(
                Button::new("rescan", t(cx, "scan.rescan"))
                    .variant(ButtonVariant::Primary)
                    .loading(context.busy)
                    .on_click(move |_, _, cx| again(cx)),
            )
            .secondary(
                crate::components::TextButton::new("choose", t(cx, "common.chooseFolder"))
                    .disabled(context.busy)
                    .on_click(move |_, _, cx| choose(cx)),
            )
    }
}

/// The surface the results fill, before there are any.
pub(super) fn stage(content: impl IntoElement, cx: &App) -> Div {
    ledger(cx)
        .size_full()
        .items_center()
        .justify_center()
        .child(content)
}

fn ledger(cx: &App) -> Div {
    let colors = tokens(cx);
    div()
        .flex()
        .flex_col()
        .rounded(RADIUS_MD)
        .bg(colors.surface)
        .shadow(colors.shadow_card.clone())
}

impl Render for CleanupPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).clone();
        if self.scan.data.is_none() {
            let content = match &self.scan.error {
                Some(error) => EmptyState::new(t(cx, "errors.generic"))
                    .illustration(Illustration::Error)
                    .body(error.message.clone())
                    .large()
                    .action(
                        Button::new("retry", t(cx, "common.retry"))
                            .variant(ButtonVariant::Primary)
                            .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                    )
                    .into_any_element(),
                None => InlineLoading::new(t(cx, "common.loading")).into_any_element(),
            };
            return stage(content, cx);
        }
        if self.total.0 == 0 {
            return stage(self.clean(cx), cx);
        }
        let in_trash = self.category == Some(Category::Trash) && self.trash.read(cx).shown();
        let body = if self.category == Some(Category::Duplicates) {
            self.duplicates_view(cx)
        } else if in_trash {
            vec![self.trash.clone().into_any_element()]
        } else {
            vec![self.list_tools(cx).into_any_element(), self.list(cx)]
        };
        let error = self.error.clone().map(|error| {
            div()
                .flex_none()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(8.))
                .px(px(12.))
                .py(px(8.))
                .rounded(RADIUS_MD)
                .bg(colors.negative.alpha(0.06))
                .text_size(FS_META)
                .text_color(colors.negative)
                .child(icon("warning-bold", px(15.), colors.negative))
                .child(div().flex_1().min_w_0().child(error))
                .child(
                    IconButton::new("close-error", "x-bold", t(cx, "common.close"))
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.error = None;
                            cx.notify();
                        })),
                )
        });
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(14.))
            .children(error)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex_row_dir(cx)
                    .gap(px(16.))
                    .child(self.rail(cx))
                    .child(
                        ledger(cx)
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .child(self.ledger_head(cx))
                            .children(self.slot("cleanup-ignore", cx))
                            .children(body)
                            .children(self.slot("cleanup-cloud-evict", cx))
                            .children(self.selection_bar(cx)),
                    ),
            )
    }
}

/// A label and its control on one line of a small dialog.
pub(super) fn dialog_row(label: SharedString, control: impl IntoElement, cx: &App) -> Div {
    div()
        .flex_row_dir(cx)
        .items_center()
        .justify_between()
        .gap(px(12.))
        .text_size(FS_BODY)
        .child(div().flex_1().min_w_0().child(label))
        .child(
            div()
                .flex_none()
                .w(px(170.))
                .flex()
                .justify_end()
                .child(control),
        )
}

/// What counts as large or old.
struct RulesDialog {
    panel: gpui::WeakEntity<CleanupPanel>,
    feedback: Entity<Feedback>,
    _store: Subscription,
}

impl RulesDialog {
    fn save(&self, change: impl FnOnce(&mut Settings) + Send + 'static, cx: &mut Context<Self>) {
        let saved = store(cx).update(cx, |store, cx| store.change_settings(change, cx));
        let panel = self.panel.clone();
        cx.spawn(async move |_, cx| {
            let saved: ApiResult<()> = saved.await;
            let _ = panel.update(cx, |panel, cx| match saved {
                Ok(()) => panel.reload(cx),
                Err(error) => panel.fail(error.message, cx),
            });
        })
        .detach();
    }
}

impl Modal for RulesDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t(cx, "cleanup.rulesTitle"));
        frame.width = px(460.);
        frame.feedback = Some(self.feedback.clone());
        frame
    }
}

impl Render for RulesDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = settings(cx).clone();
        let sizes = [100, 250, 500, 1024, 2048].map(|mb: u64| {
            let label = match mb {
                1024 => "1 GB".to_owned(),
                2048 => "2 GB".to_owned(),
                mb => format!("{mb} MB"),
            };
            SelectOption::new(mb, label)
        });
        let days = |choices: [u32; 4]| {
            choices.map(|days| {
                let label = t_with(cx, "cleanup.daysCount", &[("count", &days.to_string())]);
                SelectOption::new(days, label)
            })
        };
        let (large, old, downloads) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let labels = ["ruleLargeFiles", "ruleOldFiles", "ruleOldDownloads"]
            .map(|key| t(cx, &format!("cleanup.{key}")));
        let selects = [
            Select::new(
                "large",
                labels[0].clone(),
                now.cleanup_large_file_mb,
                sizes,
                move |mb, _, cx| {
                    let _ = large.update(cx, |this, cx| {
                        this.save(move |settings| settings.cleanup_large_file_mb = mb, cx);
                    });
                },
            )
            .into_any_element(),
            Select::new(
                "old",
                labels[1].clone(),
                now.cleanup_old_file_days,
                days([90, 180, 365, 730]),
                move |days, _, cx| {
                    let _ = old.update(cx, |this, cx| {
                        this.save(move |settings| settings.cleanup_old_file_days = days, cx);
                    });
                },
            )
            .into_any_element(),
            Select::new(
                "downloads",
                labels[2].clone(),
                now.cleanup_old_download_days,
                days([14, 30, 90, 180]),
                move |days, _, cx| {
                    let _ = downloads.update(cx, |this, cx| {
                        this.save(
                            move |settings| settings.cleanup_old_download_days = days,
                            cx,
                        );
                    });
                },
            )
            .into_any_element(),
        ];
        let rows: Vec<_> = labels
            .into_iter()
            .zip(selects)
            .map(|(label, select)| dialog_row(label, select, cx))
            .collect();
        dialog_content()
            .child(dialog_body().gap(px(12.)).children(rows))
            .child(
                dialog_actions(cx).child(
                    Button::new("rules-done", t(cx, "cleanup.done"))
                        .variant(ButtonVariant::Primary)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    }
}
