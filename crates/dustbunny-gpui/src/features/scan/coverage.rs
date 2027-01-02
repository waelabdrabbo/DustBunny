//! The Coverage tab: how much of the place a scan could read, what it could
//! not, and what else takes up the volume.

use super::results::open_privacy;
use crate::components::{
    Button, ButtonVariant, Collapse, ConfirmRequest, DIALOG_SM, DialogFrame, DisclosureChevron,
    Feedback, FeedbackPlace, FeedbackTone, FormField, Hint, Hinted as _, IconButton, Message,
    Modal, Notice, NoticeTone, NoticeVariant, SectionHeading, Select, SelectOption, Stat,
    StatLayout, confirm, control, dialog_actions, dialog_body, dialog_content, icon,
    inline_feedback, open_modal, row_feedback, stat_list,
};
use crate::format::{bytes, count, date_of, duration, ltr, percent};
use crate::i18n::{t, t_with};
use crate::page::content_width;
use crate::services::ApiResult;
use crate::services::volumes::{snapshot_delete, snapshots_list, snapshots_thin};
use crate::store::{Loaded, call, failed, load, store};
use crate::theme::{FONT_MONO, FS_BODY, FS_META, FS_MICRO, FS_SECTION, RADIUS_MD, tokens};
use dustbunny_core::coverage::{
    Confidence, CoverageIssue, CoverageReport, HiddenKind, IssueKind, LocalSnapshotInfo,
    VolumeSpaceDetails,
};
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Div, Entity, EventEmitter, FontWeight, Hsla,
    IntoElement, ParentElement as _, PathBuilder, Pixels, Render, Role, ScrollHandle, SharedString,
    Window, canvas, div, point, prelude::*, px,
};
use gpui_base::{LogicalStyledExt as _, ScrollBounce};
use gpui_component::WindowExt as _;
use gpui_component::scroll::ScrollableElement as _;
use std::collections::HashMap;
use std::rc::Rc;

const SHOWN_ISSUES: usize = 50;
const GB: u64 = 1_000_000_000;
const NARROW: f32 = 780.;
const GAUGE: f32 = 104.;

const KINDS: [(IssueKind, &str, &str); 7] = [
    (
        IssueKind::PermissionDenied,
        "permission_denied",
        "lock-bold",
    ),
    (IssueKind::IoError, "io_error", "warning-bold"),
    (IssueKind::MountSkipped, "mount_skipped", "hard-drive-bold"),
    (IssueKind::Placeholder, "placeholder", "cloud-bold"),
    (IssueKind::SpecialFile, "special_file", "file-dashed-bold"),
    (IssueKind::Excluded, "excluded", "prohibit-bold"),
    (IssueKind::Other, "other", "warning-bold"),
];

/// Snapshots were removed, so the figures measured before are out of date.
pub struct CoverageChanged;

/// The refused folders are to be read with administrator rights.
pub struct RescanAsAdministrator;

impl EventEmitter<CoverageChanged> for CoveragePanel {}
impl EventEmitter<RescanAsAdministrator> for CoveragePanel {}

pub struct CoveragePanel {
    report: Rc<CoverageReport>,
    remote: bool,
    elevates: bool,
    snapshots_open: bool,
    snapshots: Loaded<VolumeSpaceDetails>,
    deleting: Option<String>,
    changed: bool,
    feedback: Entity<Feedback>,
    rows: Entity<Feedback>,
    scroll: ScrollHandle,
}

struct Group<'a> {
    kind: &'static str,
    glyph: &'static str,
    rows: Vec<&'a CoverageIssue>,
    total: usize,
    /// The message most rows repeat, which the rows then leave out.
    common: Option<&'a str>,
}

