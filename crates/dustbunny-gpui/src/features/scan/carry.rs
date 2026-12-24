//! Picking rows and slices up with the pointer, and the tray they drop into.

use super::actions::{Rows, stub};
use super::explorer::{Explorer, Pane, row_bytes};
use super::reclaim::ReclaimMode;
use crate::charts::CarryItem;
use crate::components::{Button, ButtonVariant, Select, SelectOption, TextButton, icon};
use crate::format::bytes;
use crate::i18n::{t, t_count};
use crate::services::scan::NodeRow;
use crate::store::settings;
use crate::theme::{FS_META, FS_MICRO, RADIUS_SM, tokens};
use dustbunny_core::settings::DeleteMode;
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Role, Window, anchored, canvas, deferred, div, point, prelude::*,
    px,
};
use gpui_base::{ElementExt as _, LogicalStyledExt as _};
use std::sync::Arc;
use std::time::{Duration, Instant};

const THRESHOLD: f32 = 8.;
/// Swallows the click that ends a carry.
const CLICK_PAUSE: Duration = Duration::from_millis(300);

/// What the tray does with everything in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Collector {
    Remove(DeleteMode),
    Reclaim(ReclaimMode),
}

impl Collector {
    pub fn of(mode: DeleteMode) -> Self {
        Self::Remove(mode)
    }
}

pub struct Carry {
    pub rows: Rows,
    from: Point<Pixels>,
    at: Point<Pixels>,
    /// Past the threshold, so it is a carry and not a click.
    active: bool,
    /// Shown for a slice, whose size is not on screen otherwise.
    bytes: Option<u64>,
    ended: Option<Instant>,
}

impl Explorer {
    /// Remembers a press that may turn into a carry.
    pub(super) fn grab(&mut self, row: &Arc<NodeRow>, event: &MouseDownEvent) {
        if self.is_locked() || event.button != MouseButton::Left {
            return;
        }
        self.carry = Some(Carry {
            rows: self.group_of(row),
            from: event.position,
            at: event.position,
            active: false,
            bytes: None,
            ended: None,
        });
    }

    pub(super) fn carry_slice(
        &mut self,
        item: CarryItem,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let row = self.find(item.id).unwrap_or_else(|| {
            Arc::new(NodeRow {
                name: item.name.to_string(),
                kind: if item.is_dir { "dir" } else { "file" },
                is_dir: item.is_dir,
                size: item.bytes,
                allocated: item.bytes,
                ..stub(item.id)
            })
        });
        let rows = self.group_of(&row);
        self.carry = Some(Carry {
            bytes: Some(rows.iter().map(|it| row_bytes(it, self.prefs.metric)).sum()),
            rows,
            from: at,
            at,
            active: true,
            ended: None,
        });
        cx.notify();
    }

