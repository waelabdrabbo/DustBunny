//! Moving rows to another drive or into an archive.

use super::actions::Rows;
use super::explorer::{Explorer, ExplorerEvent};
use crate::components::{
    Button, ButtonVariant, Checkbox, CleanupSummary, DIALOG_MD, DialogFrame, Modal, Notice,
    NoticeTone, NoticeVariant, PILL, ResultTone, ReviewItem, Segment, SegmentedControl, control,
    dialog_actions, dialog_body, dialog_content, form_error, open_modal, progress_bar,
    reveal_label, review_row,
};
use crate::features::cleanup::removal::show_result;
use crate::format::{bytes, count, ltr};
use crate::i18n::{t, t_count, t_with};
use crate::services::open::reveal_path;
use crate::services::reclaim::{reclaim_archive, reclaim_cancel, reclaim_offload};
use crate::services::{ApiResult, Event};
use crate::store::{call, failed, pick, pick_new, remove, store};
use crate::theme::{FS_META, FS_MICRO, RADIUS_SM, tokens};
use dustbunny_core::paths::strip_verbatim;
use dustbunny_core::reclaim::{ArchiveFormat, ReclaimProgress, ReclaimResult};
use dustbunny_core::settings::DeleteMode;
use dustbunny_core::volumes::VolumeInfo;
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, IntoElement, ParentElement as _,
    Render, Role, SharedString, Subscription, WeakEntity, Window, div, prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The rows the dialog names; the rest are counted.
const SHOWN: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReclaimMode {
    Offload,
    Archive,
}

struct ReclaimDialog {
    mode: ReclaimMode,
    scan: String,
    rows: Rows,
    folder: Option<String>,
    archive: Option<String>,
    format: ArchiveFormat,
    trash_originals: bool,
    running: bool,
    canceling: bool,
    progress: Option<ReclaimProgress>,
    error: Option<SharedString>,
    explorer: WeakEntity<Explorer>,
    window: AnyWindowHandle,
    _events: Subscription,
}

pub fn open_reclaim(
    mode: ReclaimMode,
    scan: String,
    rows: Rows,
    explorer: WeakEntity<Explorer>,
    window: &mut Window,
    cx: &mut App,
) {
    let handle = window.window_handle();
    let dialog = cx.new(|cx| ReclaimDialog {
        mode,
        scan,
        rows,
        folder: None,
        archive: None,
        format: ArchiveFormat::TarZst,
        trash_originals: true,
        running: false,
        canceling: false,
        progress: None,
        error: None,
        explorer,
        window: handle,
        _events: cx.subscribe(&store(cx), |this: &mut ReclaimDialog, _, event, cx| {
            if let Event::ReclaimProgress(progress) = event
                && this.running
                && this
                    .progress
                    .as_ref()
                    .is_none_or(|known| known.op_id == progress.op_id)
            {
                this.progress = Some(progress.clone());
                cx.notify();
            }
        }),
    });
    open_modal(dialog, window, cx);
}

/// The most specific mounted volume a folder is on.
fn volume_of<'a>(folder: &str, volumes: &'a [VolumeInfo]) -> Option<&'a VolumeInfo> {
    let folder = strip_verbatim(Path::new(folder));
    volumes
        .iter()
        .filter(|volume| folder.starts_with(strip_verbatim(Path::new(&volume.mount))))
        .max_by_key(|volume| volume.mount.len())
}

/// Room for the copy and what the destination's own records need.
fn needed(total: u64) -> u64 {
    total.saturating_add(total.div_ceil(20))
}

fn extension(format: ArchiveFormat) -> &'static str {
    match format {
        ArchiveFormat::TarZst => ".tar.zst",
        ArchiveFormat::Zip => ".zip",
    }
}

fn with_extension(path: &str, format: ArchiveFormat) -> String {
    let lower = path.to_ascii_lowercase();
    let known = [".tar.zst", ".zip"]
        .into_iter()
        .find(|known| lower.ends_with(known));
    let stem = &path[..path.len() - known.map_or(0, str::len)];
    format!("{stem}{}", extension(format))
}

fn share(progress: &ReclaimProgress) -> f32 {
    let of = |done: u64, total: u64| (total > 0).then(|| (done as f64 / total as f64) as f32);
    of(progress.bytes_done, progress.bytes_total)
        .or_else(|| of(progress.files_done, progress.files_total))
        .unwrap_or_default()
        .min(1.)
}

impl ReclaimDialog {
    fn total(&self) -> u64 {
        let own = |allocated: u64, size: u64| if allocated > 0 { allocated } else { size };
        self.rows
            .iter()
            .map(|row| own(row.allocated, row.size))
            .sum()
    }

