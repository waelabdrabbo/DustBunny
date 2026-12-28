//! The small drawings on the status cards.

use crate::components::{PILL, ease};
use crate::format::count;
use crate::theme::{FS_MICRO, MOTION_BASE, RADIUS_XS, Tokens, tokens};
use dustbunny_core::system_status::FanSpeed;
use gpui::{
    App, Bounds, Div, FontWeight, Hsla, PathBuilder, Pixels, Point, Role, SharedString, Stateful,
    Window, canvas, div, linear_color_stop, linear_gradient, point, prelude::*, px, relative,
};
use gpui_base::{LogicalStyledExt as _, motion::transition};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Accent,
    Warning,
    Positive,
    Quiet,
}

impl Tone {
    pub fn warns(warning: bool) -> Self {
        if warning { Self::Warning } else { Self::Accent }
    }

    fn color(self, colors: &Tokens) -> Hsla {
        match self {
            Self::Accent => colors.accent,
            Self::Warning => colors.warning_mark,
            Self::Positive => colors.positive,
            Self::Quiet => colors.muted.alpha(0.45),
        }
    }
}

fn unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0., 1.)
    } else {
        0.
    }
}

/// The strip a drawing sits in, announced as a level when it stands for one.
fn strip(id: &'static str, label: SharedString, level: Option<f32>, cx: &App) -> Stateful<Div> {
    div()
        .id(id)
        .flex_row_dir(cx)
        .items_center()
        .w_full()
        .min_w_0()
        .h_full()
        .when_some(level, |this, level| {
            this.role(Role::Meter)
                .aria_label(label)
                .aria_min_numeric_value(0.)
                .aria_max_numeric_value(100.)
                .aria_numeric_value(f64::from((unit(level) * 100.).round()))
        })
}

/// One bar a subsystem. `None` has no reading yet; `true` needs attention.
pub fn pillars(
    score: u32,
    label: SharedString,
    parts: Vec<(SharedString, Option<bool>)>,
    cx: &App,
) -> Stateful<Div> {
    let colors = tokens(cx).clone();
    strip("health-pillars", label, Some(score as f32 / 100.), cx)
        .gap(px(6.))
        .children(parts.into_iter().map(|(name, warns)| {
            let fill = match warns {
                None => colors.track,
                Some(true) => colors.warning_mark,
                Some(false) => colors.positive,
            };
            let ink = if warns == Some(true) {
                colors.warning
            } else {
                colors.muted
            };
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().h(px(6.)).rounded(PILL).bg(fill))
                .child(
                    div()
                        .truncate()
                        .text_size(FS_MICRO)
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(relative(1.2))
                        .text_color(ink)
                        .child(name),
                )
        }))
}

/// An upright bar per level.
fn columns(
    id: &'static str,
    levels: &[(f32, Tone)],
    window: &mut Window,
    cx: &mut App,
) -> Vec<Div> {
    let colors = tokens(cx).clone();
    levels
        .iter()
        .enumerate()
        .map(|(index, (level, tone))| {
            let height = transition(
                gpui::ElementId::from((id, index)),
                unit(*level).max(0.06),
                ease(MOTION_BASE),
                window,
                cx,
            );
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .justify_end()
                .rounded(px(3.))
                .bg(colors.track)
                .overflow_hidden()
                .child(
                    div()
                        .w_full()
                        .h(relative(height))
                        .rounded(px(3.))
                        .bg(tone.color(&colors)),
                )
        })
        .collect()
}

/// A bar per processor core.
pub fn core_bars(
    cores: &[f32],
    usage: f32,
    label: SharedString,
    busy: bool,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let whole = [usage];
    let cores = if cores.is_empty() { &whole } else { cores };
    let levels: Vec<_> = cores
        .iter()
        .map(|usage| (*usage, Tone::warns(busy || unit(*usage) >= 0.9)))
        .collect();
    let bars = columns("core", &levels, window, cx);
    strip("core-bars", label, Some(usage), cx)
        .gap(px(3.))
        .children(bars)
}

/// What a whole is made of, as shares from 0 to 1.
pub fn parts_bar(
    id: &'static str,
    share: f32,
    label: SharedString,
    parts: &[(f32, Tone)],
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let colors = tokens(cx).clone();
    let shown = parts.iter().filter(|(share, _)| *share > 0.005);
    let fills: Vec<_> = shown
        .enumerate()
        .map(|(index, (share, tone))| {
            let width = transition(
                gpui::ElementId::from((id, index)),
                unit(*share),
                ease(MOTION_BASE),
                window,
                cx,
            );
            div()
                .flex_none()
                .h_full()
                .w(relative(width))
                .rounded(RADIUS_XS)
                .bg(tone.color(&colors))
        })
        .collect();
    strip(id, label, Some(share), cx).child(
        div()
            .flex_row_dir(cx)
            .gap(px(2.))
            .w_full()
            .h(px(10.))
            .rounded(PILL)
            .bg(colors.track)
            .overflow_hidden()
            .children(fills),
    )
}

/// Points along the strip for a run of readings; one reading draws level.
fn curve(values: &[f32], max: f32, (width, height): (f32, f32)) -> Vec<(f32, f32)> {
    const PAD: f32 = 3.;
    let flat = [values.first().copied().unwrap_or_default(); 2];
    let values = if values.len() < 2 { &flat } else { values };
    let step = width / (values.len() - 1) as f32;
    let y = |value: f32| {
        let share = if max > 0. { unit(value / max) } else { 0. };
        height - PAD - share * (height - PAD * 2.)
    };
    let points = values.iter().enumerate();
    points
        .map(|(index, value)| (index as f32 * step, y(*value)))
        .collect()
}