fn groups(issues: &[CoverageIssue]) -> Vec<Group<'_>> {
    let groups = KINDS.iter().filter_map(|(kind, name, glyph)| {
        let all: Vec<_> = issues.iter().filter(|issue| issue.kind == *kind).collect();
        let mut tally: HashMap<&str, usize> = HashMap::new();
        let mut common: Option<(&str, usize)> = None;
        for issue in &all {
            if let Some(message) = issue.message.as_deref().filter(|it| !it.is_empty()) {
                let seen = tally.entry(message).or_default();
                *seen += 1;
                if *seen > common.map_or(1, |(_, most)| most) {
                    common = Some((message, *seen));
                }
            }
        }
        (!all.is_empty()).then(|| Group {
            kind: name,
            glyph,
            total: all.len(),
            rows: all.into_iter().take(SHOWN_ISSUES).collect(),
            common: common.map(|(message, _)| message),
        })
    });
    groups.collect()
}

fn hidden_key(kind: HiddenKind) -> &'static str {
    match kind {
        HiddenKind::SystemVolume => "coverage.hiddenSystemVolume",
        HiddenKind::LocalSnapshots => "coverage.hiddenLocalSnapshots",
        HiddenKind::Purgeable => "coverage.hiddenPurgeable",
        HiddenKind::SystemReserve => "coverage.hiddenSystemReserve",
        HiddenKind::Unreadable => "coverage.hiddenUnreadable",
    }
}

fn hidden_tone(kind: HiddenKind, cx: &App) -> Hsla {
    let colors = tokens(cx);
    match kind {
        HiddenKind::SystemVolume => colors.info,
        HiddenKind::LocalSnapshots => colors.accent,
        HiddenKind::Purgeable => colors.positive,
        HiddenKind::SystemReserve => colors.warning_mark,
        HiddenKind::Unreadable => colors.negative,
    }
}

fn card(cx: &App) -> Div {
    let colors = tokens(cx);
    div()
        .flex()
        .flex_col()
        .rounded(RADIUS_MD)
        .bg(colors.surface)
        .shadow(colors.shadow_card.clone())
        .px(px(20.))
        .py(px(16.))
}

fn copy(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .max_w(px(480.))
        .text_size(FS_BODY)
        .text_color(tokens(cx).muted)
        .child(text.into())
}

fn info(id: &'static str, label: SharedString, hint: SharedString) -> impl IntoElement {
    div()
        .id(id)
        .flex_none()
        .child(
            IconButton::new("info", "info-bold", label)
                .small()
                .tooltip(false),
        )
        .hinted(Hint::sentence(hint), None)
}

