//! The changes that will run, with everything that needs a yes.

use super::row::{risk_name, risk_tone};
use super::{
    DebloatPage, Run, category_name, keep_overview, refreshed, restart_name, shift, show_record,
    tweak_text,
};
use crate::components::{
    Button, ButtonVariant, Checkbox, Collapse, DIALOG_LG, DialogFrame, DisclosureChevron, Modal,
    control, dialog_actions, dialog_body, dialog_content, form_error, open_modal, review_warning,
    tag,
};
use crate::format::ltr;
use crate::i18n::{t, t_count, t_with};
use crate::services::Event;
use crate::services::debloat::{ApplyRequest, debloat_apply};
use crate::store::{remove, store};
use crate::theme::{FS_META, FS_MICRO, RADIUS_MD, RADIUS_SM, tokens};
use dustbunny_core::debloat::{DebloatPlan, HistoryRecord, PlanItem, Risk, TargetPlatform};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, Div, FontWeight, IntoElement,
    ParentElement as _, Render, Role, SharedString, Stateful, Subscription, WeakEntity, Window,
    div, prelude::*, px, relative,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::WindowExt as _;
use gpui_component::scroll::ScrollableElement as _;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Work {
    Rehearsal,
    Apply,
}

pub struct ReviewDialog {
    plan: DebloatPlan,
    page: WeakEntity<DebloatPage>,
    consent: bool,
    restore_point: bool,
    skipped_open: bool,
    work: Option<Work>,
    run: Run,
    rehearsal: Option<HistoryRecord>,
    error: Option<SharedString>,
    _events: Subscription,
}

impl ReviewDialog {
    pub fn open(
        plan: DebloatPlan,
        page: WeakEntity<DebloatPage>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let events = store(cx);
        let dialog = cx.new(|cx| Self {
            plan,
            page,
            consent: false,
            restore_point: false,
            skipped_open: false,
            work: None,
            run: Run::start(),
            rehearsal: None,
            error: None,
            _events: cx.subscribe(&events, |this: &mut Self, _, event: &Event, cx| {
                if let (Event::DebloatProgress(update), Some(Work::Apply)) = (event, this.work) {
                    this.run.latest = Some(update.clone());
                    cx.notify();
                }
            }),
        });
        open_modal(dialog, window, cx);
    }

    fn can_apply(&self) -> bool {
        self.work.is_none()
            && !self.plan.changes.is_empty()
            && (self.consent || !self.plan.requires_consent)
    }

    fn request(&self, dry_run: bool) -> ApplyRequest {
        ApplyRequest {
            token: self.plan.token.clone(),
            consent: self.consent,
            dry_run,
            create_restore_point: self.restore_point && !dry_run,
        }
    }

    fn rehearse(&mut self, cx: &mut Context<Self>) {
        if self.work.is_some() {
            return;
        }
        self.work = Some(Work::Rehearsal);
        self.error = None;
        cx.notify();
        let request = self.request(true);
        crate::store::call(
            cx,
            move |app| debloat_apply(app, request),
            |this, result, cx| {
                this.work = None;
                match result {
                    Ok(record) => this.rehearsal = Some(record),
                    Err(error) => this.error = Some(error.message.into()),
                }
                cx.notify();
            },
        );
    }

    fn apply(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.can_apply() {
            return;
        }
        self.work = Some(Work::Apply);
        self.run = Run::start();
        self.error = None;
        cx.notify();
        let request = self.request(false);
        let window = window.window_handle();
        // Held so the run is reported even when nothing else keeps it.
        let held = cx.entity();
        remove(
            cx,
            move |app| {
                let record = debloat_apply(app, request)?;
                let overview = refreshed(app, &record);
                Ok((record, overview))
            },
            move |this, result: crate::services::ApiResult<_>, cx| {
                let _ = &held;
                match result {
                    Ok((record, overview)) => {
                        cx.defer(move |cx| keep_overview(overview, cx));
                        this.applied(record, window, cx);
                    }
                    Err(error) => {
                        this.work = None;
                        this.error = Some(error.message.into());
                        cx.notify();
                    }
                }
            },
        );
    }

