//! Copies of the same file: the search, which copy stays, and trading extras
//! for clones that cost no space.

use super::panel::{Choice, CleanupPanel, Kind, dialog_row};
use crate::components::{
    Button, ButtonVariant, Checkbox, Collapse, ConfirmRequest, DIALOG_LG, DIALOG_SM, DialogFrame,
    DisclosureChevron, EmptyState, Feedback, Hint, Hinted as _, IconButton, Illustration, Message,
    Modal, Notice, NoticeTone, NoticeVariant, RowMarkSize, Select, SelectOption, Switch, TagTone,
    TextButton, bouncing_list, confirm, context_menu, control, dialog_actions, dialog_body,
    dialog_content, icon, open_modal, outcome_tone, progress_bar, reveal_label, row_feedback,
    row_mark, size_figure, spinner, tag,
};
use crate::features::parts::picture;
use crate::features::scan::preview_paths;
use crate::format::{ago, bytes, compact_path, count, date, ltr, percent, signed};
use crate::i18n::{t, t_with};
use crate::services::duplicates::{
    duplicates_apply_rule, duplicates_cached, duplicates_cancel, duplicates_deduplicate_zero_loss,
    duplicates_scan, media_thumbnail,
};
use crate::services::open::reveal_path;
use crate::store::{call, failed, pick, remove, store};
use crate::theme::{FS_META, FS_MICRO, RADIUS_MD, RADIUS_SM, tokens};
use dustbunny_core::cleanup::{CleanupCategory, SafetyLevel};
use dustbunny_core::duplicates::{
    DeduplicateMode, DuplicateGroupDetail, DuplicateKeepRule, DuplicateMember, DuplicatePhase,
    DuplicateProgress, DuplicateScanResult, MatchKind, PerceptualHashAlgorithm,
    SimilarMediaOptions,
};
use dustbunny_core::filetypes::FileType;
use dustbunny_core::settings::Settings;
use dustbunny_core::tree::NodeId;
use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FontWeight, Image, IntoElement,
    KeyDownEvent, ListAlignment, ListState, ObjectFit, ParentElement as _, Render, Role,
    SharedString, StyledImage as _, Subscription, Window, div, img, list, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use gpui_component::scroll::ScrollableElement as _;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

const THUMBNAIL_PX: u32 = 160;
const THUMBNAILS: usize = 256;
const GROUP_HEIGHT: f32 = 56.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Search,
    Rule,
}

/// Small pictures of the copies, oldest dropped first.
#[derive(Default)]
struct Thumbnails {
    /// `None` until the picture is read, and for files that have none.
    read: HashMap<String, Option<Arc<Image>>>,
    order: VecDeque<String>,
}

pub(super) struct Duplicates {
    result: Option<DuplicateScanResult>,
    busy: Option<Busy>,
    canceling: bool,
    run: u64,
    progress: Option<DuplicateProgress>,
    error: Option<SharedString>,
    rule: DuplicateKeepRule,
    prefer: Option<String>,
    similar: bool,
    options: SimilarMediaOptions,
    /// Indexes into the result's groups that pass the filters.
    shown: Vec<usize>,
    open: HashSet<u64>,
    rows: ListState,
    trading: bool,
    thumbnails: Thumbnails,
}

pub(super) fn similarity(group: &DuplicateGroupDetail) -> Option<u8> {
    match group.match_kind {
        MatchKind::ExactBytes => None,
        MatchKind::SimilarImage { similarity_pct }
        | MatchKind::SimilarVideo { similarity_pct }
        | MatchKind::SimilarAudio { similarity_pct } => Some(similarity_pct),
    }
}

fn kept_member(group: &DuplicateGroupDetail) -> Option<&DuplicateMember> {
    let mut members = group.members.iter();
    members
        .find(|member| member.kept)
        .or_else(|| group.members.first())
}

/// Elects another copy to keep, in memory only.
fn keep(result: &mut DuplicateScanResult, group: u64, node: NodeId) {
    let mut groups = result.groups.iter_mut();
    let Some(group) = groups.find(|it| it.group_id == group) else {
        return;
    };
    if !group.members.iter().any(|member| member.node_id == node) {
        return;
    }
    for member in &mut group.members {
        member.kept = member.node_id == node;
    }
    let extras = group.members.iter().filter(|member| !member.kept);
    group.reclaimable_bytes = extras.map(|member| member.allocated).sum();
    result.reclaimed_bytes = result.groups.iter().map(|it| it.reclaimable_bytes).sum();
}

/// Takes copies out of the selection that a new result keeps or no longer has,
/// so nothing is removed that the user last saw as an extra.
fn carry_selection(
    selected: &mut HashSet<NodeId>,
    before: Option<&DuplicateScanResult>,
    after: &DuplicateScanResult,
) {
    let ids = |result: &DuplicateScanResult, only_kept: bool| -> HashSet<NodeId> {
        let members = result.groups.iter().flat_map(|group| &group.members);
        members
            .filter(|member| member.kept || !only_kept)
            .map(|member| member.node_id)
            .collect()
    };
    let (had, was_kept) = before
        .map(|before| (ids(before, false), ids(before, true)))
        .unwrap_or_default();
    let (has, is_kept) = (ids(after, false), ids(after, true));
    selected.retain(|id| {
        let newly_kept = is_kept.contains(id) && !was_kept.contains(id);
        let vanished = had.contains(id) && !has.contains(id);
        !newly_kept && !vanished
    });
}

impl Duplicates {
    pub(super) fn new(settings: &Settings) -> Self {
        Self {
            result: None,
            busy: None,
            canceling: false,
            run: 0,
            progress: None,
            error: None,
            rule: settings.duplicate_keep_rule,
            prefer: None,
            similar: settings.similar_media_enabled,
            options: settings.similar_media_options,
            shown: Vec::new(),
            open: HashSet::new(),
            rows: ListState::new(0, ListAlignment::Top, px(300.)),
            trading: false,
            thumbnails: Thumbnails::default(),
        }
    }

    fn groups(&self) -> &[DuplicateGroupDetail] {
        self.result.as_ref().map_or(&[], |result| &result.groups)
    }

    fn members(&self) -> impl Iterator<Item = &DuplicateMember> {
        self.groups().iter().flat_map(|group| &group.members)
    }

