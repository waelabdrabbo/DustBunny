//! The Help dialog: short topics, filtered as you type.

mod shortcuts;

use crate::components::{
    Button, ButtonVariant, Collapse, DialogFrame, DisclosureChevron, EmptyState, Feedback,
    FeedbackPlace, Hint, Hinted as _, IconButton, Illustration, Modal, SearchField, TabItem, Tabs,
    TagTone, TextButton, chip_button, control, dialog_content, inline_feedback, kbd, open_overlay,
    sr_status, tag,
};
use crate::features::search;
use crate::features::settings::{self, Section, dialog_split, split_frame};
use crate::format::ltr;
use crate::i18n::{t, t_with};
use crate::menus::Navigate;
use crate::router::Route;
use crate::services::access::open_privacy_settings;
use crate::store::{call, copy_paths, failed, store};
use crate::theme::{FONT_MONO, FS_CARD, FS_META, FS_MICRO, FS_READ, FS_SECTION, RADIUS_MD, tokens};
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, IntoElement, Render, Role,
    ScrollHandle, SharedString, Subscription, Window, div, prelude::*, px, relative,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use gpui_component::input::{InputEvent, InputState};
use std::time::Duration;

pub use shortcuts::open as open_shortcuts;

const MACOS: bool = cfg!(target_os = "macos");
const CLI_EXAMPLES: &str =
    "dustbunny scan ~/Projects\ndustbunny history\ndustbunny coverage latest";