    pub(super) fn carry_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(carry) = self.carry.as_mut().filter(|carry| carry.ended.is_none()) {
            let moved = at - carry.from;
            carry.active |= f32::from(moved.x).hypot(f32::from(moved.y)) >= THRESHOLD;
            carry.at = at;
            if carry.active {
                cx.notify();
            }
        }
    }

    /// Ends the carry, over the tray or anywhere else, or gives it up.
    pub(super) fn drop_carry(&mut self, at: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let Some(carry) = self.carry.as_mut().filter(|carry| carry.ended.is_none()) else {
            return;
        };
        if !carry.active {
            self.carry = None;
            return;
        }
        carry.ended = Some(Instant::now());
        let rows = std::mem::take(&mut carry.rows);
        if at.is_some_and(|at| self.tray.contains(&at)) {
            self.queue(rows, cx);
        }
        cx.notify();
    }

    /// Whether a click is only the end of a carry.
    pub(super) fn just_carried(&self) -> bool {
        self.carry
            .as_ref()
            .is_some_and(|carry| carry.ended.is_some_and(|at| at.elapsed() < CLICK_PAUSE))
    }

    pub(super) fn is_carrying(&self) -> bool {
        self.carry
            .as_ref()
            .is_some_and(|carry| carry.active && carry.ended.is_none())
    }

    pub(super) fn is_carried(&self, id: u32) -> bool {
        self.is_carrying()
            && self
                .carry
                .as_ref()
                .is_some_and(|carry| carry.rows.iter().any(|row| row.id == id))
    }

    /// Follows the pointer wherever it goes while something is held, and draws
    /// what is held beside it.
    pub(super) fn carry_layer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let carry = self.carry.as_ref().filter(|carry| carry.ended.is_none())?;
        let this = cx.entity();
        let tracker = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let moving = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        moving.update(cx, |this, cx| this.carry_to(event.position, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() {
                        this.update(cx, |this, cx| this.drop_carry(Some(event.position), cx));
                    }
                });
            },
        )
        .absolute()
        .size_0();
        let ghost = carry.active.then(|| {
            let colors = tokens(cx);
            let label = match carry.rows.as_slice() {
                [only] => only.name.clone().into(),
                rows => t_count(cx, "inspector.queuedMany", rows.len() as u64, &[]),
            };
            let mark = match carry.rows.as_slice() {
                [only] if only.is_dir => "folder-simple-bold",
                [_] => "file-bold",
                _ => "stack-bold",
            };
            deferred(
                anchored()
                    .position(carry.at + point(px(14.), px(-16.)))
                    .child(
                        div()
                            .debug_selector(|| "carry-ghost".into())
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(6.))
                            .max_w(px(220.))
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(RADIUS_SM)
                            .bg(colors.surface_raised)
                            .shadow(colors.shadow_dialog.clone())
                            .text_size(FS_META)
                            .text_color(colors.text_soft)
                            .child(icon(mark, px(14.), colors.muted))
                            .child(div().min_w_0().truncate().child(label))
                            .children(carry.bytes.map(|size| {
                                div()
                                    .flex_none()
                                    .text_size(FS_MICRO)
                                    .text_color(colors.accent_text)
                                    .child(bytes(size))
                            })),
                    ),
            )
            .with_priority(3)
        });
        Some(
            div()
                .absolute()
                .child(tracker)
                .children(ghost)
                .into_any_element(),
        )
    }

    pub(super) fn tray(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.is_locked() || self.hidden_open {
            return None;
        }
        let colors = tokens(cx).clone();
        let queue = self.queued(cx);
        let ready = self.is_carrying();
        let over = ready && self.tray.contains(&window.mouse_position());
        let ground = if over {
            colors.negative_soft.alpha(0.84)
        } else if ready {
            colors.surface_sunken.blend(colors.negative.alpha(0.08))
        } else if queue.is_empty() {
            colors.surface_sunken
        } else {
            colors.control_bg
        };
        let this = cx.weak_entity();
        let tray = div()
            .id("trash-tray")
            .debug_selector(|| "trash-tray".into())
            .role(Role::Group)
            .aria_label(t(cx, "inspector.dropHint"))
            .on_prepaint(move |bounds, _, cx| {
                let _ = this.update(cx, |this, _| this.tray = bounds);
            })
            .flex_row_dir(cx)
            .items_center()
            .gap(px(12.))
            .h(px(36.))
            .ps(px(10.), cx)
            .pe(px(if queue.is_empty() { 10. } else { 4. }), cx)
            .rounded(RADIUS_SM)
            .bg(ground);
        if queue.is_empty() {
            return Some(
                tray.text_size(FS_MICRO)
                    .text_color(if ready { colors.negative } else { colors.muted })
                    .child(t(cx, "inspector.dropHint"))
                    .into_any_element(),
            );
        }
        let total = queue
            .iter()
            .map(|row| row_bytes(row, self.prefs.metric))
            .sum();
        let figure = match queue.len() {
            1 => t(cx, "inspector.queuedOne"),
            many => t_count(cx, "inspector.queuedMany", many as u64, &[]),
        };
        // Files found by type are only ever deleted, the way the settings say.
        let by_type = self.pane == Pane::Types && !self.is_list();
        let mode = if by_type {
            Collector::of(settings(cx).delete_mode)
        } else {
            self.collector
        };
        let options = [
            (Collector::Remove(DeleteMode::Trash), "cleanup.moveToTrash"),
            (
                Collector::Remove(DeleteMode::Permanent),
                "cleanup.deletePermanently",
            ),
            (
                Collector::Reclaim(ReclaimMode::Offload),
                "reclaim.moveToFolderMenu",
            ),
            (
                Collector::Reclaim(ReclaimMode::Archive),
                "reclaim.compressMenu",
            ),
        ]
        .map(|(value, key)| SelectOption::new(value, t(cx, key)));
        let action = match mode {
            Collector::Reclaim(ReclaimMode::Offload) => "reclaim.offloadAction",
            Collector::Reclaim(ReclaimMode::Archive) => "reclaim.archiveAction",
            Collector::Remove(DeleteMode::Permanent) => "inspector.delete",
            Collector::Remove(DeleteMode::Trash) => "inspector.trash",
        };
        let variant = match mode {
            Collector::Reclaim(_) => ButtonVariant::Primary,
            Collector::Remove(_) => ButtonVariant::Danger,
        };
        let this = cx.entity();
        Some(
            tray.child(
                div()
                    .flex_row_dir(cx)
                    .items_baseline()
                    .gap(px(6.))
                    .text_size(FS_META)
                    .text_color(colors.text_soft)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(figure))
                    .child(
                        div()
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(bytes(total)),
                    ),
            )
            .children((!by_type).then(|| {
                Select::new(
                    "collector-mode",
                    t(cx, "inspector.collectorMode"),
                    mode,
                    options,
                    move |mode, _, cx| {
                        this.update(cx, |this, cx| {
                            this.collector = mode;
                            cx.notify();
                        });
                    },
                )
                .compact()
            }))
            .child(
                TextButton::new("tray-clear", t(cx, "common.clear")).on_click(cx.listener(
                    |this, _, _, cx| {
                        let ids: Vec<_> = this.queued(cx).iter().map(|row| row.id).collect();
                        this.unqueue(&ids, cx);
                    },
                )),
            )
            .child(
                Button::new("tray-run", t(cx, action))
                    .small()
                    .variant(variant)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let rows = this.queued(cx);
                        match mode {
                            Collector::Remove(mode) => this.trash(rows, Some(mode), window, cx),
                            Collector::Reclaim(mode) => this.reclaim(mode, rows, window, cx),
                        }
                    })),
            )
            .into_any_element(),
        )
    }
}
