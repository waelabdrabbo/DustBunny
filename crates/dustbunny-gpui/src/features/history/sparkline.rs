//! A place's size over its recorded runs, drawn small enough for a row.

use crate::format::{bytes, count, date_of};
use crate::i18n::t_with;
use crate::theme::{FS_MICRO, RADIUS_SM, tokens};
use gpui::{
    App, Bounds, FontWeight, IntoElement, PathBuilder, Pixels, Point, Role, SharedString, Window,
    canvas, div, fill, point, prelude::*, px, size,
};
use gpui_base::{LayoutDirection, LogicalStyledExt as _};

const WIDTH: f32 = 88.;
const HEIGHT: f32 = 16.;

/// Oldest value first. A flat series sits on the middle line, and fewer than
/// two values have no shape.
fn points(values: &[u64]) -> Vec<(f32, f32)> {
    let (Some(min), Some(max)) = (values.iter().min(), values.iter().max()) else {
        return Vec::new();
    };
    if values.len() < 2 {
        return Vec::new();
    }
    let step = WIDTH / (values.len() - 1) as f32;
    let place = |value: u64| {
        if min == max {
            0.5
        } else {
            1. - ((value - min) as f64 / (max - min) as f64) as f32
        }
    };
    (0..)
        .zip(values)
        .map(|(index, value)| (index as f32 * step, place(*value) * HEIGHT))
        .collect()
}

/// `runs` are sizes with their dates, oldest first. A compact line only shows
/// the shape; otherwise pointing at it reads out each run.
pub fn sparkline(
    id: SharedString,
    runs: Vec<(u64, String)>,
    compact: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    let values: Vec<u64> = runs.iter().map(|(bytes, _)| *bytes).collect();
    let line = points(&values);
    let (first, last) = (*values.first()?, *values.last()?);
    if line.is_empty() {
        return None;
    }
    let colors = tokens(cx).clone();
    let ink = match last.cmp(&first) {
        std::cmp::Ordering::Less => colors.positive,
        std::cmp::Ordering::Greater => colors.warning,
        std::cmp::Ordering::Equal => colors.muted,
    };

    let hovered = window.use_keyed_state(id.clone(), cx, |_, _| None::<usize>);
    let picked = *hovered.read(cx);
    let marked = line[picked.unwrap_or(line.len() - 1)];
    let rtl = LayoutDirection::global(cx).is_rtl();
    let spoken = t_with(
        cx,
        "history.sparklineLabel",
        &[
            ("first", &bytes(first)),
            ("last", &bytes(last)),
            ("count", &count(values.len() as u64)),
        ],
    );
    let steps = line.len() - 1;
    let drawing = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, _| {
            let at = |(x, y): (f32, f32)| -> Point<Pixels> {
                let x = if rtl { WIDTH - x } else { x };
                bounds.origin + point(px(x), px(y))
            };
            let mut path = PathBuilder::stroke(px(1.5));
            path.move_to(at(line[0]));
            for step in &line[1..] {
                path.line_to(at(*step));
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, ink);
            }
            let radius = px(if picked.is_some() { 2.6 } else { 2. });
            let dot = Bounds::centered_at(at(marked), size(radius * 2., radius * 2.));
            window.paint_quad(fill(dot, ink).corner_radii(radius));
        },
    )
    .size_full();
    // One strip a run, centred on its point, stands in for a pointer position.
    let strips = (!compact).then(|| {
        div()
            .absolute()
            .inset_0()
            .flex_row_dir(cx)
            .children((0..=steps).map(|index| {
                let hovered = hovered.clone();
                let share = if index == 0 || index == steps {
                    0.5
                } else {
                    1.
                };
                div()
                    .id(index)
                    .h_full()
                    .flex_basis(px(0.))
                    .flex_grow(share)
                    .on_hover(move |inside, _, cx| {
                        hovered.update(cx, |hovered, cx| {
                            if *inside {
                                *hovered = Some(index);
                            } else if *hovered == Some(index) {
                                *hovered = None;
                            }
                            cx.notify();
                        });
                    })
            }))
    });
    let readout = picked.and_then(|index| runs.get(index)).map(|(size, at)| {
        gpui::deferred(
            div()
                .absolute()
                .bottom(px(HEIGHT + 6.))
                .inset_e(px(0.), cx)
                .flex_row_dir(cx)
                .items_baseline()
                .gap(px(6.))
                .px(px(8.))
                .py(px(3.))
                .rounded(RADIUS_SM)
                .bg(colors.surface_raised)
                .shadow(colors.shadow_raised.clone())
                .whitespace_nowrap()
                .text_size(FS_MICRO)
                .text_color(colors.text)
                .child(div().font_weight(FontWeight::SEMIBOLD).child(bytes(*size)))
                .child(
                    div()
                        .text_color(colors.muted)
                        .child(SharedString::from(date_of(at, cx))),
                ),
        )
    });
    Some(
        div()
            .id(id)
            .role(Role::Image)
            .aria_label(spoken)
            .relative()
            .flex_none()
            .w(px(WIDTH))
            .h(px(HEIGHT))
            .child(drawing)
            .children(strips)
            .children(readout),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_series_fills_its_box_oldest_first() {
        assert!(points(&[]).is_empty() && points(&[7]).is_empty());
        assert_eq!(points(&[5, 5]), [(0., 8.), (WIDTH, 8.)]);
        assert_eq!(points(&[10, 30, 20]), [(0., 16.), (44., 0.), (88., 8.)]);
    }
}
