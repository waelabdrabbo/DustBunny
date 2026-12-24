use crate::components::{
    Button, ButtonVariant, CleanupSummary, DeleteReview, EmptyState, Feedback, FeedbackTone, Hint,
    Hinted as _, IconButton, Illustration, Message, ReviewGroup, ReviewItem, SearchField, Select,
    SelectOption, SelectionBar, TagTone, TextButton, chip, chip_button, icon, illustration_at,
    open_modal, progress_bar, reveal_label, selection_mark, selection_summary, tag, toolbar,
};
use crate::features::cleanup::{failures, item_count};
use crate::features::parts::{
    Check, ItemRow, all_check, card_feedback, list_card, query, refresh_button, review_ends,
    review_fails, review_runs, review_tile, section_head,
};
use crate::format::{ago, bytes, compact_path, count, duration, ltr};
use crate::i18n::{t, t_count, t_with};
use crate::services::open::reveal_path;
use crate::services::runtimes::{
    runtimes_cancel_project_sweep, runtimes_clean_project_artifacts, runtimes_sweep_projects,
};
use crate::services::{ApiResult, Event};
use crate::store::{Loaded, call, failed, load_then, pick, remove, settings, store};
use crate::theme::{FONT_MONO, FS_META, FS_MICRO, FS_READ, FS_TITLE, tokens};
use dustbunny_core::cleanup::CleanupResult;
use dustbunny_core::runtimes::projects::{
    ProjectArtifact, ProjectArtifactKind, ProjectSweepProgress, ProjectSweepResult,
};
use dustbunny_core::settings::DeleteMode;
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, Div, Entity, FontWeight,
    IntoElement, ParentElement as _, Render, Role, SharedString, Subscription, WeakEntity, Window,
    div, prelude::*, px, relative, size,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

const SLOT: &str = "runtimes.projects";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Stale,
    Size,
}

const KINDS: [(ProjectArtifactKind, &str); 5] = [
    (ProjectArtifactKind::NodeModules, "node_modules"),
    (ProjectArtifactKind::RustTarget, "Rust target/"),
    (ProjectArtifactKind::PythonVenv, "Python .venv"),
    (ProjectArtifactKind::NextBuild, "Next.js .next"),
    (ProjectArtifactKind::GradleBuild, "Gradle build/"),
];

/// Walking the folders is the first two fifths of the bar, sizing what they
/// hold the rest.
fn sweep_share(progress: &ProjectSweepProgress) -> f64 {
    if progress.phase == "sizing" && progress.artifacts_found > 0 {
        return 0.4 + 0.6 * progress.artifacts_sized as f64 / progress.artifacts_found as f64;
    }
    let roots = progress.roots_total.max(1) as f64;
    let visited = progress.dirs_visited as f64;
    let walked = progress.roots_done as f64 + visited / (visited + 40.) * 0.8;
    0.4 * walked.min(roots) / roots
}

pub struct Projects {
    /// `None` until a scan is asked for; empty for the usual project folders.
    roots: Option<Vec<String>>,
    sweep: Loaded<ProjectSweepResult>,
    progress: Option<ProjectSweepProgress>,
    share: f64,
    picking: bool,
    stopping: bool,
    search: Entity<InputState>,
    kind: Option<ProjectArtifactKind>,
    sort: Sort,
    selected: HashSet<String>,
    review: WeakEntity<DeleteReview>,
    executing: bool,
    feedback: Entity<Feedback>,
    _subscriptions: [Subscription; 3],
}

