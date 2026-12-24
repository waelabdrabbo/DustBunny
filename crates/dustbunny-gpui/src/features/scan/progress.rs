//! How far a running scan has come, as a bar in the page's header.

use crate::components::progress_bar;
use crate::format::{count, duration};
use crate::i18n::{t, t_count};
use crate::theme::{FS_MICRO, tokens};
use dustbunny_core::scan::ScanProgress;
use gpui::{Context, IntoElement, ParentElement as _, Render, Window, div, prelude::*, px};
use gpui_base::LogicalStyledExt as _;
use std::time::{Duration, Instant};

const MIN_FOLDERS: u64 = 25;
/// The bar rests at its end this long after a scan completes, then fades.
const HOLD: Duration = Duration::from_millis(320);
const LEAVE: Duration = Duration::from_millis(140);
pub const COMPLETING: Duration = Duration::from_millis(460);

/// The part of a scan that is done: bytes against what the volume or source
/// reports in use, else folders listed against folders found. None until that
/// makes a stable estimate.
pub fn scan_share(progress: &ScanProgress, used: Option<u64>) -> Option<f64> {
    let expected = used
        .filter(|used| *used > 0)
        .unwrap_or(progress.expected_bytes);
    if expected > 0 {
        return Some((progress.allocated as f64 / expected as f64).min(1.));
    }
    let visited = progress.dirs_visited;
    let pending = progress.dirs_pending;
    let total = visited + pending;
    (pending > 0 && total >= MIN_FOLDERS).then(|| visited as f64 / total as f64)
}

/// The bar only moves forwards, and eases between the steps it is told.
#[derive(Default)]
pub struct HeadProgress {
    progress: Option<ScanProgress>,
    share: f64,
    drawn: f64,
    frame: Option<Instant>,
    finished: Option<Instant>,
}

impl HeadProgress {
    pub fn update(&mut self, progress: ScanProgress, used: Option<u64>, cx: &mut Context<Self>) {
        self.share = scan_share(&progress, used).unwrap_or(0.).max(self.share);
        self.progress = Some(progress);
        self.finished = None;
        cx.notify();
    }

    /// The scan ended. One that completed sweeps the bar to its end first.
    pub fn end(&mut self, completed: bool, cx: &mut Context<Self>) {
        if completed && self.progress.is_some() && !cx.reduce_motion() {
            self.share = 1.;
            self.finished = Some(Instant::now());
        } else {
            self.progress = None;
        }
        cx.notify();
    }
}

impl Render for HeadProgress {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let mut opacity = 1.;
        if let Some(finished) = self.finished {
            let leaving = now.duration_since(finished).saturating_sub(HOLD);
            opacity = 1. - (leaving.as_secs_f32() / LEAVE.as_secs_f32()).min(1.);
            if opacity <= 0. {
                self.progress = None;
            }
        }
        let Some(progress) = &self.progress else {
            return div();
        };
        let step = self
            .frame
            .replace(now)
            .map_or(0., |last| now.duration_since(last).as_secs_f64().min(0.05));
        let rate = if self.finished.is_some() { 14. } else { 8. };
        self.drawn += (self.share - self.drawn) * (1. - (-rate * step).exp());
        if cx.reduce_motion() || (self.share - self.drawn).abs() < 0.0005 {
            self.drawn = self.share;
        }
        if self.finished.is_some() || self.drawn != self.share {
            window.request_animation_frame();
        } else {
            self.frame = None;
        }
        let colors = tokens(cx);
        let errors = progress.errors;
        let speed = format!("{}/s", count(progress.files_per_sec.max(0.).round() as u64));
        div()
            .debug_selector(|| "scan-progress".into())
            .flex_row_dir(cx)
            .items_center()
            .gap(px(8.))
            .min_w(px(180.))
            .max_w(px(460.))
            .opacity(opacity)
            .text_size(FS_MICRO)
            .text_color(colors.muted)
            .child(div().flex_1().min_w_0().child(progress_bar(
                "scan-progress",
                self.drawn as f32,
                t(cx, "scan.progress"),
                cx,
            )))
            .child(duration(progress.elapsed_ms))
            .child(speed)
            .when(errors > 0, |this| {
                this.child(div().text_color(colors.warning).child(t_count(
                    cx,
                    "scan.errors",
                    errors,
                    &[],
                )))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_share_needs_bytes_to_compare_or_enough_folders() {
        let mut progress = ScanProgress {
            allocated: 50,
            dirs_visited: 10,
            dirs_pending: 5,
            ..ScanProgress::default()
        };
        assert_eq!(scan_share(&progress, Some(200)), Some(0.25));
        assert_eq!(scan_share(&progress, Some(10)), Some(1.));
        assert_eq!(scan_share(&progress, None), None);
        progress.dirs_pending = 30;
        assert_eq!(scan_share(&progress, None), Some(0.25));
    }
}