    fn shown_groups(&self) -> impl Iterator<Item = &DuplicateGroupDetail> {
        self.shown.iter().filter_map(|at| self.groups().get(*at))
    }

    pub(super) fn has_groups(&self) -> bool {
        !self.groups().is_empty()
    }

    pub(super) fn kinds(&self) -> Vec<Kind> {
        let kept = self.groups().iter().filter_map(kept_member);
        kept.map(|member| Kind::of(member.file_type)).collect()
    }

    pub(super) fn heard(&mut self, progress: &DuplicateProgress) {
        if self.busy == Some(Busy::Search) {
            self.progress = Some(*progress);
        }
    }

    /// How far a running search is.
    pub(super) fn search_share(&self) -> Option<f32> {
        (self.busy == Some(Busy::Search)).then(|| match self.progress {
            Some(progress) if progress.total > 0 => progress.done as f32 / progress.total as f32,
            _ => 0.,
        })
    }

    pub(super) fn rail_note(&self, cx: &App) -> SharedString {
        if let Some(share) = self.search_share() {
            let percent = ((share * 100.).floor() as u64).to_string();
            return t_with(
                cx,
                "cleanup.duplicatesRailProgress",
                &[("percent", &percent)],
            );
        }
        let Some(result) = &self.result else {
            return t(cx, "cleanup.duplicatesNotChecked");
        };
        let extras = self.members().filter(|member| !member.kept).count() as u64;
        let extras = t_with(cx, "cleanup.extraCount", &[("count", &count(extras))]);
        format!("{extras} · {}", bytes(result.reclaimed_bytes)).into()
    }

    pub(super) fn summary(&self, cx: &App) -> Option<SharedString> {
        self.result.as_ref()?;
        let members = || self.shown_groups().flat_map(|group| &group.members);
        let extras: Vec<_> = members().filter(|member| !member.kept).collect();
        let size = extras.iter().map(|member| member.allocated).sum();
        let kept = members().filter(|member| member.kept).count() as u64;
        let line = t_with(
            cx,
            "cleanup.duplicateSummary",
            &[
                ("extras", &count(extras.len() as u64)),
                ("kept", &count(kept)),
            ],
        );
        Some(format!("{line} · {}", bytes(size)).into())
    }

    pub(super) fn choices(&self) -> Vec<Choice<'_>> {
        let groups = self.groups().iter().filter_map(|group| {
            let kept = kept_member(group)?;
            Some(group.members.iter().map(|member| Choice {
                id: member.node_id,
                name: &member.name,
                path: &member.path,
                category: CleanupCategory::Duplicates,
                safety: SafetyLevel::Review,
                bytes: member.allocated,
                kept: Some(&kept.path),
            }))
        });
        groups.flatten().collect()
    }

    pub(super) fn filter(&mut self, kind: Kind, found: impl Fn(&[&str]) -> bool) {
        let groups = self.groups().iter().enumerate();
        let shown: Vec<_> = groups
            .filter(|(_, group)| {
                let kept = kept_member(group);
                kept.is_some_and(|kept| kind.takes(kept.file_type))
                    && group
                        .members
                        .iter()
                        .any(|member| found(&[&member.name, &member.path]))
            })
            .map(|(index, _)| index)
            .collect();
        if shown != self.shown {
            self.rows.reset(shown.len());
            self.shown = shown;
        }
    }

    /// The groups found byte for byte equal with extras selected: the copy to
    /// keep, then the ones to trade for clones of it.
    fn exact_targets(
        &self,
        selected: &HashSet<NodeId>,
    ) -> Vec<(DuplicateMember, Vec<DuplicateMember>)> {
        let exact = self
            .groups()
            .iter()
            .filter(|group| similarity(group).is_none());
        exact
            .filter_map(|group| {
                let kept = kept_member(group)?.clone();
                let extras = group.members.iter();
                let extras: Vec<_> = extras
                    .filter(|it| !it.kept && selected.contains(&it.node_id))
                    .cloned()
                    .collect();
                (!extras.is_empty()).then_some((kept, extras))
            })
            .collect()
    }

    fn thumbnail(&self, member: &DuplicateMember) -> Option<Arc<Image>> {
        self.thumbnails.read.get(&member.path_b64)?.clone()
    }

    /// The keyboard order: each group, then its copies while it is open.
    fn line_groups(&self) -> Vec<(usize, Option<usize>)> {
        let mut lines = Vec::new();
        for (index, group) in self.shown_groups().enumerate() {
            lines.push((index, None));
            if self.open.contains(&group.group_id) {
                lines.extend((0..group.members.len()).map(|member| (index, Some(member))));
            }
        }
        lines
    }
}