fn trace(path: &mut PathBuilder, points: &[(f32, f32)], origin: Point<Pixels>) {
    let at = |x: f32, y: f32| origin + point(px(x), px(y));
    path.move_to(at(points[0].0, points[0].1));
    for pair in points.windows(2) {
        let ((from_x, from_y), (x, y)) = (pair[0], pair[1]);
        let middle = (from_x + x) / 2.;
        path.cubic_bezier_to(at(x, y), at(middle, from_y), at(middle, y));
    }
}

/// The last readings as a filled wave, with an optional dashed second one.
pub fn wave(
    id: &'static str,
    label: SharedString,
    level: Option<f32>,
    [series, second]: [Vec<f32>; 2],
    max: f32,
    tone: Tone,
    cx: &App,
) -> Stateful<Div> {
    let colors = tokens(cx);
    let ink = tone.color(colors);
    let second_ink = colors.text_soft.alpha(0.55);
    let drawing = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, _| {
            let area = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let points = curve(&series, max, area);
            let mut fill = PathBuilder::fill();
            trace(&mut fill, &points, bounds.origin);
            fill.line_to(bounds.bottom_right());
            fill.line_to(bounds.bottom_left());
            fill.close();
            if let Ok(fill) = fill.build() {
                let shade = linear_gradient(
                    180.,
                    linear_color_stop(ink.alpha(0.26), 0.),
                    linear_color_stop(ink.alpha(0.02), 1.),
                );
                window.paint_path(fill, shade);
            }
            let mut line = PathBuilder::stroke(px(1.75));
            trace(&mut line, &points, bounds.origin);
            if let Ok(line) = line.build() {
                window.paint_path(line, ink);
            }
            if !second.is_empty() {
                let mut line = PathBuilder::stroke(px(1.25)).dash_array(&[px(3.), px(3.)]);
                trace(&mut line, &curve(&second, max, area), bounds.origin);
                if let Ok(line) = line.build() {
                    window.paint_path(line, second_ink);
                }
            }
        },
    );
    strip(id, label, level, cx).child(drawing.size_full())
}

/// A bar for each fan: lying, with its own speed, for up to two, and upright
/// for more.
pub fn fan_bars(
    fans: &[FanSpeed],
    level: Option<f32>,
    label: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let colors = tokens(cx).clone();
    let shares = fan_levels(fans);
    if fans.len() > 2 {
        let levels: Vec<_> = shares
            .into_iter()
            .map(|share| (share, Tone::Accent))
            .collect();
        return strip("fan-bars", label, level, cx)
            .gap(px(3.))
            .children(columns("fan", &levels, window, cx));
    }
    let rows: Vec<_> = fans
        .iter()
        .zip(shares)
        .enumerate()
        .map(|(index, (fan, share))| {
            let width = transition(
                gpui::ElementId::from(("fan", index)),
                share,
                ease(MOTION_BASE),
                window,
                cx,
            );
            div()
                .flex_row_dir(cx)
                .items_center()
                .gap(px(8.))
                .w_full()
                .child(
                    div()
                        .flex_row_dir(cx)
                        .flex_1()
                        .h(px(6.))
                        .rounded(PILL)
                        .bg(colors.track)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(relative(width))
                                .rounded(PILL)
                                .bg(colors.accent),
                        ),
                )
                .when(fans.len() > 1, |this| {
                    this.child(
                        div()
                            .flex_none()
                            .text_size(FS_MICRO)
                            .text_color(colors.muted)
                            .child(count(fan.rpm.into())),
                    )
                })
        })
        .collect();
    strip("fan-bars", label, level, cx).child(
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_around()
            .line_height(relative(1.))
            .children(rows),
    )
}

/// Each fan against its own limit, or all of them against the fastest one when
/// a limit is missing.
fn fan_levels(fans: &[FanSpeed]) -> Vec<f32> {
    if let Some(shares) = fans.iter().map(fan_share).collect() {
        return shares;
    }
    let top = fans.iter().map(|fan| fan.rpm).max().unwrap_or(0).max(1);
    fans.iter()
        .map(|fan| unit(fan.rpm as f32 / top as f32))
        .collect()
}

/// How close a fan runs to its limit, when the limit is known.
pub fn fan_share(fan: &FanSpeed) -> Option<f32> {
    let max = fan.max_rpm.filter(|max| *max > 0)?;
    Some(unit(fan.rpm as f32 / max as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wave_stays_inside_its_strip() {
        let points = curve(&[0., 5., 20.], 10., (100., 36.));
        assert_eq!(points[0], (0., 33.));
        assert_eq!(points[2], (100., 3.));
        assert_eq!(curve(&[1.], 1., (50., 36.)).len(), 2);
        assert_eq!(curve(&[1.], 0., (50., 36.))[0].1, 33.);
    }

    #[test]
    fn a_stopped_fan_still_has_a_level() {
        let fan = |rpm, max_rpm| FanSpeed {
            name: None,
            on_graphics_card: false,
            rpm,
            max_rpm,
        };
        assert_eq!(fan_share(&fan(0, Some(6000))), Some(0.));
        assert_eq!(fan_share(&fan(900, None)), None);

        let limited = [fan(500, Some(1000)), fan(500, Some(2000))];
        assert_eq!(fan_levels(&limited), [0.5, 0.25]);
        let mixed = [fan(1000, None), fan(500, Some(2000)), fan(0, None)];
        assert_eq!(fan_levels(&mixed), [1., 0.5, 0.]);
        assert_eq!(fan_levels(&[fan(0, None)]), [0.]);
    }
}