    fn short_of(&self, cx: &App) -> Option<u64> {
        let volumes = store(cx).read(cx).shared.volumes.data.clone()?;
        let volume = volume_of(self.folder.as_deref()?, &volumes)?;
        (volume.available_bytes < needed(self.total())).then_some(volume.available_bytes)
    }

    fn can_submit(&self, cx: &App) -> bool {
        !self.running
            && match self.mode {
                ReclaimMode::Offload => self.folder.is_some() && self.short_of(cx).is_none(),
                ReclaimMode::Archive => self.archive.is_some(),
            }
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let mode = self.mode;
        let folder = (mode == ReclaimMode::Offload)
            .then(|| pick(t(cx, "reclaim.chooseOffloadFolder"), true, cx));
        let name = match self.rows.as_slice() {
            [only] => only.name.clone(),
            rows => format!("dustbunny-archive-{}", rows.len()),
        };
        let file = (mode == ReclaimMode::Archive)
            .then(|| pick_new(&format!("{name}{}", extension(self.format)), cx));
        cx.spawn(async move |this, cx| {
            let picked = match (folder, file) {
                (Some(folder), _) => folder.await,
                (_, Some(file)) => file.await,
                _ => Ok(None),
            };
            let _ = this.update(cx, |this, cx| {
                match picked {
                    Ok(Some(path)) => {
                        this.set_destination(path.display().to_string());
                    }
                    Ok(None) => {}
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_destination(&mut self, path: String) {
        self.error = None;
        match self.mode {
            ReclaimMode::Offload => self.folder = Some(path),
            ReclaimMode::Archive => self.archive = Some(path),
        }
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        if !self.can_submit(cx) {
            return;
        }
        self.running = true;
        self.error = None;
        self.progress = None;
        cx.notify();
        let (scan, mode, format) = (self.scan.clone(), self.mode, self.format);
        let ids: Vec<_> = self.rows.iter().map(|row| row.id).collect();
        let trash = self.trash_originals;
        let destination = match mode {
            ReclaimMode::Offload => self.folder.clone(),
            ReclaimMode::Archive => self.archive.clone(),
        }
        .unwrap_or_default();
        let this = cx.entity();
        remove(
            cx,
            move |app| match mode {
                ReclaimMode::Offload => reclaim_offload(app, scan, ids, destination, trash),
                ReclaimMode::Archive => reclaim_archive(app, scan, ids, destination, format, trash),
            },
            move |dialog, result, cx| {
                let _ = &this;
                dialog.finished(result, cx);
            },
        );
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        let Some(progress) = self.progress.as_ref().filter(|_| !self.canceling) else {
            return;
        };
        let op = progress.op_id.clone();
        self.canceling = true;
        cx.notify();
        call(
            cx,
            move |app| reclaim_cancel(app, op),
            |this, result, cx| {
                if let Err(error) = result {
                    this.canceling = false;
                    this.error = Some(error.message.into());
                    cx.notify();
                }
            },
        );
    }

    fn finished(&mut self, result: ApiResult<ReclaimResult>, cx: &mut Context<Self>) {
        self.running = false;
        self.canceling = false;
        cx.notify();
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                self.error = Some(error.message.into());
                return;
            }
        };
        let ids: Vec<_> = self.rows.iter().map(|row| row.id).collect();
        let mut summary = CleanupSummary::new(DeleteMode::Permanent, ids.len() as u64, 0, 0);
        summary.title = Some(t(
            cx,
            match self.mode {
                ReclaimMode::Offload => "reclaim.offloadDoneTitle",
                ReclaimMode::Archive => "reclaim.archiveDoneTitle",
            },
        ));
        let destination = result.destination_path.clone();
        summary.description = Some(if result.trashed_originals {
            let size = bytes(result.bytes_reclaimed);
            t_with(cx, "reclaim.reclaimedSummary", &[("size", &size)])
        } else {
            let path = ltr(destination.as_deref().unwrap_or_default());
            t_with(cx, "reclaim.savedAt", &[("path", &path)])
        });
        summary.tone = Some(if result.warnings.is_empty() {
            ResultTone::Success
        } else {
            ResultTone::Warning
        });
        summary.hide_zero_bytes = true;
        summary.show_trash = Some(result.trashed_originals);
        let (window, explorer) = (self.window, self.explorer.clone());
        let warnings: Vec<SharedString> = result
            .warnings
            .into_iter()
            .take(SHOWN)
            .map(Into::into)
            .collect();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                window.close_dialog(cx);
                let shown = show_result(summary, None, window, cx);
                let feedback = shown.read(cx).feedback.clone();
                shown.update(cx, |shown, _| {
                    if !warnings.is_empty() {
                        shown.details = Some(Rc::new(move |cx| warning_list(&warnings, cx)));
                    }
                    shown.actions = destination.map(|path| -> crate::components::Visual {
                        Rc::new(move |cx| {
                            let (path, feedback) = (PathBuf::from(&path), feedback.clone());
                            Button::new("reveal-destination", reveal_label(cx))
                                .on_click(move |_, _, cx| {
                                    if let Err(error) = reveal_path(&path) {
                                        let title = t(cx, "errors.pathMissing");
                                        let message = failed(title, error.to_string());
                                        feedback.update(cx, |feedback, cx| {
                                            feedback.notify(None, message, cx);
                                        });
                                    }
                                })
                                .into_any_element()
                        })
                    });
                });
                let _ = explorer.update(cx, |explorer, cx| {
                    if result.trashed_originals {
                        explorer.unqueue(&ids, cx);
                        cx.emit(ExplorerEvent::Removed);
                    }
                    explorer.refresh(cx);
                });
            });
        });
    }

