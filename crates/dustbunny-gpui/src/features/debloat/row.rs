//! One change the system offers: its switch, state, and what it does.

use super::{DebloatPage, category_name, logic, preset_name, restart_name, state_name, tweak_text};
use crate::components::{
    Collapse, DisclosureChevron, Hint, Hinted as _, Notice, NoticeTone, NoticeVariant, PILL,
    Switch, TagTone, control, field_label, tag,
};
use crate::format::ltr;
use crate::i18n::{t, t_with};
use crate::theme::{
    CONTROL_SM, FONT_MONO, FS_BODY, FS_META, FS_MICRO, RADIUS_SM, RADIUS_XS, tokens,
};
use dustbunny_core::debloat::{Restart, Risk, TweakView};
use gpui::{
    AnyElement, App, Context, Div, FontWeight, IntoElement, ParentElement as _, Role, SharedString,
    div, prelude::*, px, relative,
};
use gpui_base::LogicalStyledExt as _;

pub(super) fn risk_name(risk: Risk, cx: &App) -> SharedString {
    t(cx, &format!("debloat.risk.{}", risk.as_str()))
}

pub(super) fn risk_tone(risk: Risk) -> TagTone {
    match risk {
        Risk::Low => TagTone::Quiet,
        Risk::Medium => TagTone::Warning,
        Risk::High => TagTone::Danger,
    }
}

/// An apply that turns something on is stuck when it cannot be undone, and
/// the reverse.
fn is_blocked(tweak: &TweakView) -> bool {
    if tweak.apply_enables {
        tweak.enabled == Some(true) && !tweak.can_disable
    } else {
        tweak.enabled == Some(false) && !tweak.can_enable
    }
}

impl DebloatPage {
    pub(super) fn row(
        &self,
        tweak: &TweakView,
        shows_category: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let text = |field, fallback: &str| tweak_text(&tweak.id, field, fallback, cx);
        let name = text("name", &tweak.name);
        let summary = text("summary", &tweak.summary);
        let pending = self.choice.get(&tweak.id).copied();
        let desired = pending.or(tweak.enabled).unwrap_or(false);
        let unavailable = !logic::changeable(tweak);
        let blocked = is_blocked(tweak);
        let open = self.expanded.contains(&tweak.id);
        let why = if unavailable {
            let reason = tweak.unavailable_reason.clone().map(SharedString::from);
            Some(reason.unwrap_or_else(|| t(cx, "debloat.unavailable")))
        } else {
            let reason = tweak.enable_blocked_reason.clone().map(SharedString::from);
            blocked.then(|| reason.unwrap_or_else(|| t(cx, "debloat.enableBlocked")))
        };
        let (id, flip) = (tweak.id.clone(), tweak.clone());
        let this = cx.weak_entity();
        let switch = Switch::new(
            SharedString::from(format!("tweak-{}", tweak.id)),
            t_with(cx, "debloat.toggleLabel", &[("name", &name)]),
            desired,
        )
        .disabled(unavailable || blocked)
        .on_change(move |_, _, cx| {
            let _ = this.update(cx, |this, cx| {
                logic::toggle(&mut this.choice, &flip);
                cx.notify();
            });
        });
        let state = state_name(&tweak.state_label, cx);
        let mut tags = Vec::new();
        if pending.is_some() {
            let next = if desired { "enabled" } else { "disabled" };
            let next = t(cx, &format!("debloat.state.{next}"));
            let arrow = if gpui_base::LayoutDirection::global(cx).is_rtl() {
                "←"
            } else {
                "→"
            };
            let label = format!("{} · {state} {arrow} {next}", t(cx, "debloat.pending"));
            tags.push(tag(label, TagTone::Neutral, cx));
        } else if !unavailable && !state.is_empty() {
            tags.push(tag(state, TagTone::Quiet, cx));
        }
        if tweak.drifted {
            tags.push(tag(t(cx, "debloat.driftedTag"), TagTone::Warning, cx));
        }
        if tweak.risk != Risk::Low {
            tags.push(tag(risk_name(tweak.risk, cx), risk_tone(tweak.risk), cx));
        }
        if tweak.requires_admin {
            tags.push(tag(t(cx, "debloat.adminTag"), TagTone::Quiet, cx));
        }
        if tweak.restart != Restart::None {
            tags.push(tag(restart_name(tweak.restart, cx), TagTone::Quiet, cx));
        }
        if logic::applied(tweak) && !tweak.managed {
            tags.push(tag(t(cx, "debloat.offBeforeTag"), TagTone::Quiet, cx));
        }
        let label = if open {
            "debloat.hideDetails"
        } else {
            "debloat.showDetails"
        };
        let label = t_with(cx, label, &[("name", &name)]);
        let (body, chevron) = (id.clone(), id);
        let head = div()
            .flex_row_dir(cx)
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex_row_dir(cx)
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(FS_BODY)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .children(tags),
            )
            .when(shows_category, |this| {
                this.child(
                    div()
                        .flex_none()
                        .text_size(FS_MICRO)
                        .text_color(colors.muted)
                        .child(category_name(&tweak.category, cx)),
                )
            })
            .child(
                control("details", None, cx)
                    .accessibility_label(label.clone())
                    .aria_expanded(open)
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(CONTROL_SM)
                    .rounded(PILL)
                    .hover(|style| style.bg(colors.surface_hover))
                    .on_click(cx.listener(move |this, _, _, cx| this.expand(&chevron, cx)))
                    .child(DisclosureChevron::new(open))
                    .hinted(Hint::label(label), None),
            );
        div()
            .id(SharedString::from(format!("row-{}", tweak.id)))
            .role(Role::ListItem)
            .flex_row_dir(cx)
            .items_start()
            .gap(px(12.))
            .px(px(12.))
            .py(px(10.))
            .rounded(RADIUS_SM)
            .map(|this| match (open, unavailable) {
                (true, _) => this.bg(colors.row_expanded),
                (_, true) => this
                    .bg(colors.surface_sunken.opacity(0.55))
                    .hover(|style| style.bg(colors.row_hover)),
                _ => this.hover(|style| style.bg(colors.row_hover)),
            })
            .child(
                div()
                    .id("switch-slot")
                    .flex_none()
                    .pt(px(4.))
                    .child(switch)
                    .when_some(why.clone(), |this, why| {
                        this.hinted(Hint::sentence(why), None)
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .id("surface")
                            .on_click(cx.listener(move |this, _, _, cx| this.expand(&body, cx)))
                            .child(head)
                            .child(
                                div()
                                    .mt(px(2.))
                                    .text_size(FS_META)
                                    .line_height(relative(1.45))
                                    .text_color(colors.muted)
                                    .when(!open, |this| this.truncate())
                                    .child(summary),
                            ),
                    )
                    .child(Collapse::new("facts", open, details(tweak, blocked, cx))),
            )
            .into_any_element()
    }

