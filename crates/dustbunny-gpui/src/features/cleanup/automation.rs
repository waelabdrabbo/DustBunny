//! Scans on a schedule, and rules that move old files to the Trash.

use super::domains::labelled_check;
use super::removal::{failures, show_result};
use crate::components::{
    Button, ButtonVariant, Checkbox, CleanupSummary, ConfirmRequest, EmptyState, Feedback,
    FeedbackPlace, FeedbackTone, FormField, IconButton, Illustration, Message, Notice, NoticeTone,
    NoticeVariant, RowMarkSize, Select, SelectOption, TagTone, TextField, confirm, cut_text,
    hover_actions, icon, inline_feedback, row_mark, size_figure, spinner, tag,
};
use crate::format::{ago, bytes, compact_path, count, ltr};
use crate::i18n::{t, t_with};
use crate::services::automation::{hygiene_rule_preview, hygiene_rule_run, scheduled_scan_run_now};
use crate::services::{ApiError, ApiResult};
use crate::store::{call, failed, pick, remove, services, settings, store};
use crate::theme::{FS_BODY, FS_META, FS_MICRO, RADIUS_MD, RADIUS_SM, tokens};
use dustbunny_core::automation::{
    HygieneRule, HygieneRulePreview, HygieneRuleRunResult, RuleAction,
};
use dustbunny_core::settings::{DeleteMode, Settings};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, Div, Entity, FontWeight,
    IntoElement, ParentElement as _, Render, Role, SharedString, Subscription, Window, div,
    prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::scroll::ScrollableElement as _;
use std::time::{SystemTime, UNIX_EPOCH};

const SETTINGS: &str = "automation-settings";
const SCHEDULE: &str = "automation-schedule";
const RULES: &str = "automation-rules";
const PREVIEWED: usize = 12;

/// "dmg, .PKG" as the endings a rule compares with.
fn extensions(text: &str) -> Vec<String> {
    text.split(',')
        .map(|part| {
            let part = part.trim();
            part.strip_prefix('.').unwrap_or(part).to_lowercase()
        })
        .filter(|part| !part.is_empty())
        .collect()
}

/// The digits a number field starts with, or 0.
fn leading<T: std::str::FromStr + Default>(text: &str) -> T {
    let text = text.trim();
    let end = text.find(|it: char| !it.is_ascii_digit());
    text[..end.unwrap_or(text.len())]
        .parse()
        .unwrap_or_default()
}

pub struct AutomationView {
    name: Entity<InputState>,
    folder: Entity<InputState>,
    min_age: Entity<InputState>,
    min_size: Entity<InputState>,
    extensions: Entity<InputState>,
    action: RuleAction,
    recursive: bool,
    preview: Option<HygieneRulePreview>,
    saving: bool,
    scanning: bool,
    previewing: Option<String>,
    running: Option<String>,
    feedback: Entity<Feedback>,
    _subscriptions: [Subscription; 3],
}