/// The picture of a copy, or the icon of its kind.
fn thumbnail(member: &DuplicateMember, picture: Option<Arc<Image>>, glyph: f32, cx: &App) -> Div {
    let colors = tokens(cx);
    let name = if member.file_type == FileType::Image {
        "images-bold"
    } else {
        "file-x-bold"
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(RADIUS_SM)
        .bg(colors.surface_sunken)
        .map(|this| match picture {
            Some(picture) => this.child(
                img(picture)
                    .size_full()
                    .rounded(RADIUS_SM)
                    .object_fit(ObjectFit::Cover),
            ),
            None => this.child(icon(name, px(glyph), colors.muted)),
        })
}

fn dimensions(member: &DuplicateMember) -> Option<String> {
    let (width, height) = member.dimensions?;
    Some(ltr(format!("{width}×{height}")))
}

impl CleanupPanel {
    /// Reads a finished search, and searches again when `again` and the last
    /// one no longer holds.
    pub(super) fn adopt_cached(&mut self, again: bool, cx: &mut Context<Self>) {
        let again = again && self.duplicates.result.is_some();
        let id = self.id.clone();
        self.duplicates.run += 1;
        let run = self.duplicates.run;
        call(
            cx,
            move |app| duplicates_cached(app, id),
            move |this, found, cx| {
                if this.duplicates.run != run {
                    return;
                }
                match found {
                    Ok(Some(found)) => this.adopt(found, cx),
                    _ if again => this.search_duplicates(cx),
                    _ => {}
                }
            },
        );
    }

    fn adopt(&mut self, result: DuplicateScanResult, cx: &mut Context<Self>) {
        let before = self.duplicates.result.as_ref();
        carry_selection(&mut self.selected, before, &result);
        self.duplicates.result = Some(result);
        self.duplicates.error = None;
        self.refresh(cx);
    }

    fn search_duplicates(&mut self, cx: &mut Context<Self>) {
        let it = &mut self.duplicates;
        it.run += 1;
        it.canceling = false;
        it.progress = None;
        it.error = None;
        it.busy = Some(Busy::Search);
        cx.notify();
        let (run, similar, rule) = (it.run, it.similar, it.rule);
        let (prefer, options) = (it.prefer.clone(), similar.then_some(it.options));
        let id = self.id.clone();
        call(
            cx,
            move |app| duplicates_scan(app, id, similar, rule, prefer, options),
            move |this, result, cx| {
                let it = &mut this.duplicates;
                if it.run != run {
                    return;
                }
                let canceled = std::mem::take(&mut it.canceling);
                it.busy = None;
                it.progress = None;
                match result {
                    Ok(result) => this.adopt(result, cx),
                    Err(error) if !canceled => it.error = Some(error.message.into()),
                    Err(_) => {}
                }
                cx.notify();
            },
        );
    }

    fn cancel_search(&mut self, cx: &mut Context<Self>) {
        self.duplicates.canceling = true;
        cx.notify();
        let id = self.id.clone();
        call(
            cx,
            move |app| duplicates_cancel(app, id),
            |this, result, cx| {
                if let Err(error) = result {
                    this.duplicates.canceling = false;
                    this.fail(error.message, cx);
                }
            },
        );
    }

    /// Elects the copies to keep again by the chosen rule. A rule that cannot
    /// be used goes back to `before`.
    fn apply_rule(&mut self, before: Option<DuplicateKeepRule>, cx: &mut Context<Self>) {
        let it = &mut self.duplicates;
        if it.result.is_none() {
            cx.notify();
            return;
        }
        it.run += 1;
        it.busy = Some(Busy::Rule);
        it.error = None;
        cx.notify();
        let (run, rule, prefer) = (it.run, it.rule, it.prefer.clone());
        let id = self.id.clone();
        call(
            cx,
            move |app| duplicates_apply_rule(app, id, rule, prefer),
            move |this, result, cx| {
                let it = &mut this.duplicates;
                if it.run != run {
                    return;
                }
                it.busy = None;
                match result {
                    Ok(result) => this.adopt(result, cx),
                    Err(error) => {
                        it.error = Some(error.message.into());
                        it.rule = before.unwrap_or(it.rule);
                    }
                }
                cx.notify();
            },
        );
    }

    fn save_choice(
        &self,
        change: impl FnOnce(&mut Settings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let saved = store(cx).update(cx, |store, cx| store.change_settings(change, cx));
        cx.spawn(async move |this, cx| {
            if let Err(error) = saved.await {
                let _ = this.update(cx, |this, cx| this.fail(error.message, cx));
            }
        })
        .detach();
    }

    fn choose_rule(&mut self, rule: DuplicateKeepRule, cx: &mut Context<Self>) {
        let before = self.duplicates.rule;
        if self.duplicates.busy.is_some() || rule == before {
            return;
        }
        self.duplicates.rule = rule;
        self.save_choice(move |settings| settings.duplicate_keep_rule = rule, cx);
        self.apply_rule(Some(before), cx);
    }

    fn choose_prefer(&mut self, cx: &mut Context<Self>) {
        let picked = pick(t(cx, "cleanup.preferFolderTitle"), true, cx);
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| match picked {
                Ok(Some(folder)) => {
                    this.duplicates.prefer = Some(folder.to_string_lossy().into_owned());
                    if this.duplicates.busy.is_none() {
                        this.apply_rule(None, cx);
                    }
                    cx.notify();
                }
                Ok(None) => {}
                Err(error) => {
                    this.duplicates.error = Some(error.into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn keep_copy(&mut self, group: u64, node: NodeId, cx: &mut Context<Self>) {
        if self.duplicates.busy.is_some() {
            return;
        }
        if let Some(mut result) = self.duplicates.result.clone() {
            keep(&mut result, group, node);
            self.adopt(result, cx);
        }
    }

    /// Trades the selected exact extras for clones that share their space.
    fn trade(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let groups = self.duplicates.exact_targets(&self.selected);
        if groups.is_empty() || self.duplicates.trading {
            return;
        }
        let extras = || groups.iter().flat_map(|(_, extras)| extras);
        let total = count(extras().count() as u64);
        let size = bytes(extras().map(|member| member.allocated).sum());
        let answer = confirm(
            ConfirmRequest {
                title: t(cx, "cleanup.zeroLossConfirmTitle"),
                message: t_with(
                    cx,
                    "cleanup.zeroLossConfirmBody",
                    &[("count", &total), ("size", &size)],
                ),
                ok_label: t(cx, "cleanup.zeroLossAction"),
                danger: false,
            },
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await {
                let _ = this.update(cx, |this, cx| this.trade_confirmed(groups, cx));
            }
        })
        .detach();
    }

    fn trade_confirmed(
        &mut self,
        groups: Vec<(DuplicateMember, Vec<DuplicateMember>)>,
        cx: &mut Context<Self>,
    ) {
        self.duplicates.trading = true;
        cx.notify();
        let id = self.id.clone();
        remove(
            cx,
            move |app| {
                let (mut replaced, mut lost, mut freed) = (0, 0, 0);
                for (kept, extras) in groups {
                    let targets = extras.into_iter().map(|member| member.path_b64).collect();
                    let done = duplicates_deduplicate_zero_loss(
                        app,
                        id.clone(),
                        kept.path_b64,
                        targets,
                        DeduplicateMode::Auto,
                    )?;
                    replaced += done.replaced;
                    lost += done.failed;
                    freed += done.bytes_reclaimed;
                }
                Ok((replaced, lost, freed))
            },
            |this, result: crate::services::ApiResult<_>, cx| {
                this.duplicates.trading = false;
                // A call that fails may have replaced files first, so what is
                // on screen no longer holds either way.
                let changed = match result {
                    Ok((replaced, lost, freed)) => {
                        let (total, size) = (count(replaced as u64), bytes(freed));
                        let message = Message::new(outcome_tone(replaced as u64, lost as u64))
                            .title(t(cx, "cleanup.zeroLossDoneTitle"))
                            .text(t_with(
                                cx,
                                "cleanup.zeroLossDoneBody",
                                &[("count", &total), ("size", &size)],
                            ));
                        this.tell("cleanup-zero-loss", message, cx);
                        replaced > 0
                    }
                    Err(error) => {
                        this.fail(error.message, cx);
                        true
                    }
                };
                if changed {
                    this.selected.clear();
                    this.duplicates.result = None;
                    this.search_duplicates(cx);
                    this.changed(cx);
                }
                cx.notify();
            },
        );
    }

    fn want_thumbnails(&mut self, group: usize, cx: &mut Context<Self>) {
        let Some(group) = self.duplicates.groups().get(group) else {
            return;
        };
        let images = group.members.iter();
        let missing: Vec<_> = images
            .filter(|member| member.file_type == FileType::Image && !member.path_b64.is_empty())
            .map(|member| member.path_b64.clone())
            .filter(|path| !self.duplicates.thumbnails.read.contains_key(path))
            .collect();
        for path in missing {
            let kept = &mut self.duplicates.thumbnails;
            kept.read.insert(path.clone(), None);
            kept.order.push_back(path.clone());
            if kept.order.len() > THUMBNAILS
                && let Some(oldest) = kept.order.pop_front()
                && let Some(Some(picture)) = kept.read.remove(&oldest)
            {
                picture.remove_asset(cx);
            }
            let asked = path.clone();
            call(
                cx,
                move |app| picture(&media_thumbnail(app, asked, THUMBNAIL_PX).ok()?),
                move |this, picture, cx| {
                    if let Some(slot) = this.duplicates.thumbnails.read.get_mut(&path) {
                        *slot = picture;
                        cx.notify();
                    }
                },
            );
        }
    }

    pub(super) fn duplicate_buttons(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.duplicates.result.is_none() {
            return Vec::new();
        }
        let extras = self.duplicates.members().filter(|member| !member.kept);
        let extras = extras.map(|member| member.node_id).collect();
        let all = self.duplicates.members().map(|it| it.node_id).collect();
        self.select_buttons(
            "cleanup.selectAllExtras",
            "cleanup.clearSelection",
            extras,
            all,
            cx,
        )
    }

    pub(super) fn duplicates_view(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut parts = vec![self.duplicates_bar(cx).into_any_element()];
        parts.extend(
            self.slot("cleanup-zero-loss", cx)
                .map(IntoElement::into_any_element),
        );
        let searching = self.duplicates.busy == Some(Busy::Search);
        if searching {
            parts.push(self.search_progress(cx).into_any_element());
        }
        if self.duplicates.result.is_none() && !searching {
            parts.push(
                div()
                    .flex_1()
                    .min_h_0()
                    .m(px(16.))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(
                        EmptyState::new(t(cx, "cleanup.findDuplicatesTitle"))
                            .body(t(cx, "cleanup.findDuplicatesBody"))
                            .illustration(Illustration::Duplicates)
                            .large()
                            .action(
                                Button::new("find", t(cx, "cleanup.findDuplicatesAction"))
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.search_duplicates(cx);
                                    })),
                            ),
                    )
                    .into_any_element(),
            );
        }
        parts.extend(self.duplicate_notes(cx));
        if self.duplicates.result.is_some() {
            parts.push(self.list_tools(cx).into_any_element());
            parts.push(self.group_list(cx));
        }
        parts
    }

    fn duplicates_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let it = &self.duplicates;
        let busy = it.busy.is_some();
        let rules = [
            (DuplicateKeepRule::Oldest, "keepRuleOldest"),
            (DuplicateKeepRule::Newest, "keepRuleNewest"),
            (DuplicateKeepRule::ShortestPath, "keepRuleShortestPath"),
            (DuplicateKeepRule::DeepestPath, "keepRuleDeepestPath"),
            (
                DuplicateKeepRule::HighestResolution,
                "keepRuleHighestResolution",
            ),
        ]
        .map(|(rule, key)| SelectOption::new(rule, t(cx, &format!("cleanup.{key}"))));
        let this = cx.weak_entity();
        let (prefer_label, hint) = match &it.prefer {
            Some(folder) => {
                let shown = ltr(compact_path(folder, 28));
                let mut hint = Hint::label(t(cx, "cleanup.preferFolder"));
                hint.value = Some(ltr(folder).into());
                hint.hint = Some(t(cx, "cleanup.preferFolderHint"));
                let label = t_with(cx, "cleanup.preferFolderSet", &[("folder", &shown)]);
                (label, hint)
            }
            None => {
                let label = t(cx, "cleanup.preferFolder");
                (label.clone(), Hint::label(label))
            }
        };
        let trades = !it.exact_targets(&self.selected).is_empty();
        div()
            .id("duplicates-tools")
            .role(Role::Group)
            .aria_label(t(cx, "cleanup.duplicatesTools"))
            .flex_none()
            .flex_row_dir(cx)
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .px(px(16.))
            .py(px(10.))
            .bg(colors.surface_sunken.alpha(0.35))
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .text_size(FS_MICRO)
                    .text_color(colors.muted)
                    .child(t(cx, "cleanup.keepRule"))
                    .child(
                        div().min_w(px(148.)).text_color(colors.text).child(
                            Select::new(
                                "keep-rule",
                                t(cx, "cleanup.keepRule"),
                                it.rule,
                                rules,
                                move |rule, _, cx| {
                                    let _ = this.update(cx, |this, cx| this.choose_rule(rule, cx));
                                },
                            )
                            .compact()
                            .disabled(busy),
                        ),
                    ),
            )
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div()
                            .id("prefer")
                            .child(
                                IconButton::new("prefer", "folder-open-bold", prefer_label)
                                    .small()
                                    .tooltip(false)
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.choose_prefer(cx);
                                    })),
                            )
                            .hinted(hint, None),
                    )
                    .when(it.prefer.is_some(), |this| {
                        this.child(
                            IconButton::new(
                                "clear-prefer",
                                "x-bold",
                                t(cx, "cleanup.clearPreferFolder"),
                            )
                            .small()
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.duplicates.prefer = None;
                                this.apply_rule(None, cx);
                            })),
                        )
                    }),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(6.))
                    .when(it.similar, |this| {
                        this.child(tag(t(cx, "cleanup.similarOnTag"), TagTone::Quiet, cx))
                    })
                    .when(trades, |this| {
                        this.child(
                            Button::new("trade", t(cx, "cleanup.zeroLossAction"))
                                .variant(ButtonVariant::Ghost)
                                .small()
                                .loading(it.trading)
                                .disabled(busy || it.trading)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.trade(window, cx);
                                })),
                        )
                    })
                    .child(
                        IconButton::new(
                            "options",
                            "gear-six-bold",
                            t(cx, "cleanup.duplicateOptions"),
                        )
                        .small()
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            let panel = cx.entity();
                            let (similar, options) =
                                (this.duplicates.similar, this.duplicates.options);
                            let dialog = cx.new(|_| OptionsDialog {
                                panel,
                                similar,
                                options,
                            });
                            open_modal(dialog, window, cx);
                        })),
                    )
                    .when(it.result.is_some(), |this| {
                        this.child(
                            IconButton::new(
                                "search-again",
                                "arrow-clockwise-bold",
                                t(cx, "cleanup.searchDuplicatesAgain"),
                            )
                            .small()
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.search_duplicates(cx))),
                        )
                    }),
            )
            .when(it.busy == Some(Busy::Rule), |this| {
                this.child(
                    div()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(6.))
                        .text_size(FS_MICRO)
                        .text_color(colors.muted)
                        .child(spinner(px(12.), colors.muted))
                        .child(t(cx, "cleanup.applyingKeepRule")),
                )
            })
    }

    fn search_progress(&self, cx: &mut Context<Self>) -> Div {
        let muted = tokens(cx).muted;
        let it = &self.duplicates;
        let similar = |progress: DuplicateProgress| progress.phase == DuplicatePhase::Similar;
        let phase = if it.canceling {
            "cleanup.cancelingDuplicates"
        } else if it.progress.is_some_and(similar) {
            "cleanup.duplicatesSimilarPhase"
        } else {
            "cleanup.duplicatesScanning"
        };
        let counted = it.progress.filter(|progress| progress.total > 0);
        let counted = counted.map(|progress| {
            let key = if similar(progress) {
                "cleanup.duplicatesSimilarProgress"
            } else {
                "cleanup.duplicatesProgress"
            };
            let (done, total) = (count(progress.done), count(progress.total));
            t_with(cx, key, &[("done", &done), ("total", &total)])
        });
        let label = t(cx, "cleanup.duplicatesSearching");
        div()
            .flex_none()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex_row_dir(cx)
                    .flex_wrap()
                    .items_baseline()
                    .gap(px(12.))
                    .text_size(FS_META)
                    .child(t(cx, phase))
                    .children(
                        counted.map(|text| div().text_size(FS_MICRO).text_color(muted).child(text)),
                    ),
            )
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(16.))
                    .child(div().flex_1().child(progress_bar(
                        "duplicate-search",
                        it.search_share().unwrap_or(0.),
                        label,
                        cx,
                    )))
                    .child(
                        Button::new("cancel-search", t(cx, "common.cancel"))
                            .variant(ButtonVariant::Ghost)
                            .small()
                            .disabled(it.canceling)
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_search(cx))),
                    ),
            )
    }

    fn duplicate_notes(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let it = &self.duplicates;
        let mut notes = Vec::new();
        let mut note = |tone, key: &str| {
            notes.push(Notice::new(NoticeVariant::Note, tone).body(Some(t(cx, key))));
        };
        if let Some(result) = &it.result {
            if result.truncated {
                note(NoticeTone::Neutral, "cleanup.duplicatesPartial");
            }
            if result.similar.truncated {
                note(NoticeTone::Warning, "cleanup.similarTruncated");
            }
            if result.similar.canceled {
                note(NoticeTone::Neutral, "cleanup.similarCanceled");
            }
            if it.similar && !result.similar.enabled && it.busy.is_none() {
                note(NoticeTone::Neutral, "cleanup.similarUnavailable");
            }
        }
        if let Some(error) = &it.error {
            let retry = cx.listener(|this, _, _, cx| this.search_duplicates(cx));
            notes.push(
                Notice::new(NoticeVariant::Note, NoticeTone::Warning)
                    .icon("warning-bold")
                    .body(Some(error.clone()))
                    .live(Role::Alert)
                    .child(TextButton::new("retry-search", t(cx, "common.retry")).on_click(retry)),
            );
        }
        let framed = notes.into_iter().map(|note| {
            let frame = div().flex_none().px(px(16.)).py(px(8.));
            frame.child(note).into_any_element()
        });
        framed.collect()
    }

    fn group_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.nav.focused(window) else {
            return;
        };
        let lines = self.duplicates.line_groups();
        let names: Vec<_> = lines
            .iter()
            .map(|(group, member)| {
                let group = self.duplicates.shown.get(*group);
                let group = group.and_then(|at| self.duplicates.groups().get(*at));
                let member = group.and_then(|group| match member {
                    Some(member) => group.members.get(*member),
                    None => kept_member(group),
                });
                member.map(|it| it.name.clone()).unwrap_or_default()
            })
            .collect();
        let next = self
            .nav
            .target(&event.keystroke, current, lines.len(), |index| {
                names[index].clone()
            });
        if let Some(next) = next {
            self.duplicates.rows.scroll_to_reveal_item(lines[next].0);
            self.nav.focus(next, window, cx);
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
        }
    }

    fn group_list(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.duplicates.shown.is_empty() {
            if self.duplicates.busy == Some(Busy::Search) {
                return div().flex_1().into_any_element();
            }
            let any = self.duplicates.has_groups();
            return self.nothing(any, cx).into_any_element();
        }
        let rows = list(
            self.duplicates.rows.clone(),
            cx.processor(|this, index, _, cx| this.group_row(index, cx)),
        );
        div()
            .id("duplicate-list")
            .role(Role::List)
            .relative()
            .flex_1()
            .min_h_0()
            .on_key_down(cx.listener(Self::group_key))
            .child(bouncing_list(
                &self.duplicates.rows,
                px(GROUP_HEIGHT),
                rows.size_full(),
            ))
            .vertical_scrollbar(&self.duplicates.rows)
            .into_any_element()
    }

    fn group_row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(at) = self.duplicates.shown.get(index).copied() else {
            return div().into_any_element();
        };
        self.want_thumbnails(at, cx);
        let Some(group) = self.duplicates.groups().get(at).cloned() else {
            return div().into_any_element();
        };
        let colors = tokens(cx).clone();
        let before = self.duplicates.shown_groups().take(index);
        let line: usize = before
            .map(|group| {
                let open = self.duplicates.open.contains(&group.group_id);
                1 + if open { group.members.len() } else { 0 }
            })
            .sum();
        let id = group.group_id;
        let open = self.duplicates.open.contains(&id);
        let picked = group.members.iter();
        let picked = picked.filter(|it| self.selected.contains(&it.node_id));
        let picked = count(picked.count() as u64);
        let picked = t_with(cx, "cleanup.selectedCount", &[("count", &picked)]);
        let alike = similarity(&group);
        let (glyph, tone, matching) = match alike {
            None => ("copy-bold", TagTone::Quiet, t(cx, "cleanup.exactMatch")),
            Some(share) => {
                let share = percent(f64::from(share) / 100., 0);
                let label = t_with(cx, "cleanup.similarPercent", &[("percent", &share)]);
                ("images-bold", TagTone::Warning, label)
            }
        };
        let name = match kept_member(&group) {
            Some(kept) => SharedString::from(kept.name.clone()),
            None => t(cx, "cleanup.catDuplicates"),
        };
        let copies = count(group.members.len() as u64);
        let focus = self.nav.row(line, cx);
        let head = control(("group", id as usize), Some(&focus), cx)
            .accessibility_label(name.clone())
            .aria_expanded(open)
            .w_full()
            .h(px(GROUP_HEIGHT))
            .flex_row_dir(cx)
            .items_center()
            .gap(px(12.))
            .px(px(12.))
            .rounded(RADIUS_SM)
            .hover(|style| style.bg(colors.row_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.duplicates.open.remove(&id) {
                    this.duplicates.open.insert(id);
                }
                cx.notify();
            }))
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
                    .gap(px(2.))
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(8.))
                            .child(div().min_w_0().truncate().text_size(FS_META).child(name))
                            .child(tag(
                                t_with(cx, "cleanup.groupCopies", &[("count", &copies)]),
                                TagTone::Quiet,
                                cx,
                            ))
                            .child(tag(matching, tone, cx)),
                    )
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(4.))
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .when(alike.is_some(), |this| {
                                this.child(icon("warning-bold", px(11.), colors.warning))
                                    .child(format!("{} ·", t(cx, "cleanup.similarCaution")))
                            })
                            .child(picked),
                    ),
            )
            .child(size_figure(
                bytes(group.reclaimable_bytes),
                Some(t(cx, "cleanup.reclaimableLabel")),
                true,
                cx,
            ))
            .child(DisclosureChevron::new(open));
        let members: Vec<_> = group
            .members
            .iter()
            .enumerate()
            .map(|(at, member)| {
                let line = open.then_some(line + at + 1);
                self.member_row(id, member, line, cx)
            })
            .collect();
        div()
            .px(px(4.))
            .pb(px(2.))
            .child(
                div()
                    .rounded(RADIUS_SM)
                    .when(open, |this| this.bg(colors.row_expanded))
                    .child(head)
                    .child(Collapse::new(
                        ("members", id as usize),
                        open,
                        div().pb(px(8.)).children(members),
                    )),
            )
            .into_any_element()
    }

    /// `line` is the row's place in keyboard order, while its group is open.
    fn member_row(
        &mut self,
        group: u64,
        member: &DuplicateMember,
        line: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let id = member.node_id;
        let checked = self.selected.contains(&id);
        let badge = if member.kept {
            t(cx, "cleanup.duplicateKeptBadge")
        } else {
            t(cx, "cleanup.duplicateExtraBadge")
        };
        let label = format!("{} {} ({badge})", t(cx, "cleanup.select"), member.name);
        let when = match member.mtime {
            time if time > 0 => ago(time, cx),
            _ => "—".to_owned(),
        };
        let focus = line.map(|line| self.nav.row(line, cx));
        let shown = thumbnail(member, self.duplicates.thumbnail(member), 18., cx);
        let row = div()
            .id(("member", id))
            .role(Role::ListItem)
            .h(px(64.))
            .mx(px(38.))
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
                control("main", focus.as_ref(), cx)
                    .accessibility_label(label)
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .rounded(RADIUS_SM)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(id, cx)))
                    .child(shown.size(px(44.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex_row_dir(cx)
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(FS_META)
                                            .child(member.name.clone()),
                                    )
                                    .when(member.kept, |this| {
                                        this.child(tag(badge, TagTone::Live, cx))
                                    })
                                    .children(dimensions(member).map(|size| {
                                        div()
                                            .flex_none()
                                            .px(px(6.))
                                            .text_size(FS_MICRO)
                                            .text_color(colors.muted)
                                            .child(size)
                                    })),
                            )
                            .child(
                                div()
                                    .id("path")
                                    .truncate()
                                    .text_size(FS_MICRO)
                                    .text_color(colors.muted)
                                    .child(ltr(compact_path(&member.path, 72)))
                                    .hinted(Hint::value(ltr(&member.path)), None),
                            ),
                    )
                    .child(size_figure(
                        bytes(member.allocated),
                        Some(when.into()),
                        true,
                        cx,
                    )),
            )
            .when(!member.kept, |this| {
                this.child(
                    div()
                        .flex_none()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(4.))
                        .pe(px(12.), cx)
                        .child(
                            Button::new("keep", t(cx, "cleanup.keepThisCopy"))
                                .variant(ButtonVariant::Ghost)
                                .small()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.keep_copy(group, id, cx);
                                })),
                        )
                        .child(
                            IconButton::new(
                                "compare",
                                "arrows-left-right-bold",
                                t(cx, "cleanup.compareCopies"),
                            )
                            .small()
                            .on_click(cx.listener(
                                move |_, _, window, cx| {
                                    let panel = cx.entity();
                                    let dialog = cx.new(|cx| CompareDialog {
                                        _panel: cx.observe(&panel, |_, _, cx| cx.notify()),
                                        panel,
                                        group,
                                        node: id,
                                        rows: cx.new(|_| Feedback::default()),
                                    });
                                    open_modal(dialog, window, cx);
                                },
                            )),
                        ),
                )
            });
        context_menu(row, self.item_menu(id, &member.path, cx)).into_any_element()
    }
}