/// The share of the scope that could be read, as a ring.
fn gauge(report: &CoverageReport, cx: &App) -> impl IntoElement + use<> {
    let colors = tokens(cx).clone();
    let tone = match report.confidence {
        Confidence::Medium => colors.warning_mark,
        Confidence::Low => colors.negative,
        _ => colors.positive,
    };
    let share = report.scope_completeness.clamp(0.02, 1.) as f32;
    let track = colors.text.alpha(0.12);
    let label = percent(report.scope_completeness, 1);
    let name = t(cx, "coverage.scopeCompleteness");
    let ring = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, _| {
            for (part, color) in [(1., track), (share, tone)] {
                let steps = (part * 96.).ceil() as usize;
                let mut path = PathBuilder::stroke(px(5.));
                for step in 0..=steps {
                    let turn = part * step as f32 / steps as f32 * std::f32::consts::TAU;
                    let at = bounds.center() + point(px(46. * turn.sin()), px(-46. * turn.cos()));
                    if step == 0 {
                        path.move_to(at);
                    } else {
                        path.line_to(at);
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    );
    div()
        .id("coverage-gauge")
        .role(Role::Image)
        .aria_label(format!("{name} {label}"))
        .relative()
        .flex_none()
        .size(px(GAUGE))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(2.))
        .child(ring.absolute().inset_0().size_full())
        .child(
            div()
                .text_size(FS_SECTION)
                .font_weight(FontWeight::SEMIBOLD)
                .child(label),
        )
        .child(
            div()
                .max_w(px(68.))
                .text_center()
                .text_size(px(10.))
                .line_height(px(12.))
                .text_color(colors.muted)
                .child(name),
        )
}

struct Advice {
    text: SharedString,
    hint: SharedString,
    glyph: &'static str,
    action: Option<AdviceAction>,
}

#[derive(Clone, Copy, PartialEq)]
enum AdviceAction {
    OpenSettings,
    Elevate,
}

impl CoveragePanel {
    /// `elevates` offers a rescan with administrator rights for what was refused.
    pub fn new(
        report: Rc<CoverageReport>,
        remote: bool,
        elevates: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            report,
            remote,
            elevates,
            snapshots_open: false,
            snapshots: Loaded::default(),
            deleting: None,
            changed: false,
            feedback: cx.new(|_| Feedback::default()),
            rows: cx.new(|_| Feedback::default()),
            scroll: ScrollHandle::new(),
        }
    }

    pub fn set_report(&mut self, report: Rc<CoverageReport>, cx: &mut Context<Self>) {
        self.report = report;
        cx.notify();
    }

    fn mount(&self) -> Option<String> {
        let volume = self.report.volumes.first().map(|volume| &volume.mount);
        let mut roots = self.report.scope.roots.iter();
        volume
            .or_else(|| {
                roots
                    .find(|root| root.is_volume_root)
                    .map(|root| &root.display_path)
            })
            .cloned()
    }

    fn space(&self) -> &VolumeSpaceDetails {
        self.snapshots.data.as_deref().unwrap_or(&self.report.space)
    }

    fn advice(&self, cx: &App) -> Vec<Advice> {
        let advice = |key: &str, glyph| Advice {
            text: t(cx, &format!("coverage.{key}Short")),
            hint: t(cx, &format!("coverage.{key}")),
            glyph,
            action: None,
        };
        let counts = &self.report.counts;
        let mut list = Vec::new();
        if counts.dirs_denied > 0 && cfg!(target_os = "macos") && !self.remote {
            match store(cx).read(cx).full_disk_access() {
                Some(true) => list.push(advice("adviceFdaGranted", "lock-bold")),
                _ => list.push(Advice {
                    action: Some(AdviceAction::OpenSettings),
                    ..advice("adviceFda", "shield-warning-bold")
                }),
            }
        } else if counts.dirs_denied > 0 || counts.errors > 0 {
            list.push(Advice {
                action: (self.elevates && counts.dirs_denied > 0).then_some(AdviceAction::Elevate),
                ..advice("advicePermissions", "lock-bold")
            });
        }
        if counts.skipped_mounts > 0 {
            list.push(advice("adviceMounts", "hard-drive-bold"));
        }
        if self.report.canceled {
            list.push(advice("adviceCanceled", "warning-bold"));
        }
        list
    }

    fn advice_list(&self, advice: Vec<Advice>, cx: &Context<Self>) -> Div {
        let colors = tokens(cx).clone();
        let list = div().flex().flex_col().gap(px(8.));
        list.children(advice.into_iter().enumerate().map(|(index, item)| {
            let feedback = self.feedback.clone();
            div()
                .id(("advice", index))
                .flex_row_dir(cx)
                .items_center()
                .gap(px(8.))
                .text_size(FS_META)
                .child(icon(item.glyph, px(15.), colors.muted))
                .child(div().flex_1().min_w_0().child(item.text.clone()))
                .when(item.action == Some(AdviceAction::OpenSettings), |this| {
                    this.child(
                        Button::new("open-access", t(cx, "access.openSettings"))
                            .small()
                            .on_click(move |_, _, cx| open_privacy(&feedback, cx)),
                    )
                })
                .when(item.action == Some(AdviceAction::Elevate), |this| {
                    this.child(
                        Button::new("rescan-elevated", t(cx, "scan.rescanPrivileged"))
                            .small()
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(RescanAsAdministrator))),
                    )
                })
                .child(info("advice-info", item.text, item.hint))
        }))
    }

    fn top(&self, cx: &App) -> Div {
        let report = &self.report;
        let used = report.volume_used_bytes;
        let at_root = report.scope.roots.iter().any(|root| root.is_volume_root);
        let stat = |key: &str, value: String| Stat {
            label: t(cx, key),
            value: value.into(),
            ..Stat::default()
        };
        let mut figures = vec![stat("coverage.bytes", bytes(report.bytes.allocated))];
        if used > 0 {
            figures.push(stat("coverage.volumeUsed", bytes(used)));
        } else if self.remote || at_root {
            figures.push(Stat {
                label: t(cx, "coverage.volumeUsed"),
                value: t(cx, "coverage.notRecorded"),
                muted: true,
                ..Stat::default()
            });
        }
        figures.push(stat("coverage.duration", duration(report.duration_ms)));
        figures.push(stat("coverage.issues", count(report.issue_count)));
        card(cx)
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(28.))
            .child(gauge(report, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(stat_list(figures, StatLayout::Figures, cx)),
            )
    }

    fn issues(&self, narrow: bool, cx: &Context<Self>) -> Option<AnyElement> {
        let advice = self.advice(cx);
        let report = &self.report;
        let colors = tokens(cx).clone();
        if report.issues.is_empty() {
            return (!advice.is_empty()).then(|| {
                card(cx)
                    .flex_none()
                    .child(SectionHeading::new(t(cx, "coverage.advice")).compact())
                    .child(self.advice_list(advice, cx))
                    .into_any_element()
            });
        }
        let groups = groups(&report.issues);
        let shown: usize = groups.iter().map(|group| group.rows.len()).sum();
        let showing = t_with(
            cx,
            "coverage.showingIssues",
            &[
                ("shown", &count(shown as u64)),
                ("total", &count(report.issue_count)),
            ],
        );
        let list = groups.into_iter().map(|group| {
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(6.))
                        .text_size(FS_META)
                        .font_weight(FontWeight::MEDIUM)
                        .child(icon(group.glyph, px(14.), colors.muted))
                        .child(t(cx, &format!("coverage.issueKind.{}", group.kind)))
                        .child(
                            div()
                                .text_color(colors.muted)
                                .child(count(group.total as u64)),
                        ),
                )
                .children(group.rows.into_iter().enumerate().map(|(index, issue)| {
                    let message = issue
                        .message
                        .as_deref()
                        .filter(|message| !message.is_empty() && Some(*message) != group.common);
                    div()
                        .id((group.kind, index))
                        .flex()
                        .flex_col()
                        .ps(px(20.), cx)
                        .py(px(3.))
                        .text_size(FS_MICRO)
                        .child(
                            div()
                                .id("path")
                                .truncate()
                                .text_color(colors.text_soft)
                                .child(ltr(&issue.display_path))
                                .hinted(Hint::label(issue.display_path.clone()), None),
                        )
                        .children(message.map(|message| {
                            div().text_color(colors.muted).child(message.to_owned())
                        }))
                }))
        });
        Some(
            card(cx)
                .map(|this| {
                    if narrow {
                        this.flex_none()
                    } else {
                        this.flex_1().min_h_0()
                    }
                })
                .child(
                    SectionHeading::new(t(cx, "coverage.issues"))
                        .compact()
                        .count(showing),
                )
                .child({
                    let groups = div()
                        .id("issue-groups")
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .children(list);
                    if narrow {
                        groups.into_any_element()
                    } else {
                        groups
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .into_any_element()
                    }
                })
                .when(!advice.is_empty(), |this| {
                    this.child(
                        div()
                            .flex_none()
                            .pt(px(12.))
                            .child(self.advice_list(advice, cx)),
                    )
                })
                .into_any_element(),
        )
    }

    fn shows_snapshots(&self) -> bool {
        let at_root = self.report.scope.roots.iter().any(|it| it.is_volume_root);
        self.mount().is_some()
            && (!self.space().snapshots.is_empty()
                || (!self.remote && cfg!(target_os = "macos") && at_root))
    }

    fn hidden(&self, narrow: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rows = &self.report.hidden;
        if rows.is_empty() && !self.shows_snapshots() {
            return None;
        }
        let colors = tokens(cx).clone();
        let total: u64 = rows.iter().map(|row| row.bytes).sum();
        let head = div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .justify_between()
            .mb(px(4.))
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(4.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t(cx, "coverage.hiddenTitle"))
                    .child(info(
                        "about-hidden",
                        t(cx, "coverage.aboutHidden"),
                        t(cx, "coverage.hiddenHint"),
                    )),
            )
            .child(
                div()
                    .text_size(FS_META)
                    .text_color(colors.muted)
                    .child(bytes(total)),
            );
        let bar = div()
            .flex_none()
            .flex_row_dir(cx)
            .h(px(10.))
            .mb(px(12.))
            .rounded_full()
            .overflow_hidden()
            .bg(colors.surface_sunken)
            .children(rows.iter().map(|row| {
                div()
                    .h_full()
                    .flex_basis(px(0.))
                    .flex_grow(row.bytes as f32)
                    .bg(hidden_tone(row.kind, cx))
            }));
        let legend = rows.iter().map(|row| {
            let key = hidden_key(row.kind);
            let label = match row.kind {
                HiddenKind::SystemVolume => t_with(cx, key, &[("name", &row.name)]),
                _ => t(cx, key),
            };
            div()
                .flex_row_dir(cx)
                .items_start()
                .gap(px(8.))
                .py(px(10.))
                .child(
                    div()
                        .flex_none()
                        .mt(px(5.))
                        .size(px(9.))
                        .rounded_full()
                        .bg(hidden_tone(row.kind, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(label)
                        .child(
                            div()
                                .text_size(FS_MICRO)
                                .text_color(colors.muted)
                                .child(t(cx, &format!("{key}Hint"))),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(colors.muted)
                        .child(bytes(row.bytes)),
                )
        });
        let legend: Vec<_> = legend.collect();
        Some(
            card(cx)
                .min_h_0()
                .when(narrow, Styled::flex_none)
                .child(head)
                .when(!rows.is_empty(), |this| this.child(bar))
                .child({
                    let hidden = div()
                        .id("hidden-scroll")
                        .flex()
                        .flex_col()
                        .text_size(FS_BODY)
                        .children(legend)
                        .when(self.shows_snapshots(), |this| {
                            this.child(self.snapshot_section(cx))
                        });
                    if narrow {
                        hidden.into_any_element()
                    } else {
                        hidden
                            .flex_auto()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .into_any_element()
                    }
                })
                .into_any_element(),
        )
    }

    fn toggle_snapshots(&mut self, cx: &mut Context<Self>) {
        self.snapshots_open = !self.snapshots_open;
        cx.notify();
        if self.snapshots_open
            && !self.remote
            && self.snapshots.is_waiting()
            && self.report.space.snapshots.is_empty()
            && let Some(mount) = self.mount()
        {
            load(
                self,
                |this| &mut this.snapshots,
                cx,
                move |_| snapshots_list(mount),
            );
        }
    }

    fn snapshot_section(&self, cx: &mut Context<Self>) -> Div {
        let open = self.snapshots_open;
        let space = self.space();
        let muted = tokens(cx).muted;
        let slot = Some("coverage-snapshots".into());
        let message = inline_feedback(&self.feedback, slot, FeedbackPlace::Section, cx);
        let rows = &space.snapshots;
        let list = if self.snapshots.error.is_some() {
            crate::components::form_error(t(cx, "coverage.snapshotsListError"), cx)
                .into_any_element()
        } else if self.snapshots.is_loading() {
            crate::components::InlineLoading::new(t(cx, "common.loading"))
                .row()
                .into_any_element()
        } else if rows.is_empty() {
            copy(t(cx, "coverage.snapshotsEmpty"), cx).into_any_element()
        } else {
            let rows: Vec<_> = rows.iter().map(|row| self.snapshot(row, cx)).collect();
            div().flex().flex_col().children(rows).into_any_element()
        };
        let mounted = self.mount();
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .pt(px(12.))
            .child(copy(t(cx, "coverage.snapshotsHint"), cx))
            .children(message)
            .child(list)
            .when(cfg!(target_os = "macos") && !self.remote, |this| {
                this.child(
                    div().flex_row_dir(cx).child(
                        Button::new("thin", t(cx, "coverage.thinSnapshots"))
                            .variant(ButtonVariant::Subtle)
                            .small()
                            .on_click(cx.listener(move |_, _, window, cx| {
                                let Some(mount) = mounted.clone() else {
                                    return;
                                };
                                let panel = cx.entity();
                                let dialog = cx.new(|_| ThinDialog {
                                    panel,
                                    mount,
                                    size: 2 * GB,
                                    running: false,
                                });
                                open_modal(dialog, window, cx);
                            })),
                    ),
                )
            })
            .when(self.changed, |this| {
                this.child(copy(t(cx, "coverage.snapshotsRescanNote"), cx))
            });
        div()
            .flex_none()
            .mt(px(16.))
            .pt(px(12.))
            .child(
                div().flex_row_dir(cx).child(
                    control("snapshots", None, cx)
                        .accessibility_label(t(cx, "coverage.snapshotsTitle"))
                        .aria_expanded(open)
                        .flex_row_dir(cx)
                        .gap(px(8.))
                        .py(px(4.))
                        .text_size(FS_BODY)
                        .font_weight(FontWeight::MEDIUM)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_snapshots(cx)))
                        .child(DisclosureChevron::new(open).leading())
                        .child(t(cx, "coverage.snapshotsTitle"))
                        .children(space.snapshots_bytes.map(|size| {
                            div()
                                .text_size(FS_META)
                                .font_weight(FontWeight::NORMAL)
                                .text_color(muted)
                                .child(bytes(size))
                        })),
                ),
            )
            .child(Collapse::new("snapshots-body", open, body))
    }

    fn snapshot(&self, snapshot: &LocalSnapshotInfo, cx: &mut Context<Self>) -> Div {
        let colors = tokens(cx).clone();
        let id = snapshot.id.clone();
        let name = if snapshot.name.is_empty() {
            &snapshot.id
        } else {
            &snapshot.name
        };
        let created = match &snapshot.created_at {
            Some(created) => date_of(created, cx).into(),
            None => t(cx, "coverage.snapshotUnknownDate"),
        };
        let size = match snapshot.bytes {
            Some(size) => bytes(size).into(),
            None => t(cx, "coverage.snapshotSizeUnknown"),
        };
        let state = t(
            cx,
            if snapshot.deletable {
                "coverage.snapshotDeletable"
            } else {
                "coverage.snapshotKept"
            },
        );
        let row = snapshot.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .py(px(10.))
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(FS_META)
                                    .child(ltr(name)),
                            )
                            .child(
                                div()
                                    .text_size(FS_MICRO)
                                    .text_color(colors.muted)
                                    .child(format!("{created} · {size} · {state}")),
                            ),
                    )
                    .when(snapshot.deletable && !self.remote, |this| {
                        this.child(
                            Button::new(
                                SharedString::from(format!("delete-{id}")),
                                t(cx, "coverage.snapshotDelete"),
                            )
                            .variant(ButtonVariant::DangerGhost)
                            .small()
                            .loading(self.deleting.as_ref() == Some(&id))
                            .disabled(self.deleting.is_some())
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.delete(row.clone(), window, cx);
                                },
                            )),
                        )
                    }),
            )
            .children(row_feedback(&self.rows, snapshot.id.clone().into(), cx))
    }

    fn delete(&mut self, snapshot: LocalSnapshotInfo, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mount) = self.mount().filter(|_| self.deleting.is_none()) else {
            return;
        };
        let name = &snapshot.name;
        let agreed = confirm(
            ConfirmRequest {
                title: t(cx, "coverage.snapshotDeleteTitle"),
                message: t_with(cx, "coverage.snapshotDeleteBody", &[("name", name)]),
                ok_label: t(cx, "coverage.snapshotDeleteConfirm"),
                danger: true,
            },
            window,
            cx,
        );
        cx.spawn(async move |this, cx| {
            if !agreed.await {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                this.deleting = Some(snapshot.id.clone());
                cx.notify();
                let id = snapshot.id.clone();
                call(
                    cx,
                    move |_| snapshot_delete(mount, id),
                    move |this, result, cx| {
                        this.deleting = None;
                        if let Err(error) = this.apply(result, cx) {
                            let title = t(cx, "coverage.snapshotDeleteError");
                            let slot = Some(snapshot.id.into());
                            let message = failed(title, error);
                            this.rows
                                .update(cx, |rows, cx| rows.notify(slot, message, cx));
                        }
                    },
                );
            });
        })
        .detach();
    }

    fn apply(
        &mut self,
        space: ApiResult<VolumeSpaceDetails>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        cx.notify();
        let space = space.map_err(|error| error.message)?;
        self.snapshots.reset();
        self.snapshots.data = Some(Rc::new(space));
        self.changed = true;
        cx.emit(CoverageChanged);
        Ok(())
    }

    fn counts(&self, cx: &App) -> AnyElement {
        let counts = &self.report.counts;
        let rows = [
            ("dirsVisited", counts.dirs_visited),
            ("files", counts.files),
            ("denied", counts.dirs_denied),
            ("errors", counts.errors),
            ("symlinks", counts.symlinks),
            ("hardlinks", counts.hardlinks),
            ("placeholders", counts.placeholders),
            ("excluded", counts.excluded_entries),
            ("mounts", counts.skipped_mounts),
            ("mountAliases", counts.mount_aliases),
        ]
        .map(|(key, value)| Stat {
            label: t(cx, &format!("coverage.{key}")),
            value: count(value).into(),
            ..Stat::default()
        });
        let volumes: Vec<_> = self
            .report
            .volumes
            .iter()
            .map(|volume| {
                let name = if volume.name.is_empty() {
                    &volume.mount
                } else {
                    &volume.name
                };
                let (used, total) = (bytes(volume.used_bytes), bytes(volume.total_bytes));
                format!("{name} · {used} / {total}")
            })
            .collect();
        let volumes = match volumes.is_empty() {
            true => "—".to_owned(),
            false => volumes.join(" · "),
        };
        let colors = tokens(cx);
        card(cx)
            .flex_none()
            .child(SectionHeading::new(t(cx, "coverage.counts")).compact())
            .child(stat_list(rows, StatLayout::Rows, cx))
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(8.))
                    .mt(px(12.))
                    .text_size(FS_META)
                    .text_color(colors.muted)
                    .child(icon("hard-drive-bold", px(14.), colors.muted))
                    .child(div().min_w_0().child(volumes)),
            )
            .when(self.report.issues.is_empty(), |this| {
                this.child(
                    div()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(6.))
                        .mt(px(24.))
                        .text_size(FS_BODY)
                        .text_color(colors.positive)
                        .child(icon("check-circle-bold", px(15.), colors.positive))
                        .child(t(cx, "coverage.noIssues")),
                )
            })
            .into_any_element()
    }
}