    fn expand(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.expanded.remove(id) {
            self.expanded.insert(id.to_owned());
        }
        cx.notify();
    }
}

fn details(tweak: &TweakView, blocked: bool, cx: &App) -> Div {
    let colors = tokens(cx);
    let text = |field, fallback: &str| tweak_text(&tweak.id, field, fallback, cx);
    let fact = |label: &str, value: SharedString| {
        div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(FS_MICRO)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.muted)
                    .child(t(cx, label)),
            )
            .child(
                div()
                    .mt(px(2.))
                    .text_size(FS_META)
                    .line_height(relative(1.45))
                    .text_color(colors.text_soft)
                    .child(value),
            )
    };
    let note = |glyph, tone, body: SharedString| {
        Notice::new(NoticeVariant::Note, tone)
            .icon(glyph)
            .body(Some(body))
    };
    let risk = (tweak.risk == Risk::Low).then(|| risk_name(tweak.risk, cx));
    let preset = tweak.preset.map(|tier| preset_name(tier.id(), cx));
    let facts: Vec<_> = risk.iter().chain(&preset).map(|it| it.as_ref()).collect();
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .pt(px(18.))
        .child(
            div()
                .text_size(FS_META)
                .line_height(relative(1.55))
                .text_color(colors.text_soft)
                .child(text("description", &tweak.description)),
        )
        .child(
            div()
                .flex_row_dir(cx)
                .gap(px(12.))
                .child(fact("debloat.benefit", text("benefit", &tweak.benefit)))
                .child(fact(
                    "debloat.sideEffect",
                    text("side_effect", &tweak.side_effect),
                )),
        )
        .when(!tweak.targets.is_empty(), |this| {
            this.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(field_label(t(cx, "debloat.targetsLabel"), cx))
                    .children(tweak.targets.iter().map(|target| {
                        div()
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(RADIUS_XS)
                            .bg(colors.surface_sunken)
                            .font_family(FONT_MONO)
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(ltr(target))
                    })),
            )
        })
        .when(!facts.is_empty(), |this| {
            this.child(
                div()
                    .text_size(FS_MICRO)
                    .text_color(colors.muted)
                    .child(crate::i18n::joined(&facts)),
            )
        })
        .when(tweak.partial, |this| {
            let body = t(cx, "debloat.partialNote");
            this.child(note("shield-warning-bold", NoticeTone::Neutral, body))
        })
        .children(
            tweak
                .unavailable_reason
                .clone()
                .filter(|_| !tweak.available)
                .map(|why| note("shield-warning-bold", NoticeTone::Warning, why.into())),
        )
        .children(
            tweak
                .enable_blocked_reason
                .clone()
                .filter(|_| blocked)
                .map(|why| note("shield-warning-bold", NoticeTone::Warning, why.into())),
        )
        .when(tweak.managed, |this| {
            let body = t(cx, "debloat.managedNote");
            this.child(note(
                "arrow-counter-clockwise-bold",
                NoticeTone::Neutral,
                body,
            ))
        })
}