    fn applied(&mut self, record: HistoryRecord, window: AnyWindowHandle, cx: &mut Context<Self>) {
        let wait = self.run.settle();
        cx.notify();
        let page = self.page.clone();
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(wait).await;
            let _ = page.update(cx, |page, cx| page.set_choice(Default::default(), cx));
            let _ = window.update(cx, |_, window, cx| {
                window.close_dialog(cx);
                show_record(record, window, cx);
            });
        })
        .detach();
    }

    fn facts(&self, cx: &App) -> Div {
        let colors = tokens(cx);
        let plan = &self.plan;
        let access = if plan.requires_admin {
            "debloat.reviewAdminNeeded"
        } else {
            "debloat.reviewAdminNotNeeded"
        };
        let facts = [
            (
                t_count(cx, "debloat.changeCount", plan.changes.len() as u64, &[]),
                t(cx, "debloat.reviewChangesHint"),
            ),
            (
                t_count(cx, "debloat.reviewSkipped", plan.skipped.len() as u64, &[]),
                t(cx, "debloat.reviewSkippedHint"),
            ),
            (t(cx, "debloat.reviewAccess"), t(cx, access)),
            (
                t(cx, "debloat.reviewRestart"),
                restart_name(plan.restart, cx),
            ),
        ];
        div()
            .flex_none()
            .flex_row_dir(cx)
            .rounded(RADIUS_MD)
            .bg(colors.surface_sunken)
            .children(facts.map(|(label, value)| {
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(12.))
                    .py(px(8.))
                    .child(
                        div()
                            .text_size(FS_META)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.text_soft)
                            .child(label),
                    )
                    .child(
                        div()
                            .mt(px(2.))
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(value),
                    )
            }))
    }

    fn changes(&self, cx: &App) -> AnyElement {
        let colors = tokens(cx);
        if self.plan.changes.is_empty() {
            return div()
                .text_size(FS_META)
                .text_color(colors.muted)
                .child(t(cx, "debloat.noChangesBody"))
                .into_any_element();
        }
        let changes: Vec<_> = self.plan.changes.iter().collect();
        let groups = super::logic::by_category(changes, |it| it.tweak.category.clone());
        let groups = groups.into_iter().map(|(category, items)| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .text_size(FS_MICRO)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.muted)
                        .child(category_name(&category, cx)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .children(items.into_iter().map(|item| change(item, cx))),
                )
        });
        div()
            .id("review-groups")
            .role(Role::List)
            .flex_auto()
            .min_h(px(160.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .overflow_y_scrollbar()
            .children(groups)
            .into_any_element()
    }

    fn rehearsed(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let record = self.rehearsal.as_ref()?;
        let title = t(cx, "debloat.dryRunSummaryTitle");
        Some(
            div()
                .id("dry-run")
                .role(Role::Status)
                .aria_label(title.clone())
                .flex_none()
                .max_h(px(200.))
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(12.))
                .rounded(RADIUS_SM)
                .bg(tokens(cx).surface_sunken)
                .text_size(FS_META)
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .children(record.items.iter().map(|item| {
                    let said = if item.message.is_empty() {
                        t(cx, "debloat.itemStatus.preview")
                    } else {
                        ltr(&item.message).into()
                    };
                    div()
                        .flex_row_dir(cx)
                        .justify_between()
                        .gap(px(8.))
                        .child(div().flex_none().child(tweak_text(
                            &item.tweak_id,
                            "name",
                            &item.name,
                            cx,
                        )))
                        .child(div().min_w_0().text_size(FS_MICRO).child(said))
                })),
        )
    }

    fn skipped(&self, cx: &mut Context<Self>) -> Option<Div> {
        let skipped = &self.plan.skipped;
        if skipped.is_empty() {
            return None;
        }
        let colors = tokens(cx).clone();
        let label = t_count(cx, "debloat.reviewSkippedTitle", skipped.len() as u64, &[]);
        let rows = skipped.iter().map(|item| {
            div()
                .text_size(FS_MICRO)
                .text_color(colors.muted)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.text_soft)
                        .child(tweak_text(&item.tweak.id, "name", &item.tweak.name, cx)),
                )
                .children(item.blocked_reason.clone())
        });
        let rows = div()
            .id("skipped-rows")
            .role(Role::List)
            .flex()
            .flex_col()
            .gap(px(4.))
            .pt(px(8.))
            .ps(px(16.), cx)
            .children(rows);
        Some(
            div()
                .flex_none()
                .child(
                    div().flex_row_dir(cx).child(
                        control("skipped", None, cx)
                            .accessibility_label(label.clone())
                            .aria_expanded(self.skipped_open)
                            .flex_row_dir(cx)
                            .items_center()
                            .gap(px(6.))
                            .px(px(6.))
                            .py(px(4.))
                            .rounded(RADIUS_SM)
                            .text_size(FS_META)
                            .text_color(colors.muted)
                            .hover(|style| style.bg(colors.row_hover).text_color(colors.text))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.skipped_open = !this.skipped_open;
                                cx.notify();
                            }))
                            .child(
                                DisclosureChevron::new(self.skipped_open)
                                    .leading()
                                    .size(13.),
                            )
                            .child(label),
                    ),
                )
                .child(Collapse::new("skipped-list", self.skipped_open, rows)),
        )
    }

    /// A box to tick over what ticking it agrees to.
    fn ask(
        &self,
        id: &'static str,
        on: bool,
        warns: bool,
        set: fn(&mut Self, bool),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let colors = tokens(cx).clone();
        let title = t(cx, &format!("debloat.{id}Title"));
        let applying = self.work == Some(Work::Apply);
        let this = cx.weak_entity();
        let tick = Checkbox::new(id, title.clone(), on)
            .disabled(applying)
            .on_change(move |on, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    set(this, on);
                    cx.notify();
                });
            });
        let ground = colors.surface.blend(colors.warning_mark.alpha(0.1));
        let over = colors.surface.blend(colors.warning_mark.alpha(0.14));
        div()
            .id(SharedString::from(format!("{id}-row")))
            .flex_none()
            .flex_row_dir(cx)
            .items_start()
            .gap(px(10.))
            .px(px(12.))
            .py(px(10.))
            .rounded(RADIUS_MD)
            .bg(ground)
            .when(!applying, |this| {
                this.hover(|style| style.bg(over))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        set(this, !on);
                        cx.notify();
                    }))
            })
            .child(
                div()
                    .mt(px(2.))
                    .child(if warns { tick.warning() } else { tick }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(FS_META)
                    .text_color(colors.muted)
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.text)
                            .child(title),
                    )
                    .child(div().mt(px(2.)).child(t(cx, &format!("debloat.{id}Body")))),
            )
    }
}