impl Projects {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t(cx, "runtimes.projectsSearchPlaceholder");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let feedback = cx.new(|_| Feedback::default());
        Self {
            roots: None,
            sweep: Loaded::default(),
            progress: None,
            share: 0.,
            picking: false,
            stopping: false,
            kind: None,
            sort: Sort::Stale,
            selected: HashSet::new(),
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
                    if let Event::ProjectSweep(progress) = event {
                        this.share = this.share.max(sweep_share(progress));
                        this.progress = Some(progress.clone());
                        cx.notify();
                    }
                }),
            ],
            search,
            feedback,
        }
    }

    fn tell(&self, message: Message, cx: &mut Context<Self>) {
        self.feedback.update(cx, |feedback, cx| {
            feedback.notify(Some(SLOT.into()), message, cx);
        });
    }

    /// Sweeps `roots` from the start, dropping what an earlier sweep found.
    fn start(&mut self, roots: Vec<String>, cx: &mut Context<Self>) {
        self.roots = Some(roots);
        self.sweep.reset();
        self.selected.clear();
        self.sweep_again(false, cx);
    }

    fn sweep_again(&mut self, announce: bool, cx: &mut Context<Self>) {
        let roots = self.roots.clone();
        (self.progress, self.share) = (None, 0.);
        self.stopping = false;
        load_then(
            self,
            |this| &mut this.sweep,
            cx,
            move |app| runtimes_sweep_projects(app, roots),
            move |this, cx| {
                this.stopping = false;
                if announce && this.sweep.error.is_none() {
                    let done = t(cx, "runtimes.projectsRefreshed");
                    this.tell(Message::new(FeedbackTone::Success).text(done), cx);
                }
            },
        );
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.stopping = true;
        cx.notify();
        call(cx, |app| runtimes_cancel_project_sweep(app), |_, _, _| {});
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        if self.picking {
            return;
        }
        self.picking = true;
        cx.notify();
        let picked = pick(t(cx, "common.chooseFolder"), true, cx);
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| {
                this.picking = false;
                cx.notify();
                match picked {
                    Ok(Some(folder)) => this.start(vec![folder.display().to_string()], cx),
                    Ok(None) => {}
                    Err(error) => this.tell(failed(t(cx, "errors.generic"), error), cx),
                }
            });
        })
        .detach();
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

    fn all(&self) -> &[ProjectArtifact] {
        self.sweep.data.as_deref().map_or(&[], |it| &it.artifacts)
    }

    fn visible(&self, cx: &App) -> Vec<ProjectArtifact> {
        let query = query(&self.search, cx);
        let has = |text: &str| text.to_lowercase().contains(&query);
        let mut shown: Vec<_> = self
            .all()
            .iter()
            .filter(|item| self.kind.is_none_or(|kind| item.kind == kind))
            .filter(|item| {
                has(&item.project_name) || has(&item.artifact_path) || has(&item.artifact_name)
            })
            .cloned()
            .collect();
        shown.sort_by_key(|item| {
            let (age, size) = (item.project_mtime, std::cmp::Reverse(item.bytes));
            match self.sort {
                Sort::Stale => (age, size, 0),
                Sort::Size => (0, size, age),
            }
        });
        shown
    }

    /// What is both selected and on screen; only that is ever removed.
    fn chosen(&self, cx: &App) -> Vec<ProjectArtifact> {
        let mut shown = self.visible(cx);
        shown.retain(|item| self.selected.contains(&item.id));
        shown
    }

    fn open_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.chosen(cx);
        if chosen.is_empty() || self.executing {
            return;
        }
        let total = chosen.iter().map(|item| item.bytes).sum();
        let mut groups: Vec<(String, Vec<&ProjectArtifact>)> = Vec::new();
        for item in &chosen {
            let key = if item.project_path.is_empty() {
                &item.project_name
            } else {
                &item.project_path
            };
            match groups.iter_mut().find(|(known, _)| known == key) {
                Some((_, items)) => items.push(item),
                None => groups.push((key.clone(), vec![item])),
            }
        }
        let groups = groups
            .into_iter()
            .map(|(key, items)| ReviewGroup {
                key: key.into(),
                title: items[0].project_name.clone().into(),
                aside: None,
                subtitle: Some(&items[0].project_path)
                    .filter(|path| !path.is_empty())
                    .map(|path| ltr(compact_path(path, 48)).into()),
                visual: Some(Rc::new(|cx| review_tile("package-bold", cx))),
                size: bytes(items.iter().map(|item| item.bytes).sum()).into(),
                items: items
                    .into_iter()
                    .map(|item| ReviewItem {
                        key: item.id.clone().into(),
                        path: item.artifact_path.clone(),
                        display: Some(
                            format!("{} / {}", item.project_name, item.artifact_name).into(),
                        ),
                        safety: Some("safe".into()),
                        tag: Some(item.artifact_name.clone().into()),
                        note: None,
                        size: bytes(item.bytes).into(),
                    })
                    .collect(),
            })
            .collect();
        let paths: Vec<_> = chosen
            .iter()
            .map(|item| item.artifact_path.clone())
            .collect();
        let execute = cx.weak_entity();
        let review = cx.new(|cx| {
            let mut review =
                DeleteReview::new(settings(cx).delete_mode, move |mode, window, cx| {
                    let _ = execute.update(cx, |this, cx| {
                        this.execute(paths.clone(), mode, window, cx);
                    });
                });
            review.groups = groups;
            review.total_bytes = total;
            review
        });
        self.review = review.downgrade();
        open_modal(review, window, cx);
    }

    fn execute(
        &mut self,
        paths: Vec<String>,
        mode: DeleteMode,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.executing {
            return;
        }
        self.executing = true;
        review_runs(&self.review, cx);
        let window = window.window_handle();
        remove(
            cx,
            move |app| runtimes_clean_project_artifacts(app, paths, mode, true),
            move |this, result, cx| this.finished(mode, result, window, cx),
        );
    }

    fn finished(
        &mut self,
        mode: DeleteMode,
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
        let mut summary = CleanupSummary::new(
            mode,
            result.removed as u64,
            result.failed as u64,
            result.bytes,
        );
        summary.title = Some(t(cx, "runtimes.projectsCleanedTitle"));
        summary.before_bytes = self.all().iter().map(|item| item.bytes).sum();
        summary.errors = failures(result.errors);
        self.selected.clear();
        self.sweep_again(false, cx);
        review_ends(window, summary, cx);
    }

    fn stage(&self, scanning: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = tokens(cx).clone();
        let body = div()
            .w_full()
            .min_h(px(180.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.));
        let body = if scanning {
            body.child(self.progress(cx))
        } else {
            let home = store(cx).read(cx).shared.home_dir.clone();
            body.child(
                div()
                    .id("projects-title")
                    .role(Role::Heading)
                    .aria_level(2)
                    .text_size(FS_TITLE)
                    .line_height(relative(1.1))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t(cx, "runtimes.projectsStartTitle")),
            )
            .child(
                div()
                    .max_w(px(424.))
                    .text_size(FS_READ)
                    .text_color(colors.muted)
                    .child(t(cx, "runtimes.projectsStartBody")),
            )
            .children(home.map(|home| {
                chip(cx)
                    .max_w_full()
                    .child(
                        div()
                            .text_color(colors.muted)
                            .child(t(cx, "cleanup.scopeLabel")),
                    )
                    .child(
                        div()
                            .id("scope-path")
                            .min_w_0()
                            .truncate()
                            .font_family(FONT_MONO)
                            .text_color(colors.text_soft)
                            .child(ltr(compact_path(&home, 48)))
                            .hinted(Hint::value(ltr(&home)), None),
                    )
            }))
            .child(
                div()
                    .mt(px(4.))
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(16.))
                    .child(
                        Button::new("start-projects", t(cx, "runtimes.projectsStartScan"))
                            .variant(ButtonVariant::Primary)
                            .disabled(self.picking)
                            .on_click(cx.listener(|this, _, _, cx| this.start(Vec::new(), cx))),
                    )
                    .child(
                        TextButton::new("choose-folder", t(cx, "common.chooseFolder"))
                            .disabled(self.picking)
                            .on_click(cx.listener(|this, _, _, cx| this.choose(cx))),
                    ),
            )
        };
        let label = if scanning {
            t_with(cx, "cleanup.scanningTitle", &[("scope", &self.scope(cx))])
        } else {
            t(cx, "runtimes.tabProjects")
        };
        list_card("projects-stage", label, cx)
            .items_center()
            .justify_center()
            .text_center()
            .gap(px(10.))
            .px(px(24.))
            .child(illustration_at(
                Illustration::DevRuntimes,
                size(px(184.), px(152.)),
                cx,
            ))
            .child(body)
            .children(card_feedback(&self.feedback, SLOT, cx))
            .into_any_element()
    }

    fn scope(&self, cx: &App) -> SharedString {
        match self.roots.as_deref() {
            Some([only]) => compact_path(only, 48).into(),
            _ => t(cx, "cleanup.homeFolder"),
        }
    }

    fn progress(&self, cx: &mut Context<Self>) -> Div {
        let muted = tokens(cx).muted;
        let progress = self.progress.as_ref();
        let path = progress.map(|progress| progress.current_path.as_str());
        let path: SharedString = match path.filter(|path| !path.is_empty()) {
            Some(path) => ltr(compact_path(path, 72)).into(),
            None => t(cx, "cleanup.preparing"),
        };
        let figures = progress.map(|progress| {
            let folders = progress.dirs_visited;
            div()
                .flex_row_dir(cx)
                .flex_wrap()
                .gap(px(16.))
                .text_size(FS_MICRO)
                .text_color(muted)
                .child(t_count(
                    cx,
                    "scan.dirsScanned",
                    folders,
                    &[("formatted", &count(folders))],
                ))
                .when(progress.artifacts_found > 0, |this| {
                    this.child(item_count(progress.artifacts_found, cx))
                })
                .when(progress.total_bytes > 0, |this| {
                    this.child(bytes(progress.total_bytes))
                })
        });
        div()
            .w_full()
            .max_w(px(460.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .text_size(FS_META)
                    .text_color(muted)
                    .child(div().flex_1().min_w_0().truncate().child(path))
                    .children(progress.map(|progress| {
                        div()
                            .flex_none()
                            .text_size(FS_MICRO)
                            .child(duration(progress.elapsed_ms))
                    })),
            )
            .child(progress_bar(
                "projects-progress",
                self.share as f32,
                t(cx, "scan.progress"),
                cx,
            ))
            .children(figures)
            .child(
                div().mt(px(8.)).flex().justify_center().child(
                    Button::new("stop-projects", t(cx, "scan.stop"))
                        .variant(ButtonVariant::DangerGhost)
                        .loading(self.stopping)
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                ),
            )
    }

    fn head(&self, cx: &mut Context<Self>) -> Div {
        let (by_kind, by_sort) = (cx.weak_entity(), cx.weak_entity());
        let any = SelectOption::new(None, t(cx, "runtimes.categoryAll"));
        let kinds = KINDS.map(|(kind, name)| SelectOption::new(Some(kind), name));
        let custom = self.roots.as_deref().and_then(<[String]>::first);
        toolbar(true, cx)
            .child(div().flex_1().min_w(px(180.)).child(SearchField::new(
                &self.search,
                t(cx, "runtimes.projectsSearchPlaceholder"),
            )))
            .child(
                Select::new(
                    "projects-kind",
                    t(cx, "runtimes.projectsFilterKind"),
                    self.kind,
                    std::iter::once(any).chain(kinds),
                    move |value, _, cx| {
                        let _ = by_kind.update(cx, |this, cx| {
                            this.kind = value;
                            cx.notify();
                        });
                    },
                )
                .compact(),
            )
            .child(
                Select::new(
                    "projects-sort",
                    t(cx, "runtimes.projectsSortLabel"),
                    self.sort,
                    [
                        SelectOption::new(Sort::Stale, t(cx, "runtimes.projectsSortStale")),
                        SelectOption::new(Sort::Size, t(cx, "runtimes.sortSize")),
                    ],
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
            .children(custom.map(|root| {
                chip_button(
                    "clear-root",
                    format!("{}  ×", ltr(compact_path(root, 28))),
                    cx,
                    cx.listener(|this, _, _, cx| this.start(Vec::new(), cx)),
                )
            }))
            .child(
                IconButton::new("choose", "folder-open-bold", t(cx, "common.chooseFolder"))
                    .small()
                    .disabled(self.picking)
                    .on_click(cx.listener(|this, _, _, cx| this.choose(cx))),
            )
            .child(refresh_button(
                t(cx, "runtimes.refresh"),
                self.sweep.is_loading(),
                false,
                cx,
                cx.listener(|this, _, _, cx| this.sweep_again(true, cx)),
            ))
    }

    fn row(&self, item: &ProjectArtifact, cx: &mut Context<Self>) -> AnyElement {
        let (this, id) = (cx.weak_entity(), item.id.clone());
        let path = item.artifact_path.clone();
        let mut meta = vec![ltr(compact_path(&path, 76)).into_any_element()];
        if item.project_mtime > 0 {
            let when = ago(item.project_mtime, cx);
            meta.push(t_with(cx, "runtimes.modified", &[("when", &when)]).into_any_element());
        }
        ItemRow::new(
            item.id.clone(),
            Check {
                label: format!("{} {}", item.project_name, item.artifact_name).into(),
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
                .child(div().min_w_0().truncate().child(item.project_name.clone()))
                .child(tag(item.artifact_name.clone(), TagTone::Quiet, cx)),
            bytes(item.bytes),
        )
        .top_level()
        .meta(meta)
        .action(Some(
            IconButton::new("reveal", "folder-open-bold", reveal_label(cx))
                .small()
                .on_click(cx.listener(move |this, _, _, cx| this.reveal(path.clone(), cx)))
                .into_any_element(),
        ))
        .into_any_element()
    }

    fn heading(&self, shown: &[ProjectArtifact], cx: &mut Context<Self>) -> Div {
        let ids: Rc<[String]> = shown.iter().map(|item| item.id.clone()).collect();
        let picked = ids.iter().filter(|id| self.selected.contains(*id)).count();
        let on = picked == ids.len();
        let title = t(cx, "runtimes.tabProjects");
        let this = cx.weak_entity();
        let check = Check {
            label: t_with(cx, "runtimes.selectAllIn", &[("section", &title)]),
            on,
            partial: picked > 0 && !on,
            disabled: false,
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
        };
        section_head(title, all_check(check, cx), cx)
    }

    fn footer(&self, cx: &mut Context<Self>) -> SelectionBar {
        let chosen = self.chosen(cx);
        if chosen.is_empty() {
            let total = self.all().len() as u64;
            let bar = SelectionBar::new().hint(t(cx, "cleanup.selectHint"));
            if total == 0 {
                return bar;
            }
            return bar
                .label(item_count(total, cx))
                .value(bytes(self.all().iter().map(|item| item.bytes).sum()));
        }
        let muted = tokens(cx).muted;
        let names: Vec<SharedString> = chosen
            .iter()
            .map(|item| item.project_name.clone().into())
            .collect();
        let marks = chosen
            .iter()
            .take(10)
            .map(|_| selection_mark(icon("package-bold", px(12.), muted), cx).into_any_element());
        SelectionBar::new()
            .value(bytes(chosen.iter().map(|item| item.bytes).sum()))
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

    fn choose_action(&self, cx: &mut Context<Self>) -> Button {
        Button::new("choose-folder", t(cx, "common.chooseFolder"))
            .disabled(self.picking)
            .on_click(cx.listener(|this, _, _, cx| this.choose(cx)))
    }
}

impl Render for Projects {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let canceled = self.sweep.data.as_ref().is_some_and(|found| found.canceled);
        let started = self.roots.is_some();
        let loading = self.sweep.is_loading();
        let scanning = started
            && loading
            && (self.sweep.data.is_none() && self.sweep.error.is_none() || canceled);
        if !started || scanning {
            return self.stage(scanning, cx);
        }
        let card = list_card("projects-list", t(cx, "runtimes.tabProjects"), cx);
        if canceled {
            return card
                .child(
                    EmptyState::new(t(cx, "scan.canceled"))
                        .illustration(Illustration::Error)
                        .body(t(cx, "cleanup.canceledBody"))
                        .large()
                        .action(
                            Button::new("start-again", t(cx, "cleanup.startAgain"))
                                .variant(ButtonVariant::Primary)
                                .disabled(self.picking)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.sweep_again(false, cx)),
                                ),
                        )
                        .secondary(
                            TextButton::new("choose-folder", t(cx, "common.chooseFolder"))
                                .disabled(self.picking)
                                .on_click(cx.listener(|this, _, _, cx| this.choose(cx))),
                        ),
                )
                .into_any_element();
        }
        let shown = self.visible(cx);
        let body = if let Some(error) = &self.sweep.error {
            EmptyState::new(t(cx, "errors.generic"))
                .illustration(Illustration::Error)
                .body(error.message.clone())
                .large()
                .action(
                    Button::new("retry", t(cx, "common.retry"))
                        .variant(ButtonVariant::Primary)
                        .on_click(cx.listener(|this, _, _, cx| this.sweep_again(false, cx))),
                )
                .into_any_element()
        } else if !shown.is_empty() {
            div()
                .id("projects")
                .role(Role::List)
                .flex()
                .flex_col()
                .gap(px(2.))
                .pb(px(8.))
                .children(shown.iter().map(|item| self.row(item, cx)))
                .into_any_element()
        } else if self.all().is_empty() {
            EmptyState::new(t(cx, "runtimes.projectsEmptyTitle"))
                .illustration(Illustration::DevRuntimes)
                .body(t(cx, "runtimes.projectsEmptyBody"))
                .large()
                .action(self.choose_action(cx))
                .into_any_element()
        } else {
            EmptyState::new(t(cx, "runtimes.noMatches"))
                .illustration(Illustration::SearchEmpty)
                .large()
                .action(
                    Button::new("clear-filters", t(cx, "apps.clearFilters")).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.kind = None;
                            this.search
                                .update(cx, |search, cx| search.set_value("", window, cx));
                            cx.notify();
                        },
                    )),
                )
                .into_any_element()
        };
        let listed = self.sweep.error.is_none() && !shown.is_empty();
        card.child(self.head(cx))
            .children(listed.then(|| self.heading(&shown, cx)))
            .child(
                div()
                    .id("projects-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(body),
            )
            .children(card_feedback(&self.feedback, SLOT, cx))
            .child(self.footer(cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_gives_two_fifths_to_walking_and_the_rest_to_sizing() {
        let mut progress = ProjectSweepProgress {
            phase: "walking".into(),
            current_path: String::new(),
            dirs_visited: 0,
            artifacts_found: 0,
            artifacts_sized: 0,
            total_bytes: 0,
            roots_done: 0,
            roots_total: 2,
            elapsed_ms: 0,
        };
        assert_eq!(sweep_share(&progress), 0.);
        progress.roots_done = 2;
        assert_eq!(sweep_share(&progress), 0.4);
        progress.phase = "sizing".into();
        progress.artifacts_found = 4;
        progress.artifacts_sized = 2;
        assert!((sweep_share(&progress) - 0.7).abs() < 1e-9);
    }
}
