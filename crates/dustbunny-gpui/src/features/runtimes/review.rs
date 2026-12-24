use super::marks::{item_title, runtime_mark};
use super::panel::command;
use crate::chrome::TITLEBAR_HEIGHT;
use crate::components::{
    Button, ButtonVariant, CleanupFailure, CleanupSummary, Collapse, ConfirmRequest, DIALOG_LG,
    DialogFrame, DisclosureChevron, Feedback, FeedbackPlace, FeedbackTone, InlineLoading, Message,
    Modal, ReviewSummary, confirm, control, delete_mode_field, dialog_actions, dialog_content,
    form_error, icon, inline_feedback, mode_label, open_modal, review_error, review_ledger,
    review_summary, review_warning, safety_dot, spinner,
};
use crate::features::cleanup::{safety_name, show_result};
use crate::features::parts::{mark_stack, path_text};
use crate::format::{bytes, count, ltr};
use crate::i18n::{t, t_count, t_with};
use crate::services::runtimes::{runtimes_execute, runtimes_plan};
use crate::services::{ApiResult, Event};
use crate::store::{Loaded, load, remove, settings, store};
use crate::theme::{FONT_MONO, FS_META, FS_MICRO, RADIUS_SM, tokens};
use dustbunny_core::runtimes::{
    RuntimeExecuteResult, RuntimeItemKind, RuntimeKind, RuntimePlan, RuntimePlanStep,
    RuntimeStepPhase,
};
use dustbunny_core::settings::DeleteMode;
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, Div, Entity, FontWeight,
    IntoElement, ParentElement as _, Render, Role, SharedString, Subscription, Window, div,
    prelude::*, px,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use gpui_component::scroll::ScrollableElement as _;
use std::collections::{HashMap, HashSet};

const DONE: &str = "runtimes.removal";
const STACKED: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StepState {
    Pending,
    Running,
    Done,
    Failed,
}

/// Every step of a cleanup exactly as it will run, and how each one went.
pub struct RuntimeReview {
    ids: Vec<String>,
    inventory: u64,
    plan: Loaded<RuntimePlan>,
    states: HashMap<String, StepState>,
    outputs: HashMap<String, String>,
    opened: HashSet<String>,
    errors: Vec<String>,
    mode: DeleteMode,
    running: bool,
    finished: bool,
    feedback: Entity<Feedback>,
    _subscriptions: [Subscription; 2],
}

fn has_files(plan: &RuntimePlan) -> bool {
    plan.steps.iter().any(|step| !step.paths.is_empty())
}

impl RuntimeReview {
    pub fn open(ids: Vec<String>, inventory: u64, window: &mut Window, cx: &mut App) {
        let review = cx.new(|cx| {
            let feedback = cx.new(|_| Feedback::default());
            let mut this = Self {
                ids,
                inventory,
                plan: Loaded::default(),
                states: HashMap::new(),
                outputs: HashMap::new(),
                opened: HashSet::new(),
                errors: Vec::new(),
                mode: settings(cx).delete_mode,
                running: false,
                finished: false,
                _subscriptions: [
                    cx.observe(&feedback, |_, _, cx| cx.notify()),
                    cx.subscribe(&store(cx), |this: &mut Self, _, event, cx| {
                        this.heard(event, cx);
                    }),
                ],
                feedback,
            };
            this.prepare(cx);
            this
        });
        open_modal(review, window, cx);
    }

    fn prepare(&mut self, cx: &mut Context<Self>) {
        self.plan.reset();
        let ids = self.ids.clone();
        load(
            self,
            |this| &mut this.plan,
            cx,
            move |app| runtimes_plan(app, ids),
        );
        cx.notify();
    }

    fn heard(&mut self, event: &Event, cx: &mut Context<Self>) {
        let Event::RuntimesProgress(progress) = event else {
            return;
        };
        if self.plan.data.as_ref().map(|plan| &plan.token) != Some(&progress.token) {
            return;
        }
        let state = match (&progress.phase, progress.ok) {
            (RuntimeStepPhase::Started, _) => StepState::Running,
            (RuntimeStepPhase::Finished, Some(true)) => StepState::Done,
            (RuntimeStepPhase::Finished, _) => StepState::Failed,
        };
        self.states.insert(progress.id.clone(), state);
        cx.notify();
    }