impl Render for CoveragePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = f32::from(content_width(cx)) < NARROW;
        let issues = self.issues(narrow, cx);
        let hidden = self.hidden(narrow, cx);
        let counts = self.counts(cx);
        let column = |share: f32, children: Vec<AnyElement>| {
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .min_h_0()
                .children(children)
                .map(|this| {
                    if narrow {
                        this.flex_none().w_full()
                    } else {
                        this.h_full().flex_basis(px(0.)).flex_grow(share).min_w_0()
                    }
                })
        };
        let columns = match (issues, hidden) {
            (None, None) => vec![column(1., vec![counts])],
            (Some(issues), Some(hidden)) => {
                vec![column(1.15, vec![issues]), column(1., vec![hidden, counts])]
            }
            (Some(one), None) | (None, Some(one)) => {
                vec![column(1.15, vec![one]), column(1., vec![counts])]
            }
        };
        let feedback = inline_feedback(&self.feedback, None, FeedbackPlace::Section, cx);
        let panel = div()
            .id("coverage-panel")
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(16.))
            .when(narrow, |this| {
                this.overflow_y_scroll().track_scroll(&self.scroll)
            })
            .child(self.top(cx))
            .children(feedback)
            .when(self.remote, |this| {
                this.child(
                    Notice::new(NoticeVariant::Note, NoticeTone::default())
                        .body(Some(t(cx, "coverage.remoteNote"))),
                )
            })
            .child(
                div()
                    .gap(px(16.))
                    .map(|this| {
                        if narrow {
                            this.flex().flex_col().flex_none()
                        } else {
                            this.flex_1().min_h_0().flex_row_dir(cx)
                        }
                    })
                    .children(columns),
            );
        if narrow {
            div()
                .relative()
                .size_full()
                .child(ScrollBounce::new("bounce", &self.scroll, panel))
                .vertical_scrollbar(&self.scroll)
                .into_any_element()
        } else {
            panel.into_any_element()
        }
    }
}

