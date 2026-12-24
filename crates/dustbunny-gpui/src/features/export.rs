//! Saving a scan, a comparison or a cleanup list as a report.

use crate::components::{
    ExportChoice, ExportDialog, ExportTarget, ExportedReport, Message, open_modal,
};
use crate::services::open::reveal_path;
use crate::services::{ApiResult, Services};
use crate::store::{pick_new, services};
use dustbunny_core::export::ExportStats;
use gpui::{App, AppContext as _, Window};
use std::path::Path;
use std::sync::Arc;

/// `write` runs off the main thread with the file the reader picked.
pub fn open(
    target: ExportTarget,
    stem: &'static str,
    write: impl Fn(&Services, ExportChoice, String) -> ApiResult<ExportStats> + Send + Sync + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let write = Arc::new(write);
    let dialog = cx.new(|cx| {
        let feedback_of = cx.weak_entity();
        ExportDialog::new(
            target,
            move |choice, _, cx| {
                let name = format!("{stem}.{}", choice.format.extension());
                let picked = pick_new(&name, cx);
                let (services, write) = (services(cx), write.clone());
                cx.spawn(async move |cx| {
                    let Some(path) = picked.await? else {
                        return Ok(None);
                    };
                    let path = path.display().to_string();
                    let stats = cx
                        .background_spawn(async move { write(&services, choice, path) })
                        .await
                        .map_err(|error| error.message)?;
                    Ok(Some(ExportedReport {
                        path: stats.path,
                        rows: stats.rows as u64,
                        bytes: stats.bytes_written,
                    }))
                })
            },
            move |path, _, cx| {
                let path = path.to_owned();
                let shown = cx.background_spawn(async move { reveal_path(Path::new(&path)) });
                let dialog = feedback_of.clone();
                cx.spawn(async move |cx| {
                    let Err(error) = shown.await else {
                        return;
                    };
                    let _ = dialog.update(cx, |dialog: &mut ExportDialog, cx| {
                        let message = Message::failure(error, cx);
                        dialog
                            .feedback
                            .update(cx, |feedback, cx| feedback.notify(None, message, cx));
                    });
                })
                .detach();
            },
            cx,
        )
    });
    open_modal(dialog, window, cx);
}