    fn execute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = self.plan.data.clone() else {
            return;
        };
        if self.running || self.finished {
            return;
        }
        let permanent = has_files(&plan) && self.mode == DeleteMode::Permanent;
        if !permanent {
            self.run(window.window_handle(), cx);
            return;
        }
        let request = ConfirmRequest {
            title: t(cx, "cleanup.confirmPermanentTitle"),
            message: t_count(
                cx,
                "cleanup.confirmPermanentBody",
                plan.steps.len() as u64,
                &[("size", &bytes(plan.total_bytes))],
            ),
            ok_label: t(cx, "cleanup.deletePermanently"),
            danger: true,
        };
        let answer = confirm(request, window, cx);
        let window = window.window_handle();
        cx.spawn(async move |this, cx| {
            if answer.await {
                let _ = this.update(cx, |this, cx| this.run(window, cx));
            }
        })
        .detach();
    }

    fn run(&mut self, window: AnyWindowHandle, cx: &mut Context<Self>) {
        let Some(plan) = self.plan.data.clone().filter(|_| !self.running) else {
            return;
        };
        self.running = true;
        self.errors.clear();
        self.states = plan
            .steps
            .iter()
            .map(|step| (step.id.clone(), StepState::Pending))
            .collect();
        cx.notify();
        let permanent = has_files(&plan) && self.mode == DeleteMode::Permanent;
        let (mode, confirmed) = if permanent {
            (Some(DeleteMode::Permanent), Some(true))
        } else {
            (None, None)
        };
        let token = plan.token.clone();
        // Held so the run is reported even when nothing else keeps it.
        let held = cx.entity();
        remove(
            cx,
            move |app| runtimes_execute(app, token, mode, confirmed),
            move |this, result, cx| {
                let _ = &held;
                this.ended(result, window, cx);
            },
        );
    }

    fn ended(
        &mut self,
        result: ApiResult<RuntimeExecuteResult>,
        window: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) {
        self.running = false;
        cx.notify();
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                self.errors = vec![error.message];
                return;
            }
        };
        store(cx).update(cx, |store, cx| store.load_runtimes(cx));
        self.outputs = result
            .steps
            .iter()
            .filter_map(|step| Some((step.id.clone(), step.output.clone()?)))
            .filter(|(_, output)| !output.is_empty())
            .collect();
        let failures = result.steps.iter().filter(|step| !step.ok);
        let (removed, failed) = (result.removed as u64, result.failed as u64);
        if self.outputs.is_empty() {
            let trashed = result.trashed_bytes > 0;
            let mode = if trashed {
                DeleteMode::Trash
            } else {
                DeleteMode::Permanent
            };
            let mut summary = CleanupSummary::new(mode, removed, failed, result.bytes);
            summary.title = Some(t(cx, "runtimes.resultTitle"));
            summary.before_bytes = self.inventory;
            summary.show_trash = Some(trashed);
            summary.errors = failures
                .map(|step| CleanupFailure {
                    path: step.id.clone(),
                    message: match &step.message {
                        Some(message) => message.clone().into(),
                        None => t(cx, "errors.generic"),
                    },
                })
                .collect();
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    window.close_dialog(cx);
                    show_result(summary, None, window, cx);
                });
            });
            return;
        }
        self.finished = true;
        self.errors = failures.filter_map(|step| step.message.clone()).collect();
        let size = bytes(result.bytes);
        let mut text =
            t_count(cx, "runtimes.resultMessage", removed, &[("size", &size)]).to_string();
        if failed > 0 {
            text = format!(
                "{text} · {}",
                t_count(cx, "cleanup.resultFailed", failed, &[])
            );
        }
        let tone = match (removed, failed) {
            (_, 0) => FeedbackTone::Success,
            (0, _) => FeedbackTone::Error,
            _ => FeedbackTone::Warning,
        };
        let message = Message::new(tone)
            .title(t(cx, "runtimes.resultTitle"))
            .text(text);
        self.feedback.update(cx, |feedback, cx| {
            feedback.notify(Some(DONE.into()), message, cx);
        });
    }

    fn summary(&self, plan: &RuntimePlan, cx: &App) -> Div {
        let mut runtimes: Vec<RuntimeKind> = Vec::new();
        for step in &plan.steps {
            if !runtimes.contains(&step.runtime) {
                runtimes.push(step.runtime);
            }
        }
        let marks = runtimes.iter().take(STACKED);
        let marks = marks.map(|runtime| runtime_mark(*runtime, cx).into_any_element());
        let steps = plan.steps.len() as u64;
        let commands = plan.steps.iter().filter(|it| it.command.is_some()).count() as u64;
        let files = steps - commands;
        let subtitle = match (commands, files) {
            (1.., 1..) => t_with(
                cx,
                "runtimes.summaryMixed",
                &[("commands", &count(commands)), ("files", &count(files))],
            ),
            (1.., 0) => t(cx, "runtimes.summaryCommands"),
            _ => t(cx, "runtimes.summaryFiles"),
        };
        let destination = if !has_files(plan) {
            t(cx, "runtimes.summaryToolManaged")
        } else if commands > 0 && self.mode == DeleteMode::Trash {
            t(cx, "runtimes.summaryMixedDestination")
        } else {
            mode_label(self.mode, cx)
        };
        let summary = ReviewSummary {
            label: None,
            visual: mark_stack(marks.collect(), runtimes.len(), cx),
            title: t_count(
                cx,
                "runtimes.stepCount",
                steps,
                &[("formatted", &count(steps))],
            ),
            subtitle: Some(subtitle),
            value: Some(bytes(plan.total_bytes).into()),
            meta: Some(destination),
        };
        review_summary(summary, cx)
    }

    fn step(&self, step: &RuntimePlanStep, cx: &mut Context<Self>) -> AnyElement {
        let colors = tokens(cx).clone();
        let state = match self.states.get(&step.id) {
            Some(StepState::Running) => spinner(px(14.), colors.muted).into_any_element(),
            Some(StepState::Done) => {
                icon("check-circle-bold", px(14.), colors.positive).into_any_element()
            }
            Some(StepState::Failed) => {
                icon("x-circle-bold", px(14.), colors.negative).into_any_element()
            }
            Some(StepState::Pending) => {
                icon("circle-bold", px(14.), colors.muted).into_any_element()
            }
            None => safety_dot(safety_name(step.safety), cx).into_any_element(),
        };
        let title = item_title(step.kind, &step.name, cx);
        let title = match step.kind {
            RuntimeItemKind::Model | RuntimeItemKind::Dataset => ltr(&title).into(),
            _ => title,
        };
        let action = div()
            .flex_row_dir(cx)
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .text_size(FS_MICRO)
            .text_color(colors.muted);
        let action =
            match &step.command {
                Some(line) => action
                    .child(icon("terminal-bold", px(13.), colors.muted))
                    .child(t(cx, "runtimes.willRun"))
                    .child(command(line, cx)),
                None => {
                    let key = match self.mode {
                        DeleteMode::Permanent => "runtimes.willDelete",
                        DeleteMode::Trash => "runtimes.willTrash",
                    };
                    action
                        .child(
                            div()
                                .w_full()
                                .child(t_count(cx, key, step.paths.len() as u64, &[])),
                        )
                        .children(step.paths.iter().enumerate().map(|(index, path)| {
                            div().id(index).w_full().child(path_text(path, 88))
                        }))
                }
            };
        let output = self.outputs.get(&step.id).map(|output| {
            let (open, id) = (self.opened.contains(&step.id), step.id.clone());
            div()
                .child(
                    control("output", None, cx)
                        .aria_expanded(open)
                        .flex_row_dir(cx)
                        .items_center()
                        .gap(px(4.))
                        .py(px(2.))
                        .text_size(FS_MICRO)
                        .text_color(colors.muted)
                        .hover(|style| style.text_color(colors.text))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.opened.remove(&id) {
                                this.opened.insert(id.clone());
                            }
                            cx.notify();
                        }))
                        .child(DisclosureChevron::new(open).leading().size(12.))
                        .child(t(cx, "runtimes.stepOutputLabel")),
                )
                .child(Collapse::new(
                    "output-text",
                    open,
                    div()
                        .p(px(8.))
                        .rounded(RADIUS_SM)
                        .bg(colors.surface_sunken)
                        .text_size(FS_MICRO)
                        .font_family(FONT_MONO)
                        .child(output.trim_end().to_owned()),
                ))
        });
        div()
            .id(SharedString::from(step.id.clone()))
            .role(Role::ListItem)
            .flex_none()
            .flex_row_dir(cx)
            .items_start()
            .gap(px(10.))
            .p(px(8.))
            .rounded(RADIUS_SM)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(16.))
                    .h(px(18.))
                    .child(state),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(8.))
                            .child(runtime_mark(step.runtime, cx))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(title),
                            ),
                    )
                    .child(action)
                    .children(output),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(FS_META)
                    .font_weight(FontWeight::MEDIUM)
                    .child(bytes(step.bytes)),
            )
            .into_any_element()
    }
}