/// Two copies side by side: the one that stays and one that could.
struct CompareDialog {
    panel: Entity<CleanupPanel>,
    group: u64,
    node: NodeId,
    rows: Entity<Feedback>,
    _panel: Subscription,
}

impl CompareDialog {
    fn group<'a>(&self, cx: &'a App) -> Option<&'a DuplicateGroupDetail> {
        let mut groups = self.panel.read(cx).duplicates.groups().iter();
        groups.find(|group| group.group_id == self.group)
    }

    fn answered(&self, row: NodeId, result: Result<(), String>, cx: &mut Context<Self>) {
        if let Err(error) = result {
            let message = failed(t(cx, "errors.generic"), error);
            self.rows.update(cx, |rows, cx| {
                rows.notify(Some(row.to_string().into()), message, cx);
            });
            cx.notify();
        }
    }

    fn side(
        &self,
        member: &DuplicateMember,
        kept: bool,
        both: [PathBuf; 2],
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = tokens(cx).clone();
        let (key, tone) = if kept {
            ("cleanup.compareKept", TagTone::Live)
        } else {
            ("cleanup.compareCandidate", TagTone::Neutral)
        };
        let modified = match member.mtime {
            time if time > 0 => date(time, cx),
            _ => "—".to_owned(),
        };
        let mut facts = vec![
            ("cleanup.compareSize", bytes(member.allocated)),
            ("cleanup.compareModified", modified),
            ("cleanup.comparePath", ltr(&member.path)),
        ];
        if let Some(size) = dimensions(member) {
            facts.insert(0, ("cleanup.compareDimensions", size));
        }
        let picture = self.panel.read(cx).duplicates.thumbnail(member);
        let id = member.node_id;
        let path = PathBuf::from(&member.path);
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .rounded(RADIUS_MD)
            .bg(colors.surface_sunken)
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .child(tag(t(cx, key), tone, cx))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight(550.))
                            .child(member.name.clone()),
                    ),
            )
            .child(
                thumbnail(member, picture, 26., cx)
                    .w_full()
                    .h(px(176.))
                    .rounded(RADIUS_MD),
            )
            .children(facts.into_iter().map(|(key, value)| {
                div()
                    .flex_row_dir(cx)
                    .items_start()
                    .gap(px(8.))
                    .text_size(FS_MICRO)
                    .child(
                        div()
                            .flex_none()
                            .w(px(88.))
                            .text_color(colors.muted)
                            .child(t(cx, key)),
                    )
                    .child(div().flex_1().min_w_0().child(value))
            }))
            .child(div().flex_1())
            .child(
                div()
                    .id(if kept { "kept" } else { "candidate" })
                    .flex_row_dir(cx)
                    .gap(px(6.))
                    .when(cfg!(target_os = "macos"), |this| {
                        this.child(
                            IconButton::new("look", "eye-bold", t(cx, "common.quickLook"))
                                .small()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let shown = preview_paths(both.to_vec(), usize::from(!kept));
                                    this.answered(id, shown, cx);
                                })),
                        )
                    })
                    .child(
                        IconButton::new("reveal", "folder-open-bold", reveal_label(cx))
                            .small()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                let path = path.clone();
                                call(
                                    cx,
                                    move |_| reveal_path(&path).map_err(|error| error.to_string()),
                                    move |this, result, cx| this.answered(id, result, cx),
                                );
                            })),
                    ),
            )
            .children(row_feedback(&self.rows, id.to_string().into(), cx))
    }
}