    fn destination(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = tokens(cx).clone();
        let (value, empty, action) = match self.mode {
            ReclaimMode::Offload => (
                &self.folder,
                "reclaim.noDestination",
                "reclaim.chooseFolder",
            ),
            ReclaimMode::Archive => (
                &self.archive,
                "reclaim.noArchivePath",
                "reclaim.chooseSavePath",
            ),
        };
        let shown = value
            .as_ref()
            .map_or_else(|| t(cx, empty), |path| ltr(path).into());
        div()
            .flex_row_dir(cx)
            .items_center()
            .justify_between()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .rounded(RADIUS_SM)
            .bg(colors.surface_sunken)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(FS_META)
                    .text_color(colors.muted)
                    .child(shown),
            )
            .child(
                Button::new("choose-destination", t(cx, action))
                    .disabled(self.running)
                    .on_click(cx.listener(|this, _, _, cx| this.choose(cx))),
            )
    }

    fn drives(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let volumes = store(cx).read(cx).shared.volumes.data.clone()?;
        let colors = tokens(cx).clone();
        let drives: Vec<_> = volumes
            .iter()
            .filter(|volume| !volume.network && (volume.removable || !volume.is_home))
            .map(|volume| {
                let chosen = self.folder.as_deref() == Some(&volume.mount);
                let name = if volume.name.is_empty() {
                    &volume.mount
                } else {
                    &volume.name
                };
                let free = bytes(volume.available_bytes);
                let free = t_with(cx, "home.free", &[("size", &free)]);
                let label = SharedString::from(format!("{name} · {free}"));
                let mount = volume.mount.clone();
                control(SharedString::from(volume.id.to_string()), None, cx)
                    .accessibility_label(label.clone())
                    .aria_selected(chosen)
                    .disabled(self.running)
                    .h(px(24.))
                    .px(px(10.))
                    .rounded(PILL)
                    .bg(if chosen {
                        colors.row_selected
                    } else {
                        colors.control_bg
                    })
                    .text_size(FS_MICRO)
                    .text_color(if chosen {
                        colors.text
                    } else {
                        colors.text_soft
                    })
                    .hover(|style| style.bg(colors.control_bg_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_destination(mount.clone());
                        cx.notify();
                    }))
                    .child(label)
            })
            .collect();
        (!drives.is_empty()).then(|| {
            div()
                .flex_row_dir(cx)
                .flex_wrap()
                .gap(px(8.))
                .children(drives)
                .into_any_element()
        })
    }
}

fn warning_list(warnings: &[SharedString], cx: &App) -> AnyElement {
    div()
        .w_full()
        .mt(px(16.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .text_size(FS_MICRO)
        .text_color(tokens(cx).muted)
        .children(warnings.iter().cloned())
        .into_any_element()
}

impl Modal for ReclaimDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let (title, text) = match self.mode {
            ReclaimMode::Offload => ("reclaim.offloadTitle", "reclaim.offloadDesc"),
            ReclaimMode::Archive => ("reclaim.archiveTitle", "reclaim.archiveDesc"),
        };
        let total = self.rows.len() as u64;
        let args = [
            ("formatted", &*count(total)),
            ("size", &*bytes(self.total())),
        ];
        let mut frame = DialogFrame::new(t(cx, title));
        frame.description = Some(t_count(cx, text, total, &args));
        frame.width = DIALOG_MD;
        frame.busy = self.running;
        frame
    }
}