const SEARCH_EXAMPLES: [&str; 5] = [
    "ext:dmg",
    "type:dir",
    "size:>500MB",
    "mtime:<7d",
    "in:Downloads",
];
const CHART_KEYS: [(&str, &str); 4] = [
    ("S", "shortcuts.sunburst"),
    ("T", "shortcuts.treemap"),
    ("L", "shortcuts.live"),
    ("Backspace", "shortcuts.zoomOut"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Start,
    Cleanup,
    System,
    Troubleshooting,
}

const GROUPS: [(Group, &str); 4] = [
    (Group::Start, "help.groupBasics"),
    (Group::Cleanup, "help.groupCleanup"),
    (Group::System, "help.groupSystem"),
    (Group::Troubleshooting, "help.troubleshooting"),
];

#[derive(Clone, Copy)]
enum Target {
    Page(Route),
    Settings(Section),
}

struct Topic {
    /// Its text is under this key, and its body under the key with `Body`.
    key: &'static str,
    group: Group,
    keywords: &'static str,
    action: Option<(&'static str, Target)>,
}

const fn topic(
    key: &'static str,
    group: Group,
    keywords: &'static str,
    action: Option<(&'static str, Target)>,
) -> Topic {
    Topic {
        key,
        group,
        keywords,
        action,
    }
}

const FDA: &str = "help.fda";
const TOPICS: [Topic; 17] = {
    use Group::{Cleanup, Start, System, Troubleshooting};
    use Target::{Page, Settings};
    [
        topic(
            "help.gettingStarted",
            Start,
            "",
            Some(("help.openScan", Page(Route::Scan))),
        ),
        topic(
            "help.readingCharts",
            Start,
            "sunburst treemap zoom breadcrumb backspace",
            None,
        ),
        topic("help.liveUpdates", Start, "", None),
        topic(
            "help.search",
            Start,
            "ext type size mtime in dust index filter",
            Some(("help.openIndexSettings", Settings(Section::Index))),
        ),
        topic(
            "help.remote",
            Start,
            "ssh sftp rclone cloud drive server",
            None,
        ),
        topic(
            "help.status",
            System,
            "cpu processor memory battery temperature fan network gpu",
            Some(("help.openStatus", Page(Route::Status))),
        ),
        topic(
            "help.cleanup",
            Cleanup,
            "",
            Some(("help.openCleanup", Page(Route::Cleanup))),
        ),
        topic(
            "help.debloat",
            Cleanup,
            "debloat tweaks optimize presets baseline restore",
            Some(("help.openDebloat", Page(Route::Debloat))),
        ),
        topic(
            "help.history",
            Cleanup,
            "history compare diff sparkline snapshots trend",
            None,
        ),
        topic("help.coverage", Cleanup, "", None),
        topic(
            "help.cli",
            System,
            "terminal shell command line dustbunny scan history coverage",
            None,
        ),
        topic(
            "help.updates",
            System,
            "",
            Some(("help.openUpdates", Settings(Section::About))),
        ),
        topic(
            "help.privacy",
            System,
            "",
            Some(("help.openDataFolder", Settings(Section::About))),
        ),
        topic(
            FDA,
            Troubleshooting,
            "macos full disk access privacy security permission denied",
            None,
        ),
        topic(
            "help.watcher",
            Troubleshooting,
            "live updates watcher fsevents inotify network volume",
            None,
        ),
        topic(
            "help.hiddenSpace",
            Troubleshooting,
            "hidden purgeable snapshots system reserve vss hiberfil pagefile apfs time machine disk space",
            None,
        ),
        topic(
            "help.updateFailed",
            Troubleshooting,
            "update install signed deb rpm permissions",
            Some(("help.openUpdates", Settings(Section::About))),
        ),
    ]
};

impl Topic {
    fn body(&self, cx: &App) -> SharedString {
        t(cx, &format!("{}Body", self.key))
    }

    fn matches(&self, needle: &str, cx: &App) -> bool {
        format!("{} {} {}", t(cx, self.key), self.body(cx), self.keywords)
            .to_lowercase()
            .contains(needle)
    }
}

pub struct HelpDialog {
    group: Group,
    query: Entity<InputState>,
    feedback: Entity<Feedback>,
    scroll: ScrollHandle,
    open: Vec<&'static str>,
    copied: bool,
    _subscriptions: [Subscription; 2],
}

pub fn open(window: &mut Window, cx: &mut App) {
    let dialog = cx.new(|cx| HelpDialog::new(window, cx));
    open_overlay(dialog, window, cx);
}

impl HelpDialog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t(cx, "help.filterPlaceholder");
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let _subscriptions = [
            cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.observe(&store(cx), |_, _, cx| cx.notify()),
        ];
        let first = if MACOS { FDA } else { "help.watcher" };
        Self {
            group: Group::Start,
            query,
            feedback: cx.new(|_| Feedback::default()),
            scroll: ScrollHandle::new(),
            open: vec![first],
            copied: false,
            _subscriptions,
        }
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.query
            .update(cx, |query, cx| query.set_value("", window, cx));
        cx.notify();
    }

    fn follow(target: Target, window: &mut Window, cx: &mut App) {
        match target {
            Target::Page(route) => {
                window.close_dialog(cx);
                window.dispatch_action(Box::new(Navigate(route)), cx);
            }
            Target::Settings(section) => settings::open(section, window, cx),
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        copy_paths(&[CLI_EXAMPLES.to_owned()], cx);
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn open_privacy(&mut self, cx: &mut Context<Self>) {
        call(
            cx,
            |_| open_privacy_settings(),
            |this, result, cx| {
                if let Err(error) = result {
                    let message = failed(t(cx, "access.openError"), error.message);
                    this.feedback
                        .update(cx, |feedback, cx| feedback.notify(None, message, cx));
                }
            },
        );
    }

    fn action(topic: &Topic, cx: &App) -> Option<AnyElement> {
        let (label, target) = topic.action?;
        Some(
            div()
                .flex_row_dir(cx)
                .mt(px(12.))
                .ms(px(-10.), cx)
                .child(
                    TextButton::new(topic.key, t(cx, label))
                        .on_click(move |_, window, cx| Self::follow(target, window, cx)),
                )
                .into_any_element(),
        )
    }

    fn prose(topic: &Topic, cx: &App) -> gpui::Div {
        div()
            .max_w(px(554.))
            .text_size(FS_READ)
            .line_height(relative(1.6))
            .text_color(tokens(cx).text_soft)
            .child(topic.body(cx))
    }

    fn extra(&self, topic: &Topic, cx: &mut Context<Self>) -> Option<AnyElement> {
        let colors = tokens(cx).clone();
        let row = div().flex_row_dir(cx).flex_wrap().mt(px(12.));
        Some(match topic.key {
            "help.readingCharts" => row
                .gap_x(px(16.))
                .gap_y(px(8.))
                .children(CHART_KEYS.map(|(key, label)| {
                    div()
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(6.))
                        .text_size(FS_META)
                        .text_color(colors.muted)
                        .child(kbd(key, cx))
                        .child(t(cx, label))
                }))
                .into_any_element(),
            "help.search" => row
                .gap(px(6.))
                .children(SEARCH_EXAMPLES.map(|example| {
                    let hint = t_with(cx, "help.trySearch", &[("example", example)]);
                    div()
                        .id(SharedString::from(format!("example-{example}")))
                        .hinted(Hint::sentence(hint), None)
                        .font_family(FONT_MONO)
                        .child(chip_button(example, example, cx, move |_, window, cx| {
                            search::open(search::Start::Query(example.to_owned()), window, cx);
                        }))
                }))
                .into_any_element(),
            "help.cli" => {
                let (glyph, label) = if self.copied {
                    ("check-bold", t(cx, "help.commandsCopied"))
                } else {
                    ("copy-bold", t(cx, "help.copyCommands"))
                };
                div()
                    .relative()
                    .mt(px(12.))
                    .py(px(12.))
                    .pl(px(14.))
                    .pr(px(40.))
                    .rounded(RADIUS_MD)
                    .bg(colors.surface_sunken)
                    .font_family(FONT_MONO)
                    .text_left()
                    .text_size(FS_META)
                    .line_height(relative(1.65))
                    .text_color(colors.text_soft)
                    .children(CLI_EXAMPLES.lines().map(|line| div().child(ltr(line))))
                    .child(
                        div().absolute().top(px(8.)).right(px(8.)).child(
                            IconButton::new("copy-commands", glyph, label)
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| this.copy(cx))),
                        ),
                    )
                    .when(self.copied, |this| {
                        this.child(sr_status(t(cx, "help.commandsCopied")))
                    })
                    .into_any_element()
            }
            _ => return None,
        })
    }

    fn topic(&self, topic: &Topic, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_none()
            .py(px(18.))
            .px(px(2.))
            .child(
                div()
                    .mb(px(6.))
                    .text_size(FS_CARD)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t(cx, topic.key)),
            )
            .child(Self::prose(topic, cx))
            .children(self.extra(topic, cx))
            .children(Self::action(topic, cx))
            .into_any_element()
    }

    fn trouble(&self, topic: &Topic, filtering: bool, cx: &mut Context<Self>) -> AnyElement {
        let key = topic.key;
        let access = store(cx).read(cx).full_disk_access();
        let denied = MACOS && access == Some(false);
        let open = filtering || self.open.contains(&key) || (key == FDA && denied);
        let tag = match access {
            _ if key != FDA => None,
            _ if !MACOS => Some(tag("macOS", TagTone::Quiet, cx)),
            Some(true) => Some(tag(t(cx, "access.statusGranted"), TagTone::Live, cx)),
            Some(false) => Some(tag(t(cx, "access.statusDenied"), TagTone::Warning, cx)),
            None => None,
        };
        let actions = if key == FDA && MACOS {
            Some(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(10.))
                    .mt(px(12.))
                    .child(
                        Button::new("open-privacy", t(cx, "access.openSettings"))
                            .variant(if denied {
                                ButtonVariant::Primary
                            } else {
                                ButtonVariant::Subtle
                            })
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| this.open_privacy(cx))),
                    )
                    .child(
                        TextButton::new("open-scanning", t(cx, "help.openScanningSettings"))
                            .on_click(|_, window, cx| {
                                settings::open(Section::Scanning, window, cx);
                            }),
                    )
                    .into_any_element(),
            )
        } else {
            Self::action(topic, cx)
        };
        div()
            .flex_none()
            .child(
                control(key, None, cx)
                    .accessibility_label(t(cx, key))
                    .aria_expanded(open)
                    .w_full()
                    .flex_row_dir(cx)
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .py(px(16.))
                    .px(px(2.))
                    .text_size(FS_CARD)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(t(cx, key))
                            .children(tag),
                    )
                    .child(DisclosureChevron::new(open))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.open.contains(&key) {
                            this.open.retain(|it| *it != key);
                        } else {
                            this.open.push(key);
                        }
                        cx.notify();
                    })),
            )
            .child(Collapse::new(
                SharedString::from(format!("{key}-body")),
                open,
                div()
                    .pb(px(18.))
                    .px(px(2.))
                    .child(Self::prose(topic, cx))
                    .children(actions),
            ))
            .into_any_element()
    }

    fn content(&self, needle: &str, cx: &mut Context<Self>) -> (usize, Vec<AnyElement>) {
        let heading = |key| {
            div()
                .mb(px(12.))
                .text_size(FS_SECTION)
                .font_weight(FontWeight::SEMIBOLD)
                .child(t(cx, key))
        };
        let headings = GROUPS.map(|(_, key)| heading(key));
        let matching = heading("help.matchingShortcuts");
        let filtering = !needle.is_empty();
        let mut shown = 0;
        let mut sections = Vec::new();
        for ((group, _), heading) in GROUPS.into_iter().zip(headings) {
            if !filtering && group != self.group {
                continue;
            }
            let mut topics: Vec<_> = TOPICS
                .iter()
                .filter(|topic| topic.group == group && topic.matches(needle, cx))
                .collect();
            if topics.is_empty() {
                continue;
            }
            // Full Disk Access is a macOS matter, so it comes last elsewhere.
            if !MACOS {
                topics.sort_by_key(|topic| topic.key == FDA);
            }
            shown += topics.len();
            let rows: Vec<_> = topics
                .into_iter()
                .map(|topic| {
                    if group == Group::Troubleshooting {
                        self.trouble(topic, filtering, cx)
                    } else {
                        self.topic(topic, cx)
                    }
                })
                .collect();
            sections.push(
                div()
                    .flex_none()
                    .child(heading)
                    .children(rows)
                    .into_any_element(),
            );
        }
        let hits: Vec<_> = shortcuts::GROUPS
            .iter()
            .flat_map(|group| group.items.iter().map(move |item| (group.title, item)))
            .filter(|(group, item)| filtering && item.matches(group, needle, cx))
            .map(|(group, item)| {
                let label = div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(t(cx, item.key))
                    .child(
                        div()
                            .text_size(FS_MICRO)
                            .text_color(tokens(cx).muted)
                            .child(t(cx, group)),
                    );
                item.row(label, cx)
            })
            .collect();
        if !hits.is_empty() {
            sections.push(
                div()
                    .flex_none()
                    .child(matching)
                    .children(hits)
                    .into_any_element(),
            );
        }
        (shown, sections)
    }
}