impl Modal for CompareDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t(cx, "cleanup.compareTitle"));
        let alike = self.group(cx).and_then(similarity);
        frame.width = DIALOG_LG;
        frame.description = Some(match alike {
            None => t(cx, "cleanup.compareSubtitle"),
            Some(_) => t(cx, "cleanup.similarCaution"),
        });
        frame
    }
}

impl Render for CompareDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pair = self.group(cx).and_then(|group| {
            let mut members = group.members.iter();
            let other = members.find(|member| member.node_id == self.node)?;
            Some((kept_member(group)?.clone(), other.clone()))
        });
        let Some((kept, other)) = pair else {
            return dialog_content();
        };
        let colors = tokens(cx).clone();
        let both = [PathBuf::from(&kept.path), PathBuf::from(&other.path)];
        let sides = [
            self.side(&kept, true, both.clone(), cx),
            self.side(&other, false, both, cx),
        ];
        let change = match other.allocated as i64 - kept.allocated as i64 {
            0 => bytes(0),
            change => signed(change, bytes),
        };
        let (group, node) = (self.group, self.node);
        dialog_content()
            .child(
                dialog_body()
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_stretch()
                            .gap(px(14.))
                            .children(sides),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex_row_dir(cx)
                            .items_center()
                            .justify_between()
                            .mt(px(12.))
                            .px(px(14.))
                            .py(px(10.))
                            .rounded(RADIUS_SM)
                            .bg(colors.surface)
                            .text_size(FS_META)
                            .child(
                                div()
                                    .text_color(colors.muted)
                                    .child(t(cx, "cleanup.compareSizeDelta")),
                            )
                            .child(div().font_weight(FontWeight(550.)).child(change)),
                    ),
            )
            .child(
                dialog_actions(cx)
                    .child(
                        Button::new("keep-compared", t(cx, "cleanup.keepThisCopy"))
                            .variant(ButtonVariant::Ghost)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                window.close_dialog(cx);
                                this.panel.update(cx, |panel, cx| {
                                    panel.keep_copy(group, node, cx);
                                });
                            })),
                    )
                    .child(
                        Button::new("compare-done", t(cx, "cleanup.done"))
                            .variant(ButtonVariant::Primary)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}

