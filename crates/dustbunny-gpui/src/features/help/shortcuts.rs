//! The keyboard shortcuts, as a sheet and as matches in Help.

use crate::components::{DialogFrame, Modal, dialog_body, kbd, open_overlay};
use crate::i18n::t;
use crate::theme::{FS_BODY, FS_MICRO, tokens};
use gpui::{
    App, AppContext as _, Context, Div, FontWeight, IntoElement, Render, Window, div, prelude::*,
    px,
};
use gpui_base::LogicalStyledExt as _;

const MOD: &str = if cfg!(target_os = "macos") {
    "⌘"
} else {
    "Ctrl"
};

pub struct Shortcut {
    pub key: &'static str,
    pub chords: &'static [&'static [&'static str]],
}

pub struct ShortcutGroup {
    pub title: &'static str,
    pub items: &'static [Shortcut],
}

macro_rules! group {
    ($title:literal: $($key:literal $chords:expr),+ $(,)?) => {
        ShortcutGroup {
            title: $title,
            items: &[$(Shortcut { key: $key, chords: &$chords }),+],
        }
    };
}

pub const GROUPS: [ShortcutGroup; 4] = [
    group!("help.shortcutGlobal":
        "shortcuts.search" [&[MOD, "K"]],
        "shortcuts.newScan" [&[MOD, "N"]],
        "shortcuts.openFolder" [&[MOD, "O"]],
        "shortcuts.settings" [&[MOD, ","]],
        "shortcuts.help" [&["F1"]],
        "shortcuts.shortcutSheet" [&["?"], &[MOD, "/"]],
        "shortcuts.close" [&["Esc"]],
    ),
    group!("help.shortcutScan":
        "shortcuts.sunburst" [&["S"]],
        "shortcuts.treemap" [&["T"]],
        "shortcuts.live" [&["L"]],
        "shortcuts.zoomOut" [&["Backspace"]],
        "shortcuts.copyPath" [&[MOD, "Shift", "C"]],
        "shortcuts.trashRow" [&["Delete"]],
    ),
    group!("help.shortcutSearch":
        "shortcuts.navigateResults" [&["↑", "↓"]],
        "shortcuts.openResult" [&["Enter"]],
    ),
    group!("help.shortcutCleanup":
        "shortcuts.reviewCleanup" [&[MOD, "Enter"]],
    ),
];

impl Shortcut {
    pub fn matches(&self, group: &str, needle: &str, cx: &App) -> bool {
        let chords = self.chords.concat().join(" ");
        format!("{} {} {chords} shortcut", t(cx, self.key), t(cx, group))
            .to_lowercase()
            .contains(needle)
    }

    pub fn row(&self, label: impl IntoElement, cx: &App) -> Div {
        let chords = self.chords.iter().enumerate().flat_map(|(at, chord)| {
            let or = (at > 0).then(|| {
                div()
                    .text_size(FS_MICRO)
                    .text_color(tokens(cx).muted)
                    .child("/")
            });
            let keys = div()
                .flex_row_dir(cx)
                .gap(px(4.))
                .children(chord.iter().map(|key| kbd(*key, cx)));
            or.into_iter().chain([keys])
        });
        div()
            .flex_none()
            .flex_row_dir(cx)
            .items_center()
            .justify_between()
            .gap(px(20.))
            .py(px(10.))
            .text_size(FS_BODY)
            .child(label)
            .child(
                div()
                    .flex_none()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(6.))
                    .children(chords),
            )
    }
}

struct ShortcutSheet;

pub fn open(window: &mut Window, cx: &mut App) {
    let sheet = cx.new(|_| ShortcutSheet);
    open_overlay(sheet, window, cx);
}

impl Modal for ShortcutSheet {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        DialogFrame::new(t(cx, "help.shortcutsTitle"))
    }
}

impl Render for ShortcutSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        dialog_body()
            .gap(px(20.))
            .pb(px(8.))
            .children(GROUPS.iter().map(|group| {
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .mb(px(8.))
                            .text_size(FS_MICRO)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(tokens(cx).muted)
                            .child(t(cx, group.title)),
                    )
                    .children(group.items.iter().map(|item| item.row(t(cx, item.key), cx)))
            }))
    }
}