impl Modal for HelpDialog {
    fn frame(&self, window: &Window, cx: &App) -> DialogFrame {
        split_frame(t(cx, "help.title"), window)
    }
}

impl Render for HelpDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let typed = self.query.read(cx).value().trim().to_owned();
        let (shown, mut sections) = self.content(&typed.to_lowercase(), cx);
        if sections.is_empty() {
            sections.push(
                EmptyState::new(t(cx, "help.noMatchesTitle"))
                    .illustration(Illustration::SearchEmpty)
                    .body(t_with(cx, "help.noMatchesBody", &[("query", &typed)]))
                    .action(
                        Button::new("clear-filter", t(cx, "help.clearFilter"))
                            .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx))),
                    )
                    .into_any_element(),
            );
        }
        let this = cx.weak_entity();
        let tabs = Tabs::new(
            "help-tabs",
            t(cx, "help.title"),
            self.group,
            GROUPS.map(|(group, key)| TabItem::new(group, t(cx, key))),
            move |group, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.group = group;
                    this.scroll = ScrollHandle::new();
                    this.clear(window, cx);
                });
            },
        )
        .vertical();
        let matches = (!typed.is_empty()).then(|| {
            let (shown, total) = (shown.to_string(), TOPICS.len().to_string());
            let text = t_with(
                cx,
                "help.matchCount",
                &[("shown", &shown), ("total", &total)],
            );
            div()
                .id("help-matches")
                .role(Role::Status)
                .aria_label(text.clone())
                .flex_none()
                .text_size(FS_META)
                .text_color(tokens(cx).muted)
                .child(text)
        });
        let head = div()
            .flex_1()
            .min_w_0()
            .flex_row_dir(cx)
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .w(px(320.))
                    .child(SearchField::new(&self.query, t(cx, "help.filterLabel"))),
            )
            .children(matches);
        let content = div()
            .flex()
            .flex_col()
            .gap(px(32.))
            .max_w(px(558.))
            .pb(px(24.))
            .children(inline_feedback(
                &self.feedback,
                None,
                FeedbackPlace::Dialog,
                cx,
            ))
            .children(sections);
        dialog_content().child(dialog_split(
            t(cx, "help.title"),
            tabs,
            head,
            &self.scroll,
            content,
            cx,
        ))
    }
}
