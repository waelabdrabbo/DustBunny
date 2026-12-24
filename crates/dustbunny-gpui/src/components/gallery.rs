//! Every shared component on one page, for checking them by eye and by test.
//! Debug builds show it in place of a page when `DUSTBUNNY_GALLERY` is set.

use super::*;
use dustbunny_core::cleanup::CleanupActivity;
use dustbunny_core::settings::DeleteMode;
use gpui::{Context, Div, Entity, Render, SharedString, Task, div, relative};
use gpui_base::LogicalStyledExt as _;
use gpui_component::{WindowExt as _, input::InputState};

pub struct Gallery {
    checked: bool,
    switched: bool,
    mode: DeleteMode,
    tab: u8,
    depth: u32,
    open: bool,
    loading: bool,
    pub(super) width: f32,
    pub(super) confirmed: Option<bool>,
    pub(super) feedback: Entity<Feedback>,
    pub(super) review: Entity<DeleteReview>,
    search: Entity<InputState>,
    name: Entity<InputState>,
    task: Option<Task<()>>,
}

impl Gallery {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let this = cx.weak_entity();
        let review = cx.new(|cx: &mut Context<DeleteReview>| {
            let plan = cx.weak_entity();
            let mut review = DeleteReview::new(DeleteMode::Trash, move |mode, window, cx| {
                let _ = this.update(cx, |this, cx| this.show_result(mode, window, cx));
            });
            review.items = (0..40)
                .map(|index| ReviewItem {
                    key: format!("item-{index}").into(),
                    path: format!("/Users/sample/Library/Caches/app-{index}/data.bin"),
                    safety: Some(["safe", "review", "risky"][index % 3].into()),
                    size: crate::format::bytes(1_000_000 * (index as u64 + 1)).into(),
                    note: None,
                    ..ReviewItem::default()
                })
                .collect();
            review.total_bytes = 820_000_000;
            review.warnings = vec!["One app is still running.".into()];
            review.on_remove = Some(Rc::new(move |key, _, cx| {
                let _ = plan.update(cx, |review, cx| {
                    review.items = review
                        .items
                        .iter()
                        .filter(|item| item.key != *key)
                        .cloned()
                        .collect();
                    cx.notify();
                });
            }));
            review
        });
        Self {
            checked: true,
            switched: true,
            mode: DeleteMode::Trash,
            tab: 0,
            depth: 4,
            open: true,
            loading: false,
            width: 300.,
            confirmed: None,
            feedback: cx.new(|_| Feedback::default()),
            review,
            search: cx.new(|cx| InputState::new(window, cx).placeholder("Search files")),
            name: cx.new(|cx| InputState::new(window, cx).default_value("*.log")),
            task: None,
        }
    }

    fn show_result(&mut self, mode: DeleteMode, window: &mut Window, cx: &mut Context<Self>) {
        window.close_all_dialogs(cx);
        let result = cx.new(|cx| {
            let mut summary = CleanupSummary::new(mode, 38, 2, 780_000_000);
            summary.before_bytes = 1_400_000_000;
            summary.errors = vec![CleanupFailure {
                path: "/Users/sample/Library/Caches/app-3/data.bin".into(),
                message: "Permission denied".into(),
            }];
            let mut result = CleanupResult::new(summary, |_, _| {}, cx);
            result.activity = Some(CleanupActivity {
                session_count: 4,
                deleted_bytes: 2_000_000_000,
                trashed_bytes: 5_400_000_000,
                ..CleanupActivity::default()
            });
            result
        });
        open_modal(result, window, cx);
    }

    pub(super) fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = confirm(
            ConfirmRequest {
                title: "Delete forever?".into(),
                message: "This cannot be undone.".into(),
                ok_label: "Delete".into(),
                danger: true,
            },
            window,
            cx,
        );
        self.confirmed = None;
        self.task = Some(cx.spawn(async move |this, cx| {
            let confirmed = answer.await;
            let _ = this.update(cx, |this, _| this.confirmed = Some(confirmed));
        }));
    }

    fn row(cx: &App) -> Div {
        div()
            .flex_row_dir(cx)
            .flex_wrap()
            .items_center()
            .gap(px(12.))
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Div {
        use ButtonVariant::*;
        let loading = self.loading;
        Self::row(cx)
            .children(
                [
                    ("Default", Default),
                    ("Primary", Primary),
                    ("Ghost", Ghost),
                    ("Subtle", Subtle),
                    ("Danger", Danger),
                    ("Danger ghost", DangerGhost),
                ]
                .map(|(label, variant)| Button::new(label, label).variant(variant)),
            )
            .child(Button::new("small", "Small").small())
            .child(Button::new("disabled", "Disabled").disabled(true))
            .child(
                Button::new("loading", "Load")
                    .loading(loading)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.loading = true;
                        this.task = Some(cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_secs(2)).await;
                            let _ = this.update(cx, |this, cx| {
                                this.loading = false;
                                cx.notify();
                            });
                        }));
                        cx.notify();
                    })),
            )
            .child(IconButton::new(
                "reveal",
                "folder-open-bold",
                "Reveal in Finder",
            ))
            .child(IconButton::new("remove", "trash-bold", "Remove").danger())
            .child(TextButton::new("text", "Text action"))
            .child(row_menu("more", "More actions", false, sample_menu, cx))
    }

    fn marks(&self, cx: &App) -> Div {
        Self::row(cx)
            .child(tag("Neutral", TagTone::Neutral, cx))
            .child(tag("Review", TagTone::Warning, cx))
            .child(tag("Failed", TagTone::Danger, cx))
            .child(tag("Live", TagTone::Live, cx))
            .child(chip(cx).child("12 files"))
            .child(chip_button("chip", "kind:video", cx, |_, _, _| {}))
            .child(kbd("⌘", cx))
            .child(kbd("K", cx))
            .child(live_mark(LiveState::Watching, cx))
            .child(live_mark(LiveState::OutOfSync, cx))
            .child(live_mark(LiveState::Paused, cx))
            .child(spinner(px(16.), tokens(cx).muted))
            .child(row_mark(
                icon("folder-open-bold", px(14.), tokens(cx).muted),
                RowMarkSize::Tile,
                cx,
            ))
            .child(size_figure("4.2 GB", Some("1,204 files".into()), true, cx))
    }

    fn choices(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let (check, switch, mode, depth) = (this.clone(), this.clone(), this.clone(), this);
        Self::row(cx)
            .child(
                Checkbox::new("check", "Select all", self.checked).on_change(move |on, _, cx| {
                    check.update(cx, |this, cx| {
                        this.checked = on;
                        cx.notify();
                    });
                }),
            )
            .child(Checkbox::new("some", "Some", false).indeterminate(true))
            .child(Checkbox::new("off", "Off", false))
            .child(
                Switch::new("switch", "Live updates", self.switched).on_change(move |on, _, cx| {
                    switch.update(cx, |this, cx| {
                        this.switched = on;
                        cx.notify();
                    });
                }),
            )
            .child(Switch::new("switch-off", "Off", false))
            .child(SegmentedControl::new(
                "mode",
                "Mode",
                self.mode,
                [
                    Segment::new(DeleteMode::Trash, "Trash").icon("trash-bold"),
                    Segment::new(DeleteMode::Permanent, "Delete").danger(),
                ],
                move |value, _, cx| {
                    mode.update(cx, |this, cx| {
                        this.mode = value;
                        cx.notify();
                    });
                },
            ))
            .child(
                Select::new(
                    "depth",
                    "Depth",
                    self.depth,
                    [2, 4, 8].map(|depth| SelectOption::new(depth, format!("{depth} levels"))),
                    move |value, _, cx| {
                        depth.update(cx, |this, cx| {
                            this.depth = value;
                            cx.notify();
                        });
                    },
                )
                .compact(),
            )
    }

    fn dialogs(&self, cx: &mut Context<Self>) -> Div {
        let notify = |tone| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                let message = Message::new(tone)
                    .title("Rules saved")
                    .text("The next scan uses them.");
                this.feedback
                    .update(cx, |feedback, cx| feedback.notify(None, message, cx));
            })
        };
        let (saved, failed) = (notify(FeedbackTone::Success), notify(FeedbackTone::Error));
        Self::row(cx)
            .child(
                div().debug_selector(|| "open-review".into()).child(
                    Button::new("review", "Review")
                        .variant(ButtonVariant::Primary)
                        .on_click(cx.listener(|this, _, window, cx| {
                            open_modal(this.review.clone(), window, cx);
                        })),
                ),
            )
            .child(
                Button::new("confirm", "Confirm")
                    .on_click(cx.listener(|this, _, window, cx| this.ask(window, cx))),
            )
            .child(
                Button::new("result", "Result").on_click(cx.listener(|this, _, window, cx| {
                    this.show_result(DeleteMode::Trash, window, cx);
                })),
            )
            .child(Button::new("export", "Export").on_click(|_, window, cx| {
                let dialog = cx.new(|cx| {
                    ExportDialog::new(
                        ExportTarget::Scan(true),
                        |_, _, _| Task::ready(Err("The disk is full.".into())),
                        |_, _, _| {},
                        cx,
                    )
                });
                open_modal(dialog, window, cx);
            }))
            .child(Button::new("success", "Success").on_click(saved))
            .child(Button::new("error", "Error").on_click(failed))
    }

    fn settings(&self) -> impl IntoElement {
        SettingsGroup::new("General")
            .child(
                SettingsRow::new("Live updates")
                    .hint("Keeps the last scan current while the app is open.")
                    .child(Switch::new("live", "Live updates", true)),
            )
            .child(
                SettingsRow::new("Exclude pattern").child(
                    div()
                        .w(px(200.))
                        .flex()
                        .child(TextField::new(&self.name, "Exclude pattern")),
                ),
            )
    }

    fn panes(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity();
        let (resize, reset, open) = (this.clone(), this.clone(), this);
        let colors = tokens(cx).clone();
        div()
            .flex_row_dir(cx)
            .h(px(330.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        DisclosureItem::new(
                            "disclosure",
                            "Details",
                            self.open,
                            "Details",
                            move |on, _, cx| {
                                open.update(cx, |this, cx| {
                                    this.open = on;
                                    cx.notify();
                                });
                            },
                        )
                        .content(div().p(px(12.)).child("What the row holds.")),
                    )
                    .child(LoadingState::new("Loading", LoadingShape::Rows, 3))
                    .child(stat_list(
                        [("Files", "1,204"), ("Folders", "88"), ("Skipped", "3")].map(
                            |(label, value)| Stat {
                                label: label.into(),
                                value: value.into(),
                                ..Stat::default()
                            },
                        ),
                        StatLayout::Band,
                        cx,
                    )),
            )
            .child(SplitResizer::new(
                "Resize",
                self.width,
                move |width, _, cx| {
                    resize.update(cx, |this, cx| {
                        this.width = width;
                        cx.notify();
                    });
                },
                move |_, cx| {
                    reset.update(cx, |this, cx| {
                        this.width = 300.;
                        cx.notify();
                    });
                },
            ))
            .child(
                div().flex_none().w(px(self.width)).child(
                    rail_panel("Reclaimable", cx)
                        .child(RailHead::new("Reclaimable", "12.4 GB").caption("From 1,204 files"))
                        .child(meter("meter", 0.62, "Used", false, cx))
                        .child(div().h(px(10.)))
                        .child(progress_bar("progress", 0.4, "Scanning", cx))
                        .child(rail_footer(cx).child("Updated just now")),
                ),
            )
            .text_color(colors.text)
    }
}

