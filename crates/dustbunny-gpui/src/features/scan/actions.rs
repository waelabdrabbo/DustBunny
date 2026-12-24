//! What a list's rows can do: open, reveal, preview, copy, move, compress,
//! give back a cloud copy, and leave the disk.

use super::explorer::{Explorer, ExplorerEvent, LineKind, kept, line_kind};
use super::reclaim::{ReclaimMode, open_reclaim};
use crate::components::{FeedbackTone, MenuEntry, MenuItem, Message, reveal_label};
use crate::features::cleanup::removal::{Request, Target, review_removal};
use crate::features::search;
use crate::format::{bytes, short_name};
use crate::i18n::{t, t_count, t_with};
use crate::services::ApiResult;
use crate::services::open::{open_path, reveal_path};
use crate::services::reclaim::reclaim_evict_cloud;
use crate::services::scan::{NodeRow, scan_get_node};
use crate::store::{call, copy_paths, failed, settings, store};
use dustbunny_core::cleanup::{CleanupCategory, SafetyLevel};
use dustbunny_core::settings::DeleteMode;
use dustbunny_core::tree::NodeId;
use gpui::{App, Context, SharedString, Window};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

pub type Rows = Vec<Arc<NodeRow>>;

/// A folder a cloud service keeps in sync, whose local copies can be given
/// back.
fn is_cloud_path(path: &str) -> bool {
    let path = path.to_lowercase();
    ["/library/mobile documents/", "/onedrive", "\\onedrive"]
        .iter()
        .any(|mark| path.contains(mark))
}

/// Shows files in Quick Look, starting at `index`.
pub fn preview_paths(paths: Vec<PathBuf>, index: usize) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return crate::services::quick_look::present(&paths, index).map_err(|error| error.to_string());
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (paths, index);
        Ok(())
    }
}

impl Explorer {
    /// The rows a command applies to: the selection, else the focused row.
    pub(super) fn acted(&self, window: &Window) -> Rows {
        let focused = match self.prefs.view {
            super::explorer::View::Columns => {
                let nav = self.column_nav.get(self.column);
                nav.and_then(|nav| nav.focused(window))
            }
            _ => self.nav.focused(window),
        };
        let focused = focused
            .and_then(|index| self.lines.get(index))
            .map(|line| line.row.id);
        self.rows_of(&self.selection.acted(&self.order(), focused))
    }

    pub(super) fn rows_of(&self, ids: &[NodeId]) -> Rows {
        ids.iter()
            .filter(|id| line_kind(**id) == LineKind::Entry)
            .filter_map(|id| self.find(*id))
            .collect()
    }

    /// The group a press on this row acts on.
    pub(super) fn group_of(&self, row: &Arc<NodeRow>) -> Rows {
        if self.selection.ids.contains(&row.id) {
            self.rows_of(&self.selection.acted(&self.order(), None))
        } else {
            vec![row.clone()]
        }
    }

    /// A message sits on the row it is about, or above the page.
    fn report(&self, rows: &[Arc<NodeRow>], message: Message, cx: &mut App) {
        match rows {
            [only] if self.find(only.id).is_some() => {
                let slot = SharedString::from(only.id.to_string());
                self.rows
                    .update(cx, |rows, cx| rows.notify(Some(slot), message, cx));
            }
            _ => self
                .feedback
                .update(cx, |feedback, cx| feedback.notify(None, message, cx)),
        }
    }