/// Whether look-alikes count as copies, and how alike they have to be.
struct OptionsDialog {
    panel: Entity<CleanupPanel>,
    similar: bool,
    options: SimilarMediaOptions,
}

impl OptionsDialog {
    fn apply(&self, cx: &mut Context<Self>) {
        let (similar, options) = (self.similar, self.options);
        self.panel.update(cx, |panel, cx| {
            let it = &mut panel.duplicates;
            let switched = it.similar != similar;
            if it.busy.is_some() || (!switched && it.options == options) {
                return;
            }
            it.similar = similar;
            it.options = options;
            let again = it.result.is_some() && (switched || similar);
            if switched {
                panel.save_choice(move |settings| settings.similar_media_enabled = similar, cx);
            }
            if again {
                panel.search_duplicates(cx);
            }
            cx.notify();
        });
    }

    fn switch(
        &self,
        id: &'static str,
        on: bool,
        change: fn(&mut Self, bool),
        cx: &mut Context<Self>,
    ) -> Div {
        let label = t(cx, &format!("cleanup.{id}"));
        let this = cx.weak_entity();
        let switch = Switch::new(id, label.clone(), on)
            .disabled(id != "includeSimilar" && !self.similar)
            .on_change(move |on, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    change(this, on);
                    cx.notify();
                });
            });
        dialog_row(label, switch, cx)
    }
}

