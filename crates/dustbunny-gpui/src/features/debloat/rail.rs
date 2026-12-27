//! The page's side column: how far the system is, its categories, and the
//! presets.

use super::logic::{self, Choice, Status, Tally};
use super::{DebloatPage, RAIL_WIDTH, category_name, os_line, platform_icon, preset_name};
use crate::components::{
    HoverUnless as _, PILL, RailHead, control, icon, popover_button, rail_footer, rail_panel,
    skeleton,
};
use crate::features::parts::query;
use crate::format::count;
use crate::i18n::{t, t_count, t_with};
use crate::theme::{CONTROL_SM, FS_META, FS_MICRO, MOTION_LAYOUT, RADIUS_SM, tokens};
use dustbunny_core::debloat::{Capability, DebloatOverview, OsInfo, PresetView};
use gpui::{
    AnyElement, App, Context, Div, ElementId, FontWeight, IntoElement, ParentElement as _, Role,
    SharedString, div, prelude::*, px, relative,
};
use gpui_base::LogicalStyledExt as _;
use gpui_component::scroll::ScrollableElement as _;
use std::rc::Rc;

/// How much is applied, what the pending changes add, and what they take back.
#[derive(IntoElement)]
struct Track {
    id: SharedString,
    shares: [f32; 3],
    active: bool,
}

impl RenderOnce for Track {
    fn render(self, window: &mut gpui::Window, cx: &mut App) -> impl IntoElement {
        let colors = tokens(cx).clone();
        let inks = [colors.text, colors.accent, colors.warning_mark];
        let mut fills = Vec::new();
        for (index, (share, ink)) in self.shares.into_iter().zip(inks).enumerate() {
            let id = SharedString::from(format!("{}-{index}", self.id));
            let policy = crate::components::ease(MOTION_LAYOUT);
            let share =
                gpui_base::motion::transition(ElementId::Name(id), share, policy, window, cx);
            fills.push(div().flex_none().h_full().w(relative(share)).bg(ink));
        }
        div()
            .flex_row_dir(cx)
            .w_full()
            .h(px(4.))
            .rounded(PILL)
            .overflow_hidden()
            .bg(if self.active {
                colors.text.alpha(0.14)
            } else {
                colors.track
            })
            .children(fills)
    }
}

fn capability_icon(capability: &Capability) -> &'static str {
    if !capability.available && capability.id != "admin" {
        return "warning-bold";
    }
    match capability.id.as_str() {
        "launchd" | "systemd" => "gear-six-bold",
        "spotlight" => "magnifying-glass-bold",
        "sip" => "lock-simple-bold",
        "admin" => "key-bold",
        "powershell" => "terminal-bold",
        "winget" | "package_manager" | "flatpak" => "package-bold",
        "defender" | "firewall" => "shield-bold",
        "uac" => "user-check-bold",
        "desktop" => "desktop-bold",
        _ if capability.protected => "shield-bold",
        _ => "check-bold",
    }
}

fn capabilities(os: &OsInfo, cx: &App) -> AnyElement {
    let colors = tokens(cx);
    let rows = os.capabilities.iter().map(|capability| {
        let off = !capability.available && capability.id != "admin";
        let ink = if off { colors.warning } else { colors.muted };
        let name = crate::i18n::t_or(
            cx,
            &format!("debloat.capability.{}", capability.id),
            &capability.label,
        );
        div()
            .flex_row_dir(cx)
            .items_start()
            .gap(px(8.))
            .text_size(FS_META)
            .child(
                div()
                    .mt(px(2.))
                    .child(icon(capability_icon(capability), px(14.), ink)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(name)
                    .when(!capability.detail.is_empty(), |this| {
                        this.child(
                            div()
                                .text_size(FS_MICRO)
                                .text_color(colors.muted)
                                .child(capability.detail.clone()),
                        )
                    }),
            )
    });
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(6.))
                .text_size(FS_META)
                .font_weight(FontWeight::SEMIBOLD)
                .child(icon(platform_icon(&os.platform), px(15.), colors.muted))
                .child(os.name.clone()),
        )
        .child(
            div()
                .mt(px(4.))
                .mb(px(12.))
                .text_size(FS_MICRO)
                .text_color(colors.muted)
                .child(os_line(os, cx)),
        )
        .child(
            div()
                .id("capabilities")
                .role(Role::List)
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(rows),
        )
        .child(
            div()
                .mt(px(12.))
                .flex_row_dir(cx)
                .items_center()
                .gap(px(8.))
                .px(px(10.))
                .py(px(8.))
                .rounded(RADIUS_SM)
                .bg(colors.surface_sunken)
                .text_size(FS_MICRO)
                .text_color(colors.text_soft)
                .child(icon("shield-check-bold", px(14.), colors.positive))
                .child(div().min_w_0().child(t(cx, "debloat.guarded"))),
        )
        .into_any_element()
}