/// Asks how much room macOS should make by dropping old snapshots.
struct ThinDialog {
    panel: Entity<CoveragePanel>,
    mount: String,
    size: u64,
    running: bool,
}

impl ThinDialog {
    fn run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.running = true;
        cx.notify();
        let (mount, size, window) = (self.mount.clone(), self.size, window.window_handle());
        call(
            cx,
            move |_| snapshots_thin(mount, size),
            move |this, result, cx| {
                this.running = false;
                cx.notify();
                let panel = this.panel.clone();
                panel.update(cx, |panel, cx| {
                    let message = match panel.apply(result, cx) {
                        Ok(()) => {
                            let size = bytes(size);
                            let title = t_with(cx, "coverage.snapshotsThinned", &[("size", &size)]);
                            Message::new(FeedbackTone::Success).title(title)
                        }
                        Err(error) => failed(t(cx, "coverage.snapshotsThinError"), error),
                    };
                    let slot = Some("coverage-snapshots".into());
                    panel
                        .feedback
                        .update(cx, |feedback, cx| feedback.notify(slot, message, cx));
                });
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| window.close_dialog(cx));
                });
            },
        );
    }
}

impl Modal for ThinDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t(cx, "coverage.thinSnapshots"));
        frame.description = Some(t(cx, "coverage.thinSnapshotsBody"));
        frame.width = DIALOG_SM;
        frame.busy = self.running;
        frame
    }
}