fn change(item: &PlanItem, cx: &App) -> Div {
    let colors = tokens(cx);
    let tweak = &item.tweak;
    div()
        .px(px(12.))
        .py(px(8.))
        .rounded(RADIUS_SM)
        .bg(colors.surface_sunken)
        .child(
            div()
                .flex_row_dir(cx)
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .text_size(FS_META)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(tweak_text(&tweak.id, "name", &tweak.name, cx)),
                )
                .when(tweak.risk != Risk::Low, |this| {
                    this.child(tag(risk_name(tweak.risk, cx), risk_tone(tweak.risk), cx))
                }),
        )
        .child(
            shift(&item.before_label, &item.after_label, cx)
                .mt(px(4.))
                .text_color(colors.accent_text),
        )
        .child(
            div()
                .mt(px(4.))
                .text_size(FS_MICRO)
                .line_height(relative(1.45))
                .text_color(colors.muted)
                .child(tweak_text(&tweak.id, "side_effect", &tweak.side_effect, cx)),
        )
}

impl Modal for ReviewDialog {
    fn frame(&self, _: &Window, cx: &App) -> DialogFrame {
        let mut frame = DialogFrame::new(t(cx, "debloat.review"));
        frame.description = Some(t_with(
            cx,
            "debloat.reviewSubtitle",
            &[("os", &self.plan.os_name)],
        ));
        frame.width = DIALOG_LG;
        frame.busy = self.work.is_some();
        frame
    }
}

impl Render for ReviewDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let busy = self.work.is_some();
        let applying = self.work == Some(Work::Apply);
        let has_changes = !self.plan.changes.is_empty();
        let warnings = &self.plan.warnings;
        let warnings = (!warnings.is_empty()).then(|| {
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(12.))
                .py(px(8.))
                .rounded(RADIUS_MD)
                .bg(colors.surface.blend(colors.warning_mark.alpha(0.1)))
                .children(warnings.iter().map(|text| review_warning(text.clone(), cx)))
        });
        let windows = self.plan.platform == TargetPlatform::Windows && has_changes;
        let point = windows.then(|| {
            let set = |this: &mut Self, on| this.restore_point = on;
            self.ask("restorePoint", self.restore_point, false, set, cx)
        });
        let consent = self.plan.requires_consent.then(|| {
            let set = |this: &mut Self, on| this.consent = on;
            self.ask("consent", self.consent, true, set, cx)
        });
        let body = dialog_body()
            .gap(px(16.))
            .child(self.facts(cx))
            .children(warnings)
            .child(self.changes(cx))
            .children(self.rehearsed(cx))
            .children(self.skipped(cx))
            .children(point)
            .children(consent)
            .children(self.error.clone().map(|error| form_error(error, cx)));
        let progress = applying.then(|| self.run.draw(false, cx)).flatten();
        let apply = if applying {
            "debloat.applying"
        } else {
            "debloat.applyChanges"
        };
        dialog_content().child(body).child(
            dialog_actions(cx)
                .children(progress.map(|it| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().max_w(px(320.)).child(it))
                }))
                .child(
                    Button::new("cancel", t(cx, "common.cancel"))
                        .variant(ButtonVariant::Ghost)
                        .disabled(busy)
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .when(has_changes, |this| {
                    this.child(
                        Button::new("dry-run-action", t(cx, "debloat.dryRunAction"))
                            .variant(ButtonVariant::Ghost)
                            .disabled(busy)
                            .loading(self.work == Some(Work::Rehearsal))
                            .on_click(cx.listener(|this, _, _, cx| this.rehearse(cx))),
                    )
                })
                .child(
                    Button::new("apply-changes", t(cx, apply))
                        .variant(ButtonVariant::Primary)
                        .disabled(!applying && !self.can_apply())
                        .loading(applying)
                        .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
                ),
        )
    }
}