/// The rail while the system is read, in the place it will take.
pub(super) fn waiting(cx: &App) -> Div {
    let row = |width: f32| {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(10.))
            .py(px(8.))
            .child(skeleton(relative(width).into(), 10., cx))
            .child(skeleton(relative(1.).into(), 4., cx))
    };
    div().flex_none().w(px(RAIL_WIDTH)).h_full().child(
        rail_panel(t(cx, "debloat.postureTitle"), cx)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(8.))
                    .pt(px(6.))
                    .pb(px(12.))
                    .child(skeleton(relative(0.42).into(), 8., cx))
                    .child(skeleton(relative(0.28).into(), 20., cx))
                    .child(skeleton(relative(1.).into(), 6., cx)),
            )
            .children([0.58, 0.44, 0.66, 0.5, 0.62, 0.4].map(row)),
    )
}

impl DebloatPage {
    /// The changes the figures preview: a preset under the pointer, or what
    /// is pending.
    fn previewed(&self, data: &DebloatOverview) -> Choice {
        let hovered = self.hovered.as_ref();
        match hovered.and_then(|id| data.presets.iter().find(|it| it.id == *id)) {
            Some(preset) => logic::preset(preset, &data.tweaks),
            None => self.choice.clone(),
        }
    }

    pub(super) fn rail(&self, data: &Rc<DebloatOverview>, cx: &mut Context<Self>) -> Div {
        let colors = tokens(cx).clone();
        let choice = self.previewed(data);
        let whole = Tally::of(
            data.tweaks
                .iter()
                .filter(|it| logic::counts_for_posture(it)),
            &choice,
        );
        let (now, then) = (whole.percent(whole.now), whole.percent(whole.then));
        let previewing = (self.hovered.is_some() || !self.choice.is_empty()) && now != then;
        let micro = |text: SharedString, ink| div().text_size(FS_MICRO).text_color(ink).child(text);
        let line = if previewing {
            t_with(
                cx,
                "debloat.postureProjected",
                &[("from", &count(now)), ("to", &count(then))],
            )
        } else {
            t_with(
                cx,
                "debloat.postureCurrent",
                &[
                    ("done", &count(whole.now as u64)),
                    ("total", &count(whole.total as u64)),
                ],
            )
        };
        let hint = if data.counts.disabled == 0 {
            t(cx, "debloat.disabledNone")
        } else {
            t_with(
                cx,
                "debloat.disabledHint",
                &[
                    ("managed", &count(data.counts.disabled_managed as u64)),
                    (
                        "preexisting",
                        &count(data.counts.disabled_preexisting as u64),
                    ),
                ],
            )
        };
        let head = RailHead::new(t(cx, "debloat.postureTitle"), format!("{then}%"))
            .inline()
            .ink(if previewing {
                colors.accent_text
            } else if now == 100 {
                colors.positive
            } else {
                colors.text
            })
            .child(div().child(Track {
                id: "posture".into(),
                shares: whole.shares(),
                active: false,
            }))
            .child(micro(line, colors.text_soft))
            .child(micro(hint, colors.muted));

        let spans =
            !query(&self.search, cx).is_empty() || self.effective_status() == Status::Pending;
        let active = self.active_category(data);
        let mut rows: Vec<AnyElement> = Vec::new();
        for category in &data.categories {
            let of = |it: &&dustbunny_core::debloat::TweakView| {
                it.category == category.id && it.available
            };
            let tally = Tally::of(data.tweaks.iter().filter(of), &choice);
            if tally.total == 0 {
                continue;
            }
            let pending = data
                .tweaks
                .iter()
                .filter(|it| it.category == category.id && self.choice.contains_key(&it.id))
                .count();
            rows.push(self.rail_row(
                Some(category.id.clone()),
                category_name(&category.id, cx),
                tally,
                pending as u64,
                !spans && active.as_ref() == Some(&category.id),
                cx,
            ));
        }
        rows.push(div().flex_none().h(px(12.)).into_any_element());
        let all = t(cx, "debloat.allCategories");
        rows.push(self.rail_row(None, all, whole, 0, !spans && active.is_none(), cx));

        let shown = data.clone();
        let foot = [data.os.build.as_str(), data.os.arch.as_str()];
        let foot: Vec<_> = foot.into_iter().filter(|it| !it.is_empty()).collect();
        let foot = if foot.is_empty() {
            data.os.version.clone()
        } else {
            foot.join(" · ")
        };
        let foot = rail_footer(cx)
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
                            .items_center()
                            .gap(px(6.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.text_soft)
                            .child(icon(
                                platform_icon(&data.os.platform),
                                px(13.),
                                colors.text_soft,
                            ))
                            .child(div().min_w_0().truncate().child(data.os.name.clone())),
                    )
                    .child(div().truncate().child(foot)),
            )
            .child(popover_button(
                "capabilities-trigger",
                "info-bold",
                t(cx, "debloat.capabilities"),
                false,
                (gpui::Anchor::BottomLeft, 320.),
                move |_, cx| capabilities(&shown.os, cx),
                cx,
            ));
        div().flex_none().w(px(RAIL_WIDTH)).h_full().child(
            rail_panel(t(cx, "debloat.postureTitle"), cx)
                .child(head)
                .child(
                    div()
                        .id("debloat-categories")
                        .role(Role::Group)
                        .aria_label(t(cx, "debloat.categoriesLabel"))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .children(rows),
                )
                .child(div().flex_none().h(px(12.)))
                .child(self.presets(data, cx))
                .child(foot),
        )
    }

    fn rail_row(
        &self,
        category: Option<String>,
        label: SharedString,
        tally: Tally,
        pending: u64,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let id = category.clone().unwrap_or_else(|| "all".into());
        let changed = category.is_some() && tally.now != tally.then;
        let complete = category.is_some() && !changed && tally.now == tally.total;
        let selector = format!("tweaks-{id}");
        let figure = format!("{}/{}", tally.then, tally.total);
        let badge = (pending > 0).then(|| {
            div()
                .id("pending")
                .aria_label(t_count(cx, "debloat.pendingSummary", pending, &[]))
                .flex()
                .items_center()
                .justify_center()
                .min_w(px(18.))
                .h(px(16.))
                .px(px(4.))
                .rounded(PILL)
                .bg(colors.accent_wash)
                .text_color(colors.accent_text)
                .text_size(px(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(count(pending))
        });
        let track = category.is_some().then(|| Track {
            id: format!("track-{id}").into(),
            shares: tally.shares(),
            active,
        });
        control(SharedString::from(id), None, cx)
            .accessibility_label(format!("{label}, {figure}"))
            .aria_selected(active)
            .debug_selector(move || selector)
            .w_full()
            .flex()
            .flex_col()
            .items_stretch()
            .gap(px(6.))
            .p(px(8.))
            .rounded(RADIUS_SM)
            .when(active, |this| this.bg(colors.active))
            .when(!active, |this| {
                this.hover(|style| style.bg(colors.row_hover))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.show_category(category.clone(), cx);
            }))
            .child(
                div()
                    .w_full()
                    .flex_row_dir(cx)
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(FS_META)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if changed {
                                colors.accent_text
                            } else if active {
                                colors.text
                            } else {
                                colors.muted
                            })
                            .child(label),
                    )
                    .children(badge)
                    .child(
                        div()
                            .flex_none()
                            .text_size(FS_MICRO)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if changed {
                                colors.accent_text
                            } else if complete {
                                colors.positive
                            } else {
                                colors.text_soft
                            })
                            .child(figure),
                    ),
            )
            .children(track)
            .into_any_element()
    }

    fn presets(&self, data: &DebloatOverview, cx: &mut Context<Self>) -> Div {
        let muted = tokens(cx).muted;
        let rows: Vec<_> = data
            .presets
            .iter()
            .map(|preset| self.preset(preset, data, cx))
            .collect();
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .pb(px(2.))
            .child(
                div()
                    .px(px(8.))
                    .text_size(FS_MICRO)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(muted)
                    .child(t(cx, "debloat.presetsTitle")),
            )
            .child(
                div()
                    .id("presets")
                    .role(Role::Group)
                    .aria_label(t(cx, "debloat.presetsTitle"))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(rows),
            )
    }

    fn preset(
        &self,
        preset: &PresetView,
        data: &DebloatOverview,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = tokens(cx).clone();
        let choice = logic::preset(preset, &data.tweaks);
        let active = !choice.is_empty() && choice == self.choice;
        let done = choice.is_empty();
        let label = preset_name(&preset.id, cx);
        let note = if done {
            t(cx, "debloat.presetApplied")
        } else {
            t_count(cx, "debloat.changeCount", choice.len() as u64, &[])
        };
        let (id, selector) = (preset.id.clone(), format!("preset-{}", preset.id));
        control(SharedString::from(selector.clone()), None, cx)
            .accessibility_label(format!("{label}, {note}"))
            .aria_selected(active)
            .debug_selector(move || selector)
            .disabled(done)
            .w_full()
            .h(CONTROL_SM)
            .flex_row_dir(cx)
            .items_center()
            .justify_between()
            .gap(px(8.))
            .px(px(8.))
            .rounded(RADIUS_SM)
            .text_size(FS_META)
            .font_weight(FontWeight::MEDIUM)
            .text_color(if active {
                colors.text
            } else {
                colors.text_soft
            })
            .when(active, |this| this.bg(colors.active))
            .hover_unless(active || done, |style| {
                style.bg(colors.row_hover).text_color(colors.text)
            })
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                this.hover_preset(id.clone(), *over, cx);
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                let next = if active {
                    Choice::new()
                } else {
                    choice.clone()
                };
                this.set_choice(next, cx);
            }))
            .child(
                div()
                    .flex_row_dir(cx)
                    .items_center()
                    .gap(px(6.))
                    .when(active || done, |this| {
                        this.child(icon("check-bold", px(12.), colors.text_soft))
                    })
                    .child(label),
            )
            .child(
                div()
                    .text_size(FS_MICRO)
                    .font_weight(FontWeight::NORMAL)
                    .text_color(if active {
                        colors.text_soft
                    } else {
                        colors.muted
                    })
                    .child(note),
            )
            .into_any_element()
    }
}