impl Modal for OptionsDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t(cx, "cleanup.duplicateOptionsTitle"));
        frame.width = DIALOG_SM;
        frame
    }
}

impl Render for OptionsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (algorithm, threshold) = (cx.weak_entity(), cx.weak_entity());
        let algorithm_label = t(cx, "cleanup.similarAlgoLabel");
        let threshold_label = t(cx, "cleanup.similarThresholdLabel");
        let algorithms = Select::new(
            "algorithm",
            algorithm_label.clone(),
            self.options.algorithm,
            [
                SelectOption::new(PerceptualHashAlgorithm::DHash, "dHash"),
                SelectOption::new(PerceptualHashAlgorithm::PHash, "pHash (DCT)"),
            ],
            move |choice, _, cx| {
                let _ = algorithm.update(cx, |this, cx| {
                    this.options.algorithm = choice;
                    cx.notify();
                });
            },
        )
        .disabled(!self.similar);
        let thresholds = Select::new(
            "threshold",
            threshold_label.clone(),
            self.options.threshold_pct,
            [80, 85, 90, 95]
                .map(|share| SelectOption::new(share, percent(f64::from(share) / 100., 0))),
            move |share, _, cx| {
                let _ = threshold.update(cx, |this, cx| {
                    this.options.threshold_pct = share;
                    cx.notify();
                });
            },
        )
        .disabled(!self.similar);
        let options = self.options;
        dialog_content()
            .child(
                dialog_body()
                    .gap(px(12.))
                    .child(self.switch(
                        "includeSimilar",
                        self.similar,
                        |this, on| this.similar = on,
                        cx,
                    ))
                    .child(dialog_row(algorithm_label, algorithms, cx))
                    .child(dialog_row(threshold_label, thresholds, cx))
                    .child(self.switch(
                        "similarVideos",
                        options.include_video,
                        |this, on| this.options.include_video = on,
                        cx,
                    ))
                    .child(self.switch(
                        "similarAudio",
                        options.include_audio,
                        |this, on| this.options.include_audio = on,
                        cx,
                    )),
            )
            .child(
                dialog_actions(cx)
                    .child(
                        Button::new("options-cancel", t(cx, "common.cancel"))
                            .variant(ButtonVariant::Ghost)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("options-apply", t(cx, "cleanup.applyOptions"))
                            .variant(ButtonVariant::Primary)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.apply(cx);
                                window.close_dialog(cx);
                            })),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dustbunny_core::duplicates::SimilarScanSummary;

    fn member(node_id: NodeId, allocated: u64, kept: bool) -> DuplicateMember {
        DuplicateMember {
            node_id,
            path: format!("/x/{node_id}"),
            path_b64: String::new(),
            name: node_id.to_string(),
            allocated,
            mtime: 0,
            file_type: FileType::Image,
            dimensions: None,
            kept,
        }
    }

    fn found(members: Vec<DuplicateMember>) -> DuplicateScanResult {
        DuplicateScanResult {
            scan_id: "scan".into(),
            groups: vec![DuplicateGroupDetail {
                group_id: 7,
                match_kind: MatchKind::ExactBytes,
                members,
                reclaimable_bytes: 20,
            }],
            reclaimed_bytes: 20,
            hashed_files: 0,
            truncated: false,
            similar: SimilarScanSummary {
                enabled: false,
                truncated: false,
                canceled: false,
                scanned_images: 0,
                scanned_videos: 0,
                scanned_audios: 0,
                duration_ms: 0,
            },
            duration_ms: 0,
        }
    }

    #[test]
    fn keeping_another_copy_moves_what_can_be_freed() {
        let mut result = found(vec![member(1, 10, true), member(2, 20, false)]);
        keep(&mut result, 7, 2);
        assert!(!result.groups[0].members[0].kept);
        assert!(result.groups[0].members[1].kept);
        assert_eq!(result.reclaimed_bytes, 10);
        keep(&mut result, 7, 99);
        assert!(result.groups[0].members[1].kept);
    }

    #[test]
    fn a_new_result_never_leaves_its_kept_copy_selected() {
        let before = found(vec![
            member(1, 1, true),
            member(2, 1, false),
            member(3, 1, false),
        ]);
        let after = found(vec![member(1, 1, false), member(2, 1, true)]);
        let mut selected = HashSet::from([1, 2, 3, 50]);
        carry_selection(&mut selected, Some(&before), &after);
        assert_eq!(selected, HashSet::from([1, 50]));
        let mut selected = HashSet::from([2]);
        carry_selection(&mut selected, None, &after);
        assert!(selected.is_empty());
    }

    #[test]
    fn only_selected_extras_of_exact_copies_are_traded() {
        let mut duplicates = Duplicates::new(&Settings::default());
        let mut result = found(vec![member(1, 1, true), member(2, 1, false)]);
        duplicates.result = Some(result.clone());
        assert!(duplicates.exact_targets(&HashSet::from([1])).is_empty());
        let targets = duplicates.exact_targets(&HashSet::from([1, 2]));
        assert_eq!(targets[0].0.node_id, 1);
        assert_eq!(targets[0].1.len(), 1);
        result.groups[0].match_kind = MatchKind::SimilarImage { similarity_pct: 95 };
        duplicates.result = Some(result);
        assert!(duplicates.exact_targets(&HashSet::from([2])).is_empty());
    }
}