impl Modal for RuntimeReview {
    fn frame(&self, window: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t(cx, "runtimes.reviewTitle"));
        frame.description = Some(t(cx, "runtimes.reviewExplanation"));
        frame.width = DIALOG_LG;
        let room = window.viewport_size().height - TITLEBAR_HEIGHT - px(48.);
        frame.height = Some(room.min(px(560.)));
        frame.busy = self.running;
        frame
    }
}

impl Render for RuntimeReview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div().flex().flex_col().flex_1().min_h_0().gap(px(12.));
        let retry = cx.weak_entity();
        let plan = self.plan.data.clone();
        let files = plan.as_ref().is_some_and(|plan| has_files(plan));
        let body = if let Some(error) = &self.plan.error {
            body.child(review_error(
                t(cx, "runtimes.planFailed"),
                error.message.clone(),
                move |_, cx| {
                    let _ = retry.update(cx, |this, cx| this.prepare(cx));
                },
                cx,
            ))
        } else if let Some(plan) = &plan {
            let steps: Vec<_> = plan.steps.iter().map(|step| self.step(step, cx)).collect();
            let chosen = cx.weak_entity();
            let total = plan.steps.len() as u64;
            body.child(self.summary(plan, cx))
                .child(review_ledger(
                    t_count(
                        cx,
                        "runtimes.ledger",
                        total,
                        &[("size", &bytes(plan.total_bytes))],
                    ),
                    cx,
                ))
                .child(
                    div()
                        .id("runtime-steps")
                        .role(Role::List)
                        .aria_label(t(cx, "runtimes.stepsLabel"))
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .children(steps),
                )
                .children(
                    plan.warnings
                        .iter()
                        .map(|warning| review_warning(warning.clone(), cx)),
                )
                .when(files && !self.finished, |this| {
                    this.child(delete_mode_field(
                        self.mode,
                        None,
                        None,
                        move |mode, _, cx| {
                            let _ = chosen.update(cx, |this, cx| {
                                if !this.running {
                                    this.mode = mode;
                                    cx.notify();
                                }
                            });
                        },
                        cx,
                    ))
                })
        } else {
            body.justify_center()
                .child(InlineLoading::new(t(cx, "runtimes.planProgress")))
        };
        let body = body
            .when(!self.errors.is_empty(), |this| {
                this.child(form_error(self.errors.join("\n"), cx))
            })
            .children(inline_feedback(
                &self.feedback,
                Some(DONE.into()),
                FeedbackPlace::Section,
                cx,
            ));
        let total = plan.as_ref().map_or(0, |plan| plan.total_bytes);
        let ready = plan.is_some_and(|plan| !plan.steps.is_empty());
        let close = if self.finished {
            "common.close"
        } else {
            "common.cancel"
        };
        dialog_content().child(body).child(
            dialog_actions(cx)
                .child(
                    Button::new("review-cancel", t(cx, close))
                        .variant(ButtonVariant::Ghost)
                        .disabled(self.running)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .when(!self.finished, |this| {
                    this.child(
                        Button::new(
                            "review-execute",
                            t_with(cx, "runtimes.execute", &[("size", &bytes(total))]),
                        )
                        .variant(if files && self.mode == DeleteMode::Permanent {
                            ButtonVariant::Danger
                        } else {
                            ButtonVariant::Primary
                        })
                        .disabled(!ready)
                        .loading(self.running)
                        .on_click(cx.listener(|this, _, window, cx| this.execute(window, cx))),
                    )
                }),
        )
    }
}