impl Render for ThinDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sizes = [1, 2, 5, 10].map(|size: u64| {
            let label = t_with(cx, "coverage.thinSize", &[("size", &size.to_string())]);
            SelectOption::new(size * GB, label)
        });
        let this = cx.entity();
        let label = t(cx, "coverage.thinSnapshotsSize");
        let select = Select::new(
            "thin-size",
            label.clone(),
            self.size,
            sizes,
            move |size, _, cx| {
                this.update(cx, |this, cx| {
                    this.size = size;
                    cx.notify();
                });
            },
        )
        .disabled(self.running);
        dialog_content()
            .child(
                dialog_body()
                    .gap(px(12.))
                    .child(FormField::new(label).child(select))
                    .child(copy(t(cx, "coverage.thinSnapshotsHint"), cx)),
            )
            .child(
                dialog_actions(cx)
                    .child(
                        Button::new("thin-cancel", t(cx, "common.cancel"))
                            .variant(ButtonVariant::Ghost)
                            .disabled(self.running)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("thin-run", t(cx, "coverage.thinSnapshotsConfirm"))
                            .variant(ButtonVariant::Danger)
                            .loading(self.running)
                            .on_click(cx.listener(|this, _, window, cx| this.run(window, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issues_group_by_kind_and_leave_out_the_message_they_share() {
        let issue = |kind, message: &str| CoverageIssue {
            path_b64: String::new(),
            display_path: "/a".into(),
            kind,
            message: Some(message.into()),
        };
        let issues = [
            issue(IssueKind::IoError, "bad sector"),
            issue(IssueKind::PermissionDenied, "denied"),
            issue(IssueKind::PermissionDenied, "denied"),
            issue(IssueKind::PermissionDenied, "locked"),
        ];
        let groups = groups(&issues);
        assert_eq!(groups.len(), 2);
        assert_eq!((groups[0].kind, groups[0].total), ("permission_denied", 3));
        assert_eq!(groups[0].common, Some("denied"));
        assert_eq!(groups[1].common, None);
    }
}