impl AutomationView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let words = [
            "cleanup.ruleNamePlaceholder",
            "cleanup.ruleFolderPlaceholder",
        ]
        .map(|key| t(cx, key));
        let mut field = |placeholder: SharedString, value: &'static str| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        let name = field(words[0].clone(), "");
        let folder = field(words[1].clone(), "");
        let min_age = field("30".into(), "30");
        let min_size = field("0".into(), "0");
        let extensions = field("dmg, pkg, zip".into(), "dmg, pkg, zip");
        let feedback = cx.new(|_| Feedback::default());
        Self {
            action: RuleAction::Trash,
            recursive: false,
            preview: None,
            saving: false,
            scanning: false,
            previewing: None,
            running: None,
            _subscriptions: [
                cx.observe(&store(cx), |_, _, cx| cx.notify()),
                cx.observe(&feedback, |_, _, cx| cx.notify()),
                cx.subscribe(&folder, |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }),
            ],
            name,
            folder,
            min_age,
            min_size,
            extensions,
            feedback,
        }
    }

    fn tell(&self, slot: &'static str, message: Message, cx: &mut Context<Self>) {
        self.feedback.update(cx, |feedback, cx| {
            feedback.notify(Some(slot.into()), message, cx);
        });
    }

    fn fail(&self, slot: &'static str, error: ApiError, cx: &mut Context<Self>) {
        self.tell(slot, failed(t(cx, "errors.generic"), error.message), cx);
    }

    fn slot(&self, slot: &'static str, cx: &App) -> Option<AnyElement> {
        inline_feedback(
            &self.feedback,
            Some(slot.into()),
            FeedbackPlace::Section,
            cx,
        )
    }

    fn save(
        &mut self,
        change: impl FnOnce(&mut Settings) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.saving = true;
        cx.notify();
        let saved = store(cx).update(cx, |store, cx| store.change_settings(change, cx));
        cx.spawn(async move |this, cx| {
            let saved = saved.await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                if let Err(error) = saved {
                    this.fail(SETTINGS, error, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn scan_now(&mut self, cx: &mut Context<Self>) {
        self.scanning = true;
        cx.notify();
        call(cx, scheduled_scan_run_now, |this, result, cx| {
            this.scanning = false;
            match result {
                Ok(_) => {
                    let message = Message::new(FeedbackTone::Success)
                        .title(t(cx, "cleanup.scheduledScanRanTitle"))
                        .text(t(cx, "cleanup.scheduledScanRanBody"));
                    this.tell(SCHEDULE, message, cx);
                    this.refresh_store(cx);
                }
                Err(error) => this.fail(SCHEDULE, error, cx),
            }
            cx.notify();
        });
    }

    /// A run stamps the settings and adds to the history.
    fn refresh_store(&self, cx: &mut Context<Self>) {
        let saved = services(cx).settings();
        store(cx).update(cx, |store, cx| {
            store.settings = saved;
            store.load_history(cx);
            cx.notify();
        });
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = pick(t(cx, "common.chooseFolder"), true, cx);
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Some(folder)) => this.folder.update(cx, |input, cx| {
                    input.set_value(folder.display().to_string(), window, cx);
                }),
                Ok(None) => {}
                Err(error) => this.fail(RULES, error.into(), cx),
            });
        })
        .detach();
    }

    fn add_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let folder = read(&self.folder);
        if folder.is_empty() {
            return;
        }
        let name = Some(read(&self.name)).filter(|name| !name.is_empty());
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let rule = HygieneRule {
            id: format!("rule-{}", now.map_or(0, |now| now.as_millis())),
            name: name.unwrap_or_else(|| compact_path(&folder, 32)),
            enabled: true,
            min_age_days: leading(&read(&self.min_age)),
            min_size_mb: leading(&read(&self.min_size)),
            extensions: extensions(&read(&self.extensions)),
            folder,
            name_pattern: None,
            recursive: self.recursive,
            action: self.action,
            last_run_at: None,
        };
        self.save(move |settings| settings.hygiene_rules.push(rule), cx);
        for input in [&self.name, &self.folder] {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    fn preview_rule(&mut self, rule: HygieneRule, cx: &mut Context<Self>) {
        self.previewing = Some(rule.id.clone());
        cx.notify();
        call(
            cx,
            move |app| hygiene_rule_preview(app, rule),
            |this, result, cx| {
                this.previewing = None;
                match result {
                    Ok(preview) => this.preview = Some(preview),
                    Err(error) => this.fail(RULES, error, cx),
                }
                cx.notify();
            },
        );
    }

    fn ask_run(&mut self, rule: HygieneRule, window: &mut Window, cx: &mut Context<Self>) {
        let folder = compact_path(&rule.folder, 48);
        let request = ConfirmRequest {
            title: t(cx, "cleanup.confirmRunRuleTitle"),
            message: t_with(
                cx,
                "cleanup.confirmRunRuleBody",
                &[("name", &rule.name), ("folder", &folder)],
            ),
            ok_label: t(cx, "cleanup.runRuleNow"),
            danger: false,
        };
        let answer = confirm(request, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.run_rule(rule, window.window_handle(), cx);
                });
            }
        })
        .detach();
    }

    fn run_rule(&mut self, rule: HygieneRule, window: AnyWindowHandle, cx: &mut Context<Self>) {
        if self.running.is_some() {
            return;
        }
        self.running = Some(rule.id.clone());
        cx.notify();
        remove(
            cx,
            move |app| hygiene_rule_run(app, rule, false),
            move |this, result, cx| this.ran(result, window, cx),
        );
    }

    fn ran(
        &mut self,
        result: ApiResult<HygieneRuleRunResult>,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        self.running = None;
        cx.notify();
        let result = match result {
            Ok(result) => result,
            Err(error) => return self.fail(RULES, error, cx),
        };
        self.preview = None;
        self.refresh_store(cx);
        let title = t(cx, "cleanup.hygieneRuleRanTitle");
        if result.trashed == 0 && result.failed == 0 {
            let text = t_with(
                cx,
                "cleanup.hygieneRuleRanBody",
                &[("count", &count(0)), ("size", &bytes(result.bytes))],
            );
            let message = Message::new(FeedbackTone::Success).title(title).text(text);
            self.tell(RULES, message, cx);
            return;
        }
        let mut summary = CleanupSummary::new(
            DeleteMode::Trash,
            result.trashed as u64,
            result.failed as u64,
            result.bytes,
        );
        summary.title = Some(title);
        summary.errors = failures(result.errors);
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                show_result(summary, None, window, cx);
            });
        });
    }

    fn ask_delete(&mut self, rule: &HygieneRule, window: &mut Window, cx: &mut Context<Self>) {
        let request = ConfirmRequest {
            title: t(cx, "cleanup.confirmDeleteRuleTitle"),
            message: t_with(cx, "cleanup.confirmDeleteRuleBody", &[("name", &rule.name)]),
            ok_label: t(cx, "cleanup.deleteRule"),
            danger: true,
        };
        let answer = confirm(request, window, cx);
        let id = rule.id.clone();
        cx.spawn(async move |this, cx| {
            if answer.await {
                let _ = this.update(cx, |this, cx| {
                    this.save(
                        move |settings| settings.hygiene_rules.retain(|rule| rule.id != id),
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    fn schedule_card(&self, cx: &mut Context<Self>) -> Div {
        let schedule = settings(cx).scheduled_scan.clone();
        let (enable, cadence) = (cx.weak_entity(), cx.weak_entity());
        let muted = tokens(cx).muted;
        let cadences = [
            (24, "cleanup.cadenceDaily"),
            (72, "cleanup.cadenceEvery3Days"),
            (168, "cleanup.cadenceWeekly"),
            (720, "cleanup.cadenceMonthly"),
        ];
        let label = t(cx, "cleanup.scheduledScanCadence");
        card(cx)
            .child(
                card_head("calendar-blank-bold", "cleanup.scheduledScan", cx).child(
                    Button::new("scan-now", t(cx, "cleanup.runScanNow"))
                        .variant(ButtonVariant::Ghost)
                        .small()
                        .loading(self.scanning)
                        .on_click(cx.listener(|this, _, _, cx| this.scan_now(cx))),
                ),
            )
            .children(self.slot(SCHEDULE, cx))
            .child(
                div()
                    .flex_row_dir(cx)
                    .flex_wrap()
                    .items_center()
                    .gap(px(16.))
                    .child(labelled_check(
                        "schedule-enabled",
                        t(cx, "cleanup.scheduledScanEnable"),
                        schedule.enabled,
                        move |on, cx| {
                            let _ = enable.update(cx, |this, cx| {
                                this.save(move |it| it.scheduled_scan.enabled = on, cx);
                            });
                        },
                        cx,
                    ))
                    .child(
                        div()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(8.))
                            .text_size(FS_META)
                            .text_color(muted)
                            .child(label.clone())
                            .child(div().child(Select::new(
                                "cadence",
                                label,
                                schedule.interval_hours,
                                cadences.map(|(hours, key)| SelectOption::new(hours, t(cx, key))),
                                move |hours, _, cx| {
                                    let _ = cadence.update(cx, |this, cx| {
                                        this.save(
                                            move |it| it.scheduled_scan.interval_hours = hours,
                                            cx,
                                        );
                                    });
                                },
                            ))),
                    )
                    .children(schedule.last_run_at.map(|at| {
                        let when = ago(at, cx);
                        detail(t_with(cx, "cleanup.lastRan", &[("when", &when)]), cx)
                    })),
            )
    }

    fn builder(&self, cx: &mut Context<Self>) -> Div {
        let (action, recursive) = (cx.weak_entity(), cx.weak_entity());
        let field = |input: &Entity<InputState>, key: &str| {
            let label = t(cx, key);
            FormField::new(label.clone()).child(TextField::new(input, label))
        };
        let part = |grow: f32, field: FormField| {
            div()
                .flex_basis(px(0.))
                .map(|mut this| {
                    this.style().flex_grow = Some(grow);
                    this
                })
                .min_w_0()
                .child(field)
        };
        let row = || div().flex_row_dir(cx).items_end().gap(px(12.));
        let choices = [
            SelectOption::new(RuleAction::Trash, t(cx, "cleanup.moveToTrash")),
            SelectOption::new(RuleAction::PreviewOnly, t(cx, "cleanup.rulePreviewOnly")),
        ];
        let label = t(cx, "cleanup.ruleActionLabel");
        let select = Select::new(
            "rule-action",
            label.clone(),
            self.action,
            choices,
            move |choice, _, cx| {
                let _ = action.update(cx, |this, cx| {
                    this.action = choice;
                    cx.notify();
                });
            },
        );
        let empty = self.folder.read(cx).value().trim().is_empty();
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .py(px(4.))
            .child(
                row()
                    .child(part(1., field(&self.name, "cleanup.ruleNameLabel")))
                    .child(part(
                        1.4,
                        field(&self.folder, "cleanup.ruleFolderLabel").child(
                            IconButton::new(
                                "pick-folder",
                                "folder-open-bold",
                                t(cx, "common.chooseFolder"),
                            )
                            .small()
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.choose_folder(window, cx);
                                },
                            )),
                        ),
                    )),
            )
            .child(
                row()
                    .child(part(0.75, field(&self.min_age, "cleanup.ruleMinAgeLabel")))
                    .child(part(
                        0.75,
                        field(&self.min_size, "cleanup.ruleMinSizeLabel"),
                    ))
                    .child(part(
                        1.3,
                        field(&self.extensions, "cleanup.ruleExtensionsLabel"),
                    ))
                    .child(part(
                        1.,
                        FormField::new(label).child(div().flex_1().child(select)),
                    )),
            )
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .pt(px(4.))
                    .child(labelled_check(
                        "recursive",
                        t(cx, "cleanup.ruleRecursive"),
                        self.recursive,
                        move |on, cx| {
                            let _ = recursive.update(cx, |this, cx| {
                                this.recursive = on;
                                cx.notify();
                            });
                        },
                        cx,
                    ))
                    .child(
                        Button::new("add-rule", t(cx, "cleanup.addRule"))
                            .variant(ButtonVariant::Primary)
                            .small()
                            .disabled(empty || self.saving)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_rule(window, cx);
                            })),
                    ),
            )
    }

    fn rule_row(
        &self,
        rule: &HygieneRule,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let (this, id) = (cx.weak_entity(), rule.id.clone());
        let trashes = rule.action == RuleAction::Trash;
        let previewing = self.previewing.as_ref() == Some(&rule.id);
        let running = self.running.as_ref() == Some(&rule.id);
        let busy = self.previewing.is_some() || self.running.is_some();
        let turning = || {
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.))
                .child(spinner(px(12.), colors.muted))
                .into_any_element()
        };
        let (previewed, run, deleted) = (rule.clone(), rule.clone(), rule.clone());
        let preview = if previewing {
            turning()
        } else {
            IconButton::new("preview", "eye-bold", t(cx, "cleanup.previewRule"))
                .small()
                .disabled(busy)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.preview_rule(previewed.clone(), cx);
                }))
                .into_any_element()
        };
        let run = trashes.then(|| {
            if running {
                return turning();
            }
            IconButton::new("run", "play-bold", t(cx, "cleanup.runRuleNow"))
                .small()
                .disabled(busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.ask_run(run.clone(), window, cx);
                }))
                .into_any_element()
        });
        let kinds = if rule.extensions.is_empty() {
            "*".to_owned()
        } else {
            rule.extensions.join(", ")
        };
        let summary = t_with(
            cx,
            "cleanup.ruleSummary",
            &[
                ("days", &rule.min_age_days.to_string()),
                ("mb", &rule.min_size_mb.to_string()),
                ("exts", &kinds),
            ],
        );
        let (kind, tone) = if trashes {
            ("cleanup.moveToTrash", TagTone::Live)
        } else {
            ("cleanup.rulePreviewOnly", TagTone::Quiet)
        };
        div()
            .id(SharedString::from(rule.id.clone()))
            .role(Role::ListItem)
            .group("rule-row")
            .flex_row_dir(cx)
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .py(px(8.))
            .rounded(RADIUS_SM)
            .hover(|style| style.bg(colors.row_hover))
            .child(
                Checkbox::new("enabled", rule.name.clone(), rule.enabled).on_change(
                    move |on, _, cx| {
                        let id = id.clone();
                        let _ = this.update(cx, |this, cx| {
                            this.save(
                                move |settings| {
                                    let mut rules = settings.hygiene_rules.iter_mut();
                                    if let Some(rule) = rules.find(|rule| rule.id == id) {
                                        rule.enabled = on;
                                    }
                                },
                                cx,
                            );
                        });
                    },
                ),
            )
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
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.))
                            .text_size(FS_BODY)
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(rule.name.clone()),
                            )
                            .child(tag(t(cx, kind), tone, cx)),
                    )
                    .child(
                        cut_text(
                            "folder",
                            ltr(compact_path(&rule.folder, 72)),
                            ltr(&rule.folder),
                        )
                        .text_size(FS_MICRO)
                        .text_color(tokens(cx).muted),
                    )
                    .child(detail(summary, cx)),
            )
            .child(
                hover_actions("actions", "rule-row", previewing || running, window, cx)
                    .child(preview)
                    .children(run)
                    .child(
                        IconButton::new("delete", "trash-bold", t(cx, "cleanup.deleteRule"))
                            .small()
                            .disabled(self.saving || running)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.ask_delete(&deleted, window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn matched(&self, preview: &HygieneRulePreview, cx: &App) -> Div {
        let text = t_with(
            cx,
            "cleanup.rulePreviewSummary",
            &[
                ("name", &preview.rule_name),
                ("count", &count(preview.matched_items.len() as u64)),
                ("size", &bytes(preview.total_bytes)),
            ],
        );
        let shown = preview.matched_items.iter().take(PREVIEWED);
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .pt(px(8.))
            .child(Notice::new(NoticeVariant::Note, NoticeTone::Neutral).body(Some(text)))
            .children(shown.map(|item| {
                let days = t_with(
                    cx,
                    "cleanup.daysCount",
                    &[("count", &item.age_days.to_string())],
                );
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .px(px(8.))
                    .py(px(4.))
                    .text_size(FS_META)
                    .child(cut_text(
                        SharedString::from(item.path.clone()),
                        item.name.clone(),
                        item.name.clone(),
                    ))
                    .child(size_figure(bytes(item.bytes), Some(days), false, cx))
            }))
    }
}

fn card(cx: &App) -> Div {
    let colors = tokens(cx);
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(16.))
        .rounded(RADIUS_MD)
        .bg(colors.surface)
        .shadow(colors.shadow_card.clone())
}

fn detail(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(FS_MICRO)
        .text_color(tokens(cx).muted)
        .child(text.into())
}

/// `key` is the shared start of the `…Title` and `…Body` words.
fn card_head(glyph: &'static str, key: &str, cx: &App) -> Div {
    div()
        .flex_row_dir(cx)
        .items_center()
        .justify_between()
        .gap(px(12.))
        .child(
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(10.))
                .min_w_0()
                .child(row_mark(
                    icon(glyph, px(15.), tokens(cx).muted),
                    RowMarkSize::Bare,
                    cx,
                ))
                .child(
                    div()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(t(cx, &format!("{key}Title"))),
                        )
                        .child(detail(t(cx, &format!("{key}Body")), cx)),
                ),
        )
}