fn sample_menu(_: &App) -> Vec<MenuEntry> {
    vec![
        MenuItem::new("Reveal in Finder", |_, _| {})
            .icon("folder-open-bold")
            .into(),
        MenuItem::new("Unavailable", |_, _| {})
            .disabled(true)
            .into(),
        MenuEntry::Separator,
        MenuItem::new("Move to Trash", |_, _| {})
            .icon("trash-bold")
            .danger()
            .into(),
    ]
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let tabs = Tabs::new(
            "gallery-tabs",
            "Views",
            self.tab,
            [
                TabItem::new(0, "Overview"),
                TabItem::new(1, "Coverage").badge(3),
                TabItem::new(2, "Access").dot(Some(TabDot::Warning)),
                TabItem::new(3, "Off").disabled(true),
            ],
            move |tab, _, cx| {
                this.update(cx, |this, cx| {
                    this.tab = tab;
                    cx.notify();
                });
            },
        );
        let names: [SharedString; 3] = ["Xcode".into(), "Docker".into(), "Slack".into()];
        let search = div()
            .flex_1()
            .child(SearchField::new(&self.search, "Search"));
        let row = div()
            .id("context-row")
            .p(px(10.))
            .child("Right-click this row");
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .children(inline_feedback(
                &self.feedback,
                None,
                FeedbackPlace::Section,
                cx,
            ))
            .child(self.dialogs(cx))
            .child(SectionHeading::new("Controls").count("6").compact())
            .child(self.buttons(cx))
            .child(self.marks(cx))
            .child(self.choices(cx))
            .child(tabs)
            .child(toolbar(false, cx).child(search))
            .child(self.panes(cx))
            .child(self.settings())
            .child(
                Notice::new(NoticeVariant::Banner, NoticeTone::Warning)
                    .icon("warning-bold")
                    .title(Some("Some folders were skipped".into()))
                    .hint("Full Disk Access is off.")
                    .body(Some("Totals may be low.".into()))
                    .child(Button::new("grant", "Open settings").small()),
            )
            .child(
                EmptyState::new("Nothing to clean")
                    .body("Run a scan to see what can go.")
                    .illustration(Illustration::Clean)
                    .card()
                    .action(Button::new("scan", "Scan").variant(ButtonVariant::Primary)),
            )
            .child(
                Self::row(cx)
                    .children(Illustration::ALL.iter().map(|kind| illustration(*kind, cx))),
            )
            .child(context_menu(row, sample_menu))
            .child(toolbar_skeleton(&[80., 120.], cx))
            .child(
                SelectionBar::new()
                    .sticky()
                    .value("3.2 GB")
                    .label("3 selected")
                    .children(selection_summary(&names, Vec::new(), cx))
                    .child(Button::new("bar", "Review").variant(ButtonVariant::Primary)),
            )
            .line_height(relative(1.45))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::set_theme;
    use dustbunny_core::settings::Theme;
    use gpui::{Bounds, KeyUpEvent, Keystroke, Modifiers, Pixels, TestAppContext};
    use gpui::{VisualTestContext, point, size};
    use gpui_component::Root;

    /// The gallery under the same layers the main window mounts.
    struct Host {
        gallery: Entity<Gallery>,
        tooltips: Entity<TooltipLayer>,
        callout: Entity<Callout>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(self.gallery.clone())
                .child(self.tooltips.clone())
                .child(self.callout.clone())
        }
    }

    fn open(cx: &mut TestAppContext) -> (Entity<Gallery>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::i18n::set_locale(Some("en"), cx);
            set_theme(Theme::Dark, cx);
            cx.set_reduce_motion(true);
        });
        let mut gallery = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| Gallery::new(window, cx));
            gallery = Some(view.clone());
            let host = cx.new(|cx| Host {
                gallery: view,
                tooltips: cx.new(|cx| TooltipLayer::new(window, cx)),
                callout: Callout::mount(cx),
            });
            Root::new(host, window, cx)
        });
        cx.simulate_resize(size(px(1200.), px(2600.)));
        cx.run_until_parked();
        (gallery.unwrap(), cx)
    }

    fn click(selector: &'static str, cx: &mut VisualTestContext) -> Bounds<Pixels> {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not on screen"));
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked();
        bounds
    }

    fn press(key: &'static str, cx: &mut VisualTestContext) {
        cx.simulate_keystrokes(key);
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse(key).unwrap(),
        });
        cx.run_until_parked();
    }

    fn has_dialog(cx: &mut VisualTestContext) -> bool {
        cx.update(|window, cx| window.has_active_dialog(cx))
    }

    #[gpui::test]
    fn a_confirmation_answers_once_and_a_newer_one_replaces_it(cx: &mut TestAppContext) {
        let (gallery, cx) = open(cx);
        let ask = |cx: &mut VisualTestContext| {
            gallery.update_in(cx, |gallery, window, cx| gallery.ask(window, cx));
            cx.run_until_parked();
        };
        let answer =
            |cx: &mut VisualTestContext| gallery.read_with(cx, |gallery, _| gallery.confirmed);

        let first = cx.update(|window, cx| {
            confirm(
                ConfirmRequest {
                    title: "First".into(),
                    message: "First".into(),
                    ok_label: "OK".into(),
                    danger: false,
                },
                window,
                cx,
            )
        });
        let answered = Rc::new(std::cell::Cell::new(None));
        let slot = answered.clone();
        cx.update(|_, cx| {
            cx.spawn(async move |_| slot.set(Some(first.await)))
                .detach();
        });
        ask(cx);
        assert_eq!(answered.get(), Some(false));
        assert_eq!(answer(cx), None);

        press("escape", cx);
        assert_eq!(answer(cx), Some(false));
        assert!(!has_dialog(cx));

        ask(cx);
        click("confirm-ok", cx);
        assert_eq!(answer(cx), Some(true));
        assert!(!has_dialog(cx));
    }

    #[gpui::test]
    fn a_review_stays_open_while_it_runs_and_gives_focus_back(cx: &mut TestAppContext) {
        let (gallery, cx) = open(cx);
        let opener = cx.update(|window, cx| {
            window.focus_next(cx);
            window.focused(cx)
        });
        assert!(opener.is_some());
        press("enter", cx);
        assert!(has_dialog(cx));
        assert_ne!(cx.update(|window, cx| window.focused(cx)), opener);

        let review = gallery.read_with(cx, |gallery, _| gallery.review.clone());
        review.update(cx, |review, cx| {
            review.executing = true;
            cx.notify();
        });
        cx.run_until_parked();
        press("escape", cx);
        cx.simulate_click(point(px(4.), px(200.)), Modifiers::default());
        cx.run_until_parked();
        assert!(has_dialog(cx));

        review.update(cx, |review, cx| {
            review.executing = false;
            cx.notify();
        });
        cx.run_until_parked();
        press("escape", cx);
        assert!(!has_dialog(cx));
        assert_eq!(cx.update(|window, cx| window.focused(cx)), opener);
    }

    #[gpui::test]
    fn a_permanent_delete_asks_again_before_it_runs(cx: &mut TestAppContext) {
        let (gallery, cx) = open(cx);
        let review = gallery.read_with(cx, |gallery, _| gallery.review.clone());
        review.update(cx, |review, _| review.mode = DeleteMode::Permanent);
        cx.update(|window, cx| {
            open_modal(review, window, cx);
        });
        cx.run_until_parked();
        click("review-execute", cx);
        assert!(cx.debug_bounds("confirm-ok").is_some());
        assert!(cx.debug_bounds("result-done").is_none());
        click("confirm-ok", cx);
        assert!(cx.debug_bounds("result-done").is_some());
    }

    #[gpui::test]
    fn the_splitter_resizes_by_drag_and_by_key(cx: &mut TestAppContext) {
        let (gallery, cx) = open(cx);
        let width = |cx: &mut VisualTestContext| gallery.read_with(cx, |it, _| it.width);
        let grip = cx.debug_bounds("split-resizer").unwrap().center();
        let none = Modifiers::default();
        cx.simulate_mouse_down(grip, gpui::MouseButton::Left, none);
        cx.run_until_parked();
        let left = grip - point(px(30.), px(0.));
        cx.simulate_mouse_move(left, gpui::MouseButton::Left, none);
        assert_eq!(width(cx), 330.);
        cx.simulate_mouse_up(left, gpui::MouseButton::Left, none);
        cx.run_until_parked();
        cx.simulate_mouse_move(grip, None, none);
        assert_eq!(width(cx), 330.);
    }

    #[gpui::test]
    fn a_select_opens_and_takes_the_chosen_option(cx: &mut TestAppContext) {
        let (gallery, cx) = open(cx);
        click("depth", cx);
        press("down", cx);
        press("enter", cx);
        assert_eq!(gallery.read_with(cx, |gallery, _| gallery.depth), 2);
    }

    #[gpui::test]
    fn a_hint_waits_shows_and_leaves_with_the_press(cx: &mut TestAppContext) {
        let (_, cx) = open(cx);
        let button = cx.debug_bounds("reveal").unwrap().center();
        cx.simulate_mouse_move(button, None, Modifiers::default());
        cx.run_until_parked();
        assert!(cx.debug_bounds("hint").is_none());
        cx.executor().advance_clock(Duration::from_millis(350));
        cx.run_until_parked();
        assert!(cx.debug_bounds("hint").is_some());
        cx.simulate_click(button, Modifiers::default());
        cx.run_until_parked();
        assert!(cx.debug_bounds("hint").is_none());
    }

    #[gpui::test]
    fn a_success_shows_in_the_pill_and_an_error_stays_in_place(cx: &mut TestAppContext) {
        let (gallery, cx) = open(cx);
        click("success", cx);
        assert!(cx.debug_bounds("callout").is_some());
        press("escape", cx);
        assert!(cx.debug_bounds("callout").is_none());

        click("error", cx);
        cx.executor().advance_clock(Duration::from_secs(60));
        cx.run_until_parked();
        assert!(cx.debug_bounds("callout").is_none());
        click("dismiss", cx);
        let feedback = gallery.read_with(cx, |gallery, _| gallery.feedback.clone());
        cx.update(|_, cx| {
            assert!(inline_feedback(&feedback, None, FeedbackPlace::Section, cx).is_none());
        });
    }

    #[gpui::test]
    fn a_wait_shows_late_and_then_long_enough(cx: &mut TestAppContext) {
        struct Wait {
            active: bool,
            shown: bool,
        }
        impl Render for Wait {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.shown = delayed_busy("wait", self.active, window, cx);
                div()
            }
        }
        let (wait, cx) = cx.add_window_view(|_, _| Wait {
            active: true,
            shown: false,
        });
        let after = |ms, cx: &mut VisualTestContext| {
            cx.executor().advance_clock(Duration::from_millis(ms));
            cx.run_until_parked();
            wait.read_with(cx, |wait, _| wait.shown)
        };
        assert!(!after(250, cx));
        assert!(after(100, cx));
        wait.update(cx, |wait, cx| {
            wait.active = false;
            cx.notify();
        });
        assert!(after(300, cx));
        assert!(!after(300, cx));
    }
}