impl Render for ReclaimDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = tokens(cx).muted;
        let rows = self.rows.iter().take(SHOWN).map(|row| {
            let size = if row.allocated > 0 {
                row.allocated
            } else {
                row.size
            };
            let item = ReviewItem {
                key: row.id.to_string().into(),
                path: row.path.clone(),
                display: Some(row.name.clone().into()),
                safety: Some("safe".into()),
                tag: None,
                size: bytes(size).into(),
                note: None,
            };
            review_row(&item, None, false, cx)
        });
        let rows: Vec<_> = rows.collect();
        let more = self.rows.len().saturating_sub(SHOWN) as u64;
        let this = cx.entity();
        let field = div().flex().flex_col().gap(px(8.));
        let field = match self.mode {
            ReclaimMode::Offload => {
                let short = self.short_of(cx).map(|available| {
                    let (available, needed) = (bytes(available), bytes(needed(self.total())));
                    let args = [("available", &*available), ("needed", &*needed)];
                    Notice::new(NoticeVariant::default(), NoticeTone::Warning)
                        .icon("warning-bold")
                        .body(Some(t_with(cx, "reclaim.insufficientSpace", &args)))
                });
                field
                    .children(self.drives(cx))
                    .child(self.destination(cx))
                    .children(short)
            }
            ReclaimMode::Archive => {
                let format = this.clone();
                let formats = [
                    (ArchiveFormat::TarZst, "reclaim.formatTarZst"),
                    (ArchiveFormat::Zip, "reclaim.formatZip"),
                ]
                .map(|(value, key)| Segment::new(value, t(cx, key)).disabled(self.running));
                let picker = SegmentedControl::new(
                    "archive-format",
                    t(cx, "reclaim.formatLabel"),
                    self.format,
                    formats,
                    move |next, _, cx| {
                        format.update(cx, |this, cx| {
                            this.format = next;
                            this.archive =
                                this.archive.take().map(|path| with_extension(&path, next));
                            cx.notify();
                        });
                    },
                );
                field
                    .child(div().flex_row_dir(cx).child(picker))
                    .child(self.destination(cx))
            }
        };
        let (keep, action, title) = match self.mode {
            ReclaimMode::Offload => (
                "reclaim.trashAfterOffload",
                "reclaim.offloadAction",
                "reclaim.offloadTitle",
            ),
            ReclaimMode::Archive => (
                "reclaim.trashAfterArchive",
                "reclaim.archiveAction",
                "reclaim.archiveTitle",
            ),
        };
        let progress = self.progress.as_ref().filter(|_| self.running).map(|now| {
            let share = share(now);
            div()
                .id("reclaim-progress")
                .role(Role::Status)
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex_row_dir(cx)
                        .justify_between()
                        .gap(px(8.))
                        .text_size(FS_MICRO)
                        .text_color(muted)
                        .child(div().min_w_0().truncate().child(ltr(&now.current_path)))
                        .child(format!("{}%", (share * 100.).round())),
                )
                .child(progress_bar("reclaim-bar", share, t(cx, title), cx))
        });
        let body = dialog_body()
            .gap(px(12.))
            .child(div().flex().flex_col().children(rows))
            .when(more > 0, |this| {
                let formatted = count(more);
                this.child(div().text_size(FS_MICRO).text_color(muted).child(t_count(
                    cx,
                    "reclaim.moreItems",
                    more,
                    &[("formatted", &formatted)],
                )))
            })
            .child(field)
            .child(
                Checkbox::new("trash-originals", t(cx, keep), self.trash_originals)
                    .disabled(self.running)
                    .on_change(move |checked, _, cx| {
                        this.update(cx, |this, cx| {
                            this.trash_originals = checked;
                            cx.notify();
                        });
                    }),
            )
            .children(progress)
            .children(self.error.clone().map(|error| form_error(error, cx)));
        let cancel = Button::new("reclaim-cancel", t(cx, "common.cancel"))
            .variant(ButtonVariant::Ghost)
            .disabled(self.running && (self.progress.is_none() || self.canceling))
            .loading(self.canceling)
            .on_click(cx.listener(|this, _, window, cx| {
                if this.running {
                    this.cancel(cx);
                } else {
                    window.close_dialog(cx);
                }
            }));
        dialog_content().child(body).child(
            dialog_actions(cx).child(cancel).child(
                Button::new("reclaim-run", t(cx, action))
                    .variant(ButtonVariant::Primary)
                    .disabled(!self.can_submit(cx))
                    .loading(self.running)
                    .on_click(cx.listener(|this, _, _, cx| this.run(cx))),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archive_changes_its_extension_and_a_copy_needs_spare_room() {
        let zip = ArchiveFormat::Zip;
        assert_eq!(with_extension("/a/b.tar.zst", zip), "/a/b.zip");
        assert_eq!(
            with_extension("/a/b.ZIP", ArchiveFormat::TarZst),
            "/a/b.tar.zst"
        );
        assert_eq!(with_extension("/a/v1.2", zip), "/a/v1.2.zip");
        assert_eq!(needed(100), 105);
        assert_eq!(needed(1), 2);
    }
}