    /// Runs `then` once every row has its path, which a slice of the chart does
    /// not carry.
    pub(super) fn with_paths(
        &mut self,
        rows: Rows,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Rows, &mut Context<Self>) + 'static,
    ) {
        if rows.iter().all(|row| !row.path.is_empty()) {
            then(self, rows, cx);
            return;
        }
        let scan = self.scan.clone();
        let asked = rows.clone();
        call(
            cx,
            move |app| -> ApiResult<Rows> {
                let resolved = rows.into_iter().map(|row| {
                    if !row.path.is_empty() {
                        return Ok(row);
                    }
                    let path = scan_get_node(app, &scan, row.id)?.path;
                    let row = NodeRow::clone(&row);
                    Ok(Arc::new(NodeRow { path, ..row }))
                });
                resolved.collect()
            },
            move |this, rows, cx| match rows {
                Ok(rows) => then(this, rows, cx),
                Err(error) => {
                    let message = Message::failure(error.message, cx);
                    this.report(&asked, message, cx);
                }
            },
        );
    }

    fn on_disk(
        &mut self,
        row: Arc<NodeRow>,
        work: fn(&Path) -> dustbunny_core::Result<()>,
        cx: &mut Context<Self>,
    ) {
        if self.is_locked() {
            return;
        }
        self.with_paths(vec![row], cx, move |_, rows, cx| {
            let paths: Vec<_> = rows.iter().map(|row| PathBuf::from(&row.path)).collect();
            call(
                cx,
                move |_| paths.iter().try_for_each(|path| work(path)),
                move |this, result, cx| {
                    if let Err(error) = result {
                        let message = failed(t(cx, "errors.pathMissing"), error.to_string());
                        this.report(&rows, message, cx);
                    }
                },
            );
        });
    }

    pub(super) fn reveal(&mut self, row: Arc<NodeRow>, cx: &mut Context<Self>) {
        self.on_disk(row, reveal_path, cx);
    }

    pub(super) fn reveal_id(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let row = self.find(id).unwrap_or_else(|| Arc::new(stub(id)));
        self.reveal(row, cx);
    }

    /// Opens a folder in the explorer and shows a file in its folder.
    pub(super) fn activate(
        &mut self,
        row: Arc<NodeRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if line_kind(row.id) != LineKind::Entry || row.is_dir {
            self.open(row.id, window, cx);
        } else if self.is_locked() && self.ext.is_some() {
            self.open_parent(row, window, cx);
        } else {
            self.reveal(row, cx);
        }
    }

    /// Leaves the extension for the folder one of its files is in.
    fn open_parent(&mut self, row: Arc<NodeRow>, window: &mut Window, cx: &mut Context<Self>) {
        let (scan, window) = (self.scan.clone(), window.window_handle());
        call(
            cx,
            move |app| scan_get_node(app, &scan, row.id),
            move |_, node, cx| {
                let Ok(node) = node else {
                    return;
                };
                let this = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = window.update(cx, |_, window, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.pane = super::explorer::Pane::Items;
                            this.go_to(Some(node.parent_id), window, cx);
                        });
                    });
                });
            },
        );
    }

    pub(super) fn copy(&mut self, rows: Rows, cx: &mut Context<Self>) {
        if rows.is_empty() {
            return;
        }
        self.with_paths(rows, cx, |this, rows, cx| {
            let paths: Vec<_> = rows.iter().map(|row| row.path.clone()).collect();
            copy_paths(&paths, cx);
            let message = Message::new(FeedbackTone::Success);
            let message = match rows.as_slice() {
                [only] => message
                    .title(t(cx, "common.pathCopied"))
                    .text(only.name.clone()),
                _ => message.title(t_count(cx, "common.pathsCopied", rows.len() as u64, &[])),
            };
            this.report(&rows, message, cx);
        });
    }

    pub(super) fn preview(&mut self, rows: Rows, cx: &mut Context<Self>) {
        if self.is_locked() || rows.is_empty() || !cfg!(target_os = "macos") {
            return;
        }
        self.with_paths(rows, cx, |this, rows, cx| {
            let paths = rows.iter().map(|row| PathBuf::from(&row.path)).collect();
            if let Err(error) = preview_paths(paths, 0) {
                let message = Message::failure(error, cx);
                this.report(&rows, message, cx);
            }
        });
    }

    pub(super) fn reclaim(
        &mut self,
        mode: ReclaimMode,
        rows: Rows,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_locked() || rows.is_empty() {
            return;
        }
        let window = window.window_handle();
        self.with_paths(rows, cx, move |this, rows, cx| {
            let (scan, explorer) = (this.scan.clone(), cx.weak_entity());
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    open_reclaim(mode, scan, rows, explorer, window, cx);
                });
            });
        });
    }

    fn evict(&mut self, row: Arc<NodeRow>, cx: &mut Context<Self>) {
        let (scan, id) = (self.scan.clone(), row.id);
        call(
            cx,
            move |app| reclaim_evict_cloud(app, scan, vec![id]),
            move |this, result, cx| {
                let message = match result {
                    Ok(result) => {
                        this.refresh(cx);
                        evicted(&result, cx)
                    }
                    Err(error) => failed(t(cx, "reclaim.evictFailed"), error.message),
                };
                this.report(&[row], message, cx);
            },
        );
    }

    pub(super) fn trash(
        &mut self,
        rows: Rows,
        mode: Option<DeleteMode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_locked() || rows.is_empty() {
            return;
        }
        let this = cx.weak_entity();
        let request = Request {
            scan: self.scan.clone(),
            targets: rows
                .iter()
                .map(|row| Target {
                    node_id: row.id,
                    category: CleanupCategory::Manual,
                    safety: SafetyLevel::Review,
                    path: row.path.clone(),
                    tag: None,
                    kept: None,
                })
                .collect(),
            mode: mode.unwrap_or(settings(cx).delete_mode),
            before_bytes: None,
            scope: None,
            on_drop: None,
            on_done: Rc::new(move |_, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.refresh(cx);
                    cx.emit(ExplorerEvent::Removed);
                });
            }),
        };
        cx.defer_in(window, move |_, window, cx| {
            review_removal(request, window, cx);
        });
    }

    pub(super) fn queued(&self, cx: &mut App) -> Rows {
        kept(&self.scan, cx, |kept| kept.queue.clone())
    }

    pub(super) fn queue(&mut self, rows: Rows, cx: &mut Context<Self>) {
        if self.is_locked() {
            return;
        }
        kept(&self.scan, cx, |kept| {
            for row in rows {
                if !kept.queue.iter().any(|queued| queued.id == row.id) {
                    kept.queue.push(row);
                }
            }
        });
        cx.notify();
    }

    pub(super) fn unqueue(&mut self, gone: &[NodeId], cx: &mut Context<Self>) {
        kept(&self.scan, cx, |kept| {
            kept.queue.retain(|row| !gone.contains(&row.id));
        });
        cx.notify();
    }

    /// The menu of a row, or of the group it is part of.
    pub(super) fn menu(
        &self,
        this: &gpui::WeakEntity<Self>,
        row: &Arc<NodeRow>,
        cx: &App,
    ) -> Vec<MenuEntry> {
        let locked = self.is_locked();
        let targets = self.group_of(row);
        let single = targets.len() == 1;
        let act = |label: SharedString,
                   run: fn(&mut Self, Rows, &mut Window, &mut Context<Self>)| {
            let (this, rows) = (this.clone(), targets.clone());
            MenuItem::new(label, move |window, cx| {
                let _ = this.update(cx, |this, cx| run(this, rows.clone(), window, cx));
            })
        };
        let mut menu: Vec<MenuEntry> = Vec::new();
        if single && !locked {
            menu.push(
                act(t(cx, "common.open"), |this, rows, window, cx| {
                    for row in rows {
                        if row.is_dir {
                            this.open(row.id, window, cx);
                        } else {
                            this.on_disk(row, open_path, cx);
                        }
                    }
                })
                .into(),
            );
            menu.push(
                act(reveal_label(cx), |this, rows, _, cx| {
                    for row in rows {
                        this.reveal(row, cx);
                    }
                })
                .into(),
            );
        }
        if !locked && cfg!(target_os = "macos") {
            let look = act(t(cx, "common.quickLook"), |this, rows, _, cx| {
                this.preview(rows, cx);
            });
            menu.push(look.icon("eye-bold").into());
        }
        if single && self.ext.is_some() && !row.is_dir {
            menu.push(
                act(t(cx, "extensions.openFolder"), |this, rows, window, cx| {
                    for row in rows {
                        this.open_parent(row, window, cx);
                    }
                })
                .into(),
            );
        }
        menu.push(
            act(t(cx, "shortcuts.copyPath"), |this, rows, _, cx| {
                this.copy(rows, cx);
            })
            .into(),
        );
        if single && row.is_dir {
            let search = act(t(cx, "search.inFolder"), |this, rows, _, cx| {
                this.with_paths(rows, cx, |_, rows, cx| {
                    let folder = rows[0].path.clone();
                    crate::app::on_main(cx, |window, cx| search::open_in(folder, window, cx));
                });
            });
            menu.push(search.icon("magnifying-glass-bold").into());
        }
        if locked {
            return menu;
        }
        if single && row.is_dir {
            menu.push(
                act(t(cx, "home.scanFolder"), |this, rows, _, cx| {
                    this.with_paths(rows, cx, |_, rows, cx| {
                        let roots = rows.iter().map(|row| row.path.clone()).collect();
                        store(cx).update(cx, |store, cx| store.scan(roots, cx));
                    });
                })
                .into(),
            );
        }
        menu.push(MenuEntry::Separator);
        menu.push(
            act(
                t(cx, "reclaim.moveToFolderMenu"),
                |this, rows, window, cx| {
                    this.reclaim(ReclaimMode::Offload, rows, window, cx);
                },
            )
            .into(),
        );
        menu.push(
            act(t(cx, "reclaim.compressMenu"), |this, rows, window, cx| {
                this.reclaim(ReclaimMode::Archive, rows, window, cx);
            })
            .into(),
        );
        if single && is_cloud_path(&row.path) {
            menu.push(
                act(t(cx, "reclaim.evictCloudMenu"), |this, rows, _, cx| {
                    for row in rows {
                        this.evict(row, cx);
                    }
                })
                .into(),
            );
        }
        menu.push(MenuEntry::Separator);
        let trash = act(t(cx, "inspector.trash"), |this, rows, window, cx| {
            this.trash(rows, None, window, cx);
        });
        menu.push(trash.icon("trash-bold").danger().into());
        menu
    }

    /// Copies the folder in view.
    /// Searches inside the folder the chart stands on.
    pub(super) fn search_here(&mut self, cx: &mut Context<Self>) {
        let (scan, Some(focus)) = (self.scan.clone(), self.focus_id()) else {
            return;
        };
        call(
            cx,
            move |app| scan_get_node(app, &scan, focus),
            |this, node, cx| match node {
                Ok(node) => crate::app::on_main(cx, |window, cx| {
                    search::open_in(node.path, window, cx);
                }),
                Err(error) => {
                    let message = Message::failure(error.message, cx);
                    this.report(&[], message, cx);
                }
            },
        );
    }

    pub fn copy_scope(&mut self, cx: &mut Context<Self>) {
        let (scan, focus) = (self.scan.clone(), self.focus_id());
        let roots: Vec<_> = self
            .summary
            .roots
            .iter()
            .map(|root| root.display_path.clone())
            .collect();
        call(
            cx,
            move |app| {
                let node = focus.and_then(|focus| scan_get_node(app, &scan, focus).ok());
                match node.map(|node| node.path).filter(|path| !path.is_empty()) {
                    Some(path) => vec![path],
                    None => roots,
                }
            },
            |this, paths: Vec<String>, cx| {
                copy_paths(&paths, cx);
                let name = match paths.as_slice() {
                    [only] => short_name(only).to_owned().into(),
                    _ => t(cx, "inspector.allLocations"),
                };
                let message = Message::new(FeedbackTone::Success)
                    .title(t(cx, "common.pathCopied"))
                    .text(name);
                this.feedback
                    .update(cx, |feedback, cx| feedback.notify(None, message, cx));
            },
        );
    }
}

/// What giving back cloud copies did.
pub fn evicted(result: &dustbunny_core::reclaim::ReclaimResult, cx: &App) -> Message {
    let title = t(cx, "reclaim.evictDoneTitle");
    match result.warnings.first() {
        Some(warning) => Message::new(FeedbackTone::Warning)
            .title(title)
            .text(warning.clone()),
        None => {
            let size = bytes(result.bytes_reclaimed);
            Message::new(FeedbackTone::Success)
                .title(title)
                .text(t_with(cx, "reclaim.reclaimedSummary", &[("size", &size)]))
        }
    }
}

/// A row known only by its id, until its path is read.
pub(super) fn stub(id: NodeId) -> NodeRow {
    NodeRow {
        id,
        name: String::new(),
        path: String::new(),
        kind: "file",
        size: 0,
        allocated: 0,
        mtime: 0,
        file_count: 0,
        flags: 0,
        is_dir: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_synced_folders_can_give_back_their_copies() {
        assert!(is_cloud_path("/Users/me/Library/Mobile Documents/a.pages"));
        assert!(is_cloud_path("C:\\Users\\me\\OneDrive\\a.docx"));
        assert!(!is_cloud_path("/Users/me/Documents/a.docx"));
    }
}