impl Render for AutomationView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rules = settings(cx).hygiene_rules.clone();
        let rows: Vec<_> = rules
            .iter()
            .map(|rule| self.rule_row(rule, window, cx))
            .collect();
        let empty = rows.is_empty();
        let preview = self.preview.as_ref();
        let list = if empty {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .justify_center()
                .rounded(RADIUS_MD)
                .bg(tokens(cx).control_bg)
                .child(
                    EmptyState::new(t(cx, "cleanup.hygieneRulesEmptyTitle"))
                        .illustration(Illustration::Rules)
                        .bare()
                        .body(t(cx, "cleanup.hygieneRulesEmptyBody")),
                )
                .into_any_element()
        } else {
            div()
                .id("hygiene-rules-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .children(rows)
                        .children(preview.map(|preview| self.matched(preview, cx))),
                )
                .into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .children(self.slot(SETTINGS, cx))
            .child(self.schedule_card(cx))
            .child(
                card(cx)
                    .flex_1()
                    .min_h_0()
                    .child(card_head(
                        "arrow-counter-clockwise-bold",
                        "cleanup.hygieneRules",
                        cx,
                    ))
                    .children(self.slot(RULES, cx))
                    .child(self.builder(cx))
                    .child(list)
                    .when(empty, |this| {
                        this.children(preview.map(|preview| self.matched(preview, cx)))
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_reads_what_was_typed() {
        assert_eq!(extensions(" dmg, .PKG,, zip "), ["dmg", "pkg", "zip"]);
        assert!(extensions(" , ").is_empty());
        assert_eq!(leading::<u32>("30 days"), 30);
        assert_eq!(leading::<u32>("-4"), 0);
        assert_eq!(leading::<u64>(""), 0);
    }
}
