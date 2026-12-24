//! A chart as a flat list of marks, so the window and the exported picture
//! draw the same thing.

use super::colors::{REMAINDER_ALPHA, Rgb, WHITE, blend, brighten, family_fill, ink_for, surface};
use super::labels::{Sector, chord_width, ellipsize, fits_level, label_angle, wrap};
use super::layout::{Mark, inner_radius};
use super::lenses::{Lens, LensIndex};
use super::motion::{Animator, Shape, ease_out};
use super::{Kind, Metric, is_synthetic};
use crate::format::bytes;
use dustbunny_core::tree::NodeId;
use gpui::{
    App, Background, Bounds, ContentMask, FontWeight, Hsla, PathBuilder, Pixels, Rgba,
    SharedString, TextAlign, TextRun, TransformationMatrix, Window, fill, linear_color_stop,
    linear_gradient, pattern_slash, point, px, radians, size,
};
use std::collections::{HashMap, HashSet};
use std::f64::consts::{FRAC_PI_2, PI};
use std::fmt::Write as _;

const LABEL_SIZE: f32 = 11.;
const LABEL_LINE: f64 = 13.;
const LABEL_RINGS: usize = 3;
const TILE_RADIUS: f64 = 6.;
/// Below this a shape neither shows a label nor takes the pointer.
const HIT_ALPHA: f64 = 0.5;
const WEDGE_HIT_ALPHA: f64 = 0.3;
const HATCH_ALPHA: f32 = 0.24;

#[derive(Clone, Debug, PartialEq)]
pub enum Outline {
    /// Angles run clockwise from twelve o'clock; the seam is cut off the edges.
    Wedge {
        start: f64,
        end: f64,
        inner: f64,
        outer: f64,
        seam: f64,
    },
    Tile {
        rect: [f64; 4],
        radius: f64,
    },
    Disc {
        radius: f64,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Anchor {
    Start,
    #[default]
    Middle,
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Fill {
        outline: Outline,
        /// Runs clockwise along a wedge and corner to corner across a tile.
        colors: [Rgb; 2],
        alpha: f32,
        hatched: bool,
    },
    Text {
        text: SharedString,
        /// The anchor, on the line's middle.
        at: [f64; 2],
        anchor: Anchor,
        size: f32,
        weight: f32,
        ink: Rgb,
        alpha: f32,
        angle: f64,
        clip: Option<[f64; 4]>,
    },
}

/// The words in the middle of a sunburst.
#[derive(Clone, Debug, Default)]
pub struct Center {
    pub title: SharedString,
    pub value: SharedString,
    pub caption: Option<SharedString>,
}

pub struct Scene<'a> {
    pub metric: Metric,
    pub lens: Lens,
    pub index: &'a LensIndex,
    pub palette: &'a [Rgb],
    pub light: bool,
    pub width: f64,
    pub height: f64,
    /// The shape under the pointer.
    pub hovered: Option<super::layout::Key>,
    /// Entries to light up with everything inside them.
    pub lit: &'a HashSet<NodeId>,
    pub center: &'a Center,
    pub other_label: &'a dyn Fn(u32) -> SharedString,
}

type Measure<'a> = &'a mut dyn FnMut(&str, f32, f32) -> f64;

impl Scene<'_> {
    pub fn draw(&self, animator: &Animator, kind: Kind, measure: Measure) -> Vec<Op> {
        match kind {
            Kind::Sunburst => self.sunburst(animator, measure),
            Kind::Treemap => self.treemap(animator, measure),
        }
    }

    fn is_lit(&self, mark: &Mark) -> bool {
        self.hovered == Some(mark.key())
            || (!self.lit.is_empty() && mark.lineage().any(|mark| self.lit.contains(&mark.node.id)))
    }

    fn tone(&self, mark: &Mark) -> Rgb {
        let level = mark.depth.max(1) - 1;
        self.index
            .fill(&mark.node, mark.branch, level, self.palette)
    }

    fn name(&self, mark: &Mark) -> SharedString {
        if mark.node.name.is_empty() {
            (self.other_label)(mark.node.other_count)
        } else {
            mark.node.name.clone().into()
        }
    }

    fn sunburst(&self, animator: &Animator, measure: Measure) -> Vec<Op> {
        let center = inner_radius(self.width, self.height);
        let (cx, cy) = (self.width / 2., self.height / 2.);
        let branches: HashMap<_, _> = animator
            .alive()
            .iter()
            .map(|shape| &shape.target)
            .filter(|target| target.mark.depth == 1 && !is_synthetic(target.mark.node.id))
            .filter_map(|target| Some((target.mark.branch?, (target.at[0], target.at[1]))))
            .collect();
        let sheen = self.lens == Lens::Structure && branches.len() > 1;
        let mut ops = Vec::new();
        let mut labels = Vec::new();
        for shape in animator.drawn() {
            let Some([start, end, inner, outer]) = wedge(shape, center) else {
                continue;
            };
            let mark = &*shape.target.mark;
            let tone = self.tone(mark);
            let neutral = mark.node.is_other || is_synthetic(mark.node.id);
            let range = mark
                .branch
                .and_then(|branch| Some((branch, branches.get(&branch)?)));
            let mut colors = match range {
                Some((branch, (from, to))) if sheen && !neutral => {
                    let base = self.palette[branch.min(self.palette.len() - 1)];
                    let far = family_fill(base, mark.depth as f64 - 0.5, self.light);
                    [start, end]
                        .map(|angle| blend(far, tone, ((angle - from) / (to - from)).clamp(0., 1.)))
                }
                _ => [tone; 2],
            };
            let lit = self.is_lit(mark);
            if lit {
                colors = if sheen && !neutral {
                    colors.map(|color| blend(WHITE, color, 0.14))
                } else {
                    colors.map(brighten)
                };
            }
            let alpha = shape.alpha as f32;
            let seam = separator(end - start, inner, outer) * if lit { 1.2 } else { 1. };
            ops.push(Op::Fill {
                outline: Outline::Wedge {
                    start,
                    end,
                    inner,
                    outer,
                    seam,
                },
                colors,
                alpha: alpha
                    * if mark.node.is_other {
                        REMAINDER_ALPHA
                    } else {
                        1.
                    },
                hatched: self.index.is_match(mark.node.id),
            });
            if mark.depth <= LABEL_RINGS
                && shape.alpha > HIT_ALPHA
                && end - start >= 0.12
                && outer - inner >= 20.
            {
                labels.push((mark, ink_for(tone), alpha, [start, end, inner, outer]));
            }
        }
        self.disc(center, &mut ops, measure);
        for (mark, ink, alpha, [start, end, inner, outer]) in labels {
            let (span, mid, radius) = (end - start, (start + end) / 2., (inner + outer) / 2.);
            let mut measure = |text: &str| measure(text, LABEL_SIZE, 500.);
            let name = self.name(mark);
            let width = measure(&name);
            let level = Sector {
                mid,
                span: span - 0.02,
                inner: inner + 2.,
                outer: outer - 2.,
            };
            let upright = fits_level(&level, width + 6., 12.);
            let thickness = outer - inner;
            let room = (chord_width(span, inner + (thickness * 0.25).min(6.)) * 0.84).min(148.);
            if !upright && room < (width + 4.).min(44.) {
                continue;
            }
            let lines = if upright {
                vec![name.to_string()]
            } else {
                let most = if thickness >= 42. {
                    (((thickness - 8.) / LABEL_LINE) as usize).min(2)
                } else {
                    1
                };
                wrap(&mut measure, &name, room, most)
            };
            let text = lines.join(" ");
            if text.contains('…') && text.chars().filter(|c| *c != '…').count() < 5 {
                continue;
            }
            let angle = if upright { 0. } else { label_angle(mid) };
            let (x, y) = (cx + mid.sin() * radius, cy - mid.cos() * radius);
            let first = -(lines.len().saturating_sub(1) as f64) * LABEL_LINE / 2.;
            for (index, line) in lines.into_iter().enumerate() {
                let down = first + index as f64 * LABEL_LINE;
                ops.push(Op::Text {
                    text: line.into(),
                    at: [x - angle.sin() * down, y + angle.cos() * down],
                    anchor: Anchor::Middle,
                    size: LABEL_SIZE,
                    weight: 500.,
                    ink,
                    alpha,
                    angle,
                    clip: None,
                });
            }
        }
        ops
    }

    fn disc(&self, radius: f64, ops: &mut Vec<Op>, measure: Measure) {
        let (ground, title, meta): (Rgb, Rgb, Rgb) = if self.light {
            ([0xf2, 0xf5, 0xfa], [0x0b, 0x21, 0x49], [0x47, 0x61, 0x8a])
        } else {
            ([0x07, 0x0e, 0x1c], [0xf4, 0xf8, 0xff], [0x88, 0xa1, 0xc7])
        };
        let edge = blend(title, ground, if self.light { 0.12 } else { 0.14 });
        for (radius, color) in [(radius + 0.5, edge), (radius - 0.5, ground)] {
            ops.push(Op::Fill {
                outline: Outline::Disc { radius },
                colors: [color; 2],
                alpha: 1.,
                hatched: false,
            });
        }
        let mut line = |text: &str, max: f64, down: f64, size: f64, weight: f32, ink| {
            let size = size as f32;
            let text = ellipsize(&mut |text| measure(text, size, weight), text, max);
            ops.push(Op::Text {
                text: text.into(),
                at: [self.width / 2., self.height / 2. + down * radius],
                anchor: Anchor::Middle,
                size,
                weight,
                ink,
                alpha: 1.,
                angle: 0.,
                clip: None,
            });
        };
        let Center {
            title: name,
            value,
            caption,
        } = self.center;
        line(
            name,
            radius * 1.8,
            -0.14,
            (radius * 0.15).clamp(13., 22.),
            400.,
            title,
        );
        line(value, f64::MAX, 0.2, 12., 500., meta);
        if let Some(caption) = caption.as_ref().filter(|_| radius >= 34.) {
            line(
                caption,
                radius * 1.7,
                0.44,
                (radius * 0.07).clamp(9., 11.),
                500.,
                meta,
            );
        }
    }

    fn treemap(&self, animator: &Animator, measure: Measure) -> Vec<Op> {
        let mut ops = Vec::new();
        let mut labels = Vec::new();
        let mut grounds: HashMap<*const Mark, Rgb> = HashMap::new();
        for shape in animator.drawn() {
            let [x0, y0, x1, y1] = shape.at;
            let (width, height) = (x1 - x0, y1 - y0);
            if shape.alpha <= 0.001 || width < 0.5 || height < 0.5 {
                continue;
            }
            let mark = &*shape.target.mark;
            let tone = self.tone(mark);
            let far = if self.lens == Lens::Structure {
                family_fill(tone, 1.1, self.light)
            } else {
                tone
            };
            let colors = if self.is_lit(mark) {
                [tone, far].map(brighten)
            } else {
                [tone, far]
            };
            let strength = if mark.node.is_other {
                REMAINDER_ALPHA
            } else if mark.has_children {
                0.72
            } else {
                1.
            };
            // The ink answers to the resting fill over what lies beneath it, so
            // a label keeps its colour through a hover or a fade.
            let ground = mark
                .parent
                .as_ref()
                .and_then(|parent| grounds.get(&std::rc::Rc::as_ptr(parent)))
                .copied()
                .unwrap_or(surface(self.light));
            let resting = blend(tone, ground, f64::from(strength));
            grounds.insert(std::rc::Rc::as_ptr(&shape.target.mark), resting);
            let rect = [
                x0 + 1.,
                y0 + 1.,
                (x1 - 1.).max(x0 + 1.),
                (y1 - 1.).max(y0 + 1.),
            ];
            ops.push(Op::Fill {
                outline: Outline::Tile {
                    rect,
                    radius: (width.min(height) / 4.).min(TILE_RADIUS),
                },
                colors,
                alpha: shape.alpha as f32 * strength,
                hatched: self.index.is_match(mark.node.id),
            });
            let header = shape.target.header;
            let roomy = if header > 0. {
                width >= 60. && height >= header + 12.
            } else {
                !mark.has_children && width >= 54. && height >= 24.
            };
            if shape.alpha > HIT_ALPHA && roomy {
                labels.push((shape, ink_for(resting), rect));
            }
        }
        for (shape, ink, rect) in labels {
            let [x0, y0, x1, y1] = shape.at;
            let mark = &*shape.target.mark;
            let (name, value) = (self.name(mark), bytes(self.metric.of(&mark.node)));
            let mut line = |text: &str, max: f64, at, anchor, size, weight, alpha: f64| {
                let text = ellipsize(&mut |text| measure(text, size, weight), text, max);
                if text != "…" {
                    ops.push(Op::Text {
                        text: text.into(),
                        at,
                        anchor,
                        size,
                        weight,
                        ink,
                        alpha: (alpha * shape.alpha) as f32,
                        angle: 0.,
                        clip: Some(rect),
                    });
                }
            };
            if shape.target.header > 0. {
                let middle = y0 + shape.target.header / 2.;
                line(
                    &value,
                    f64::MAX,
                    [x1 - 7., middle],
                    Anchor::End,
                    10.5,
                    500.,
                    0.8,
                );
                let taken = measure(&value, 10.5, 500.);
                let mut line = |text: &str, max: f64| {
                    let text = ellipsize(&mut |text| measure(text, 11.5, 600.), text, max);
                    if text != "…" {
                        ops.push(Op::Text {
                            text: text.into(),
                            at: [x0 + 7., middle],
                            anchor: Anchor::Start,
                            size: 11.5,
                            weight: 600.,
                            ink,
                            alpha: shape.alpha as f32,
                            angle: 0.,
                            clip: Some(rect),
                        });
                    }
                };
                line(&name, x1 - x0 - taken - 22.);
            } else {
                let room = x1 - x0 - 12.;
                line(
                    &name,
                    room,
                    [x0 + 6., y0 + 11.5],
                    Anchor::Start,
                    11.,
                    600.,
                    1.,
                );
                if y1 - y0 > 32. {
                    line(
                        &value,
                        room,
                        [x0 + 6., y0 + 26.5],
                        Anchor::Start,
                        11.,
                        500.,
                        0.78,
                    );
                }
            }
        }
        ops
    }
}

/// The sector a wedge covers now, or none while it is too thin to see.
fn wedge(shape: &Shape, center: f64) -> Option<[f64; 4]> {
    let [start, end, base, rim] = shape.at;
    let outer = base + (rim - base) * ease_out(shape.grow);
    let inner = (base + 1.).max(center + 2.);
    let outer = (outer - 1.).max(inner + 1.);
    let span = end - start;
    let gap = (span * 0.25).min((span * 0.035).clamp(0.0012, 0.006));
    (shape.alpha > 0.001 && shape.grow > 0. && span > 0. && outer - base > 0.).then_some([
        start + gap,
        end - gap,
        inner,
        outer,
    ])
}

/// The seam a slice can carry without losing its colour to it.
fn separator(span: f64, inner: f64, outer: f64) -> f64 {
    let across = span * (inner + outer) / 2.;
    [2., 1., 0.5]
        .into_iter()
        .find(|width| *width <= across * 0.3)
        .unwrap_or(0.)
}

/// The topmost shape under a point, in the chart's own coordinates.
pub fn hit(
    animator: &Animator,
    kind: Kind,
    width: f64,
    height: f64,
    at: [f64; 2],
) -> Option<&Shape> {
    let [x, y] = at;
    match kind {
        Kind::Treemap => animator.alive().iter().rev().find(|shape| {
            let [x0, y0, x1, y1] = shape.at;
            shape.alpha > HIT_ALPHA && (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
        }),
        Kind::Sunburst => {
            let (dx, dy) = (x - width / 2., y - height / 2.);
            let radius = dx.hypot(dy);
            let angle = dx.atan2(-dy).rem_euclid(2. * PI);
            let center = inner_radius(width, height);
            animator.drawn().rev().find(|shape| {
                shape.alpha >= WEDGE_HIT_ALPHA
                    && wedge(shape, center).is_some_and(|[_, _, inner, outer]| {
                        (shape.at[0]..=shape.at[1]).contains(&angle)
                            && (inner..=outer).contains(&radius)
                    })
            })
        }
    }
}

fn rgba([r, g, b]: Rgb, alpha: f32) -> Hsla {
    let [r, g, b] = [r, g, b].map(|channel| f32::from(channel) / 255.);
    Rgba { r, g, b, a: alpha }.into()
}

/// The corners of a wedge once its seam is cut: outer start, outer end, inner
/// end, inner start, as angles, with the radii.
fn cut(outline: &Outline) -> Option<([f64; 4], f64, f64)> {
    let Outline::Wedge {
        start,
        end,
        inner,
        outer,
        seam,
    } = *outline
    else {
        return None;
    };
    let half = seam / 2.;
    let (inner, outer) = (inner + half, outer - half);
    let (near, far) = ((half / inner).asin(), (half / outer).asin());
    let corners = [start + far, end - far, end - near, start + near];
    (outer > inner && corners[1] > corners[0] && corners[2] > corners[3])
        .then_some((corners, inner, outer))
}

fn text_run(text: &str, weight: f32, ink: Hsla, cx: &App) -> TextRun {
    let mut font = crate::theme::ui_font(cx);
    font.weight = FontWeight(weight);
    TextRun {
        len: text.len(),
        font,
        color: ink,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// Text widths, kept because a moving chart asks for the same ones each frame.
#[derive(Default)]
pub struct Widths(HashMap<(SharedString, u32, u32), f64>);

impl Widths {
    const LIMIT: usize = 8_000;

    pub fn measure(
        &mut self,
        text: &str,
        size: f32,
        weight: f32,
        window: &Window,
        cx: &App,
    ) -> f64 {
        let key = (
            SharedString::from(text.to_owned()),
            size.to_bits(),
            weight.to_bits(),
        );
        if let Some(width) = self.0.get(&key) {
            return *width;
        }
        if self.0.len() >= Self::LIMIT {
            self.0.clear();
        }
        let run = text_run(text, weight, Hsla::default(), cx);
        let line = window
            .text_system()
            .shape_line(key.0.clone(), px(size), &[run], None);
        let width = f64::from(f32::from(line.width()));
        self.0.insert(key, width);
        width
    }
}

pub fn paint(ops: &[Op], bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let at = |x: f64, y: f64| bounds.origin + point(px(x as f32), px(y as f32));
    let middle =
        [bounds.size.width, bounds.size.height].map(|side| f64::from(f32::from(side)) / 2.);
    let ground = |colors: &[Rgb; 2], alpha: f32, degrees: f64| -> Background {
        if colors[0] == colors[1] {
            return rgba(colors[0], alpha).into();
        }
        linear_gradient(
            degrees.rem_euclid(360.) as f32,
            linear_color_stop(rgba(colors[0], alpha), 0.),
            linear_color_stop(rgba(colors[1], alpha), 1.),
        )
    };
    let hatch = |alpha: f32| pattern_slash(rgba(WHITE, HATCH_ALPHA * alpha), 1.5, 4.16);
    for op in ops {
        match op {
            Op::Fill {
                outline: outline @ Outline::Wedge { start, end, .. },
                colors,
                alpha,
                hatched,
            } => {
                let Some(([a, b, c, d], inner, outer)) = cut(outline) else {
                    continue;
                };
                let polar = |angle: f64, radius: f64| {
                    at(
                        middle[0] + angle.sin() * radius,
                        middle[1] - angle.cos() * radius,
                    )
                };
                let radii = |radius: f64| point(px(radius as f32), px(radius as f32));
                let mut path = PathBuilder::fill();
                path.move_to(polar(a, outer));
                path.arc_to(radii(outer), px(0.), b - a > PI, true, polar(b, outer));
                path.line_to(polar(c, inner));
                path.arc_to(radii(inner), px(0.), c - d > PI, false, polar(d, inner));
                path.close();
                let Ok(path) = path.build() else { continue };
                let along = ((start + end) / 2. + FRAC_PI_2).to_degrees();
                if *hatched {
                    window.paint_path(path.clone(), ground(colors, *alpha, along));
                    window.paint_path(path, hatch(*alpha));
                } else {
                    window.paint_path(path, ground(colors, *alpha, along));
                }
            }
            Op::Fill {
                outline: Outline::Tile { rect, radius },
                colors,
                alpha,
                hatched,
            } => {
                let [x0, y0, x1, y1] = *rect;
                let tile = Bounds::from_corners(at(x0, y0), at(x1, y1));
                let across = (x1 - x0).atan2(-(y1 - y0)).to_degrees();
                let radius = px(*radius as f32);
                window.paint_quad(fill(tile, ground(colors, *alpha, across)).corner_radii(radius));
                if *hatched {
                    window.paint_quad(fill(tile, hatch(*alpha)).corner_radii(radius));
                }
            }
            Op::Fill {
                outline: Outline::Disc { radius },
                colors,
                alpha,
                ..
            } => {
                let disc = Bounds::from_corners(
                    at(middle[0] - radius, middle[1] - radius),
                    at(middle[0] + radius, middle[1] + radius),
                );
                let round = px(*radius as f32);
                window.paint_quad(fill(disc, rgba(colors[0], *alpha)).corner_radii(round));
            }
            Op::Text {
                text,
                at: [x, y],
                anchor,
                size: font_size,
                weight,
                ink,
                alpha,
                angle,
                clip,
            } => {
                let ink = rgba(*ink, *alpha);
                let run = text_run(text, *weight, ink, cx);
                let line =
                    window
                        .text_system()
                        .shape_line(text.clone(), px(*font_size), &[run], None);
                let height = px(font_size * 1.4);
                let start = match anchor {
                    Anchor::Start => px(0.),
                    Anchor::Middle => line.width() / 2.,
                    Anchor::End => line.width(),
                };
                let spot = at(*x, *y);
                if *angle != 0. {
                    let area = Bounds::centered_at(
                        spot,
                        size((line.width() + px(8.)).ceil(), height.ceil()),
                    );
                    let key = format!("chart-label/{weight}/{font_size}/{text}");
                    let picture = label_svg(text, area.size.map(f32::from), *font_size, *weight);
                    let scale = window.scale_factor();
                    let turn = TransformationMatrix::unit()
                        .translate(spot.scale(scale))
                        .rotate(radians(*angle as f32))
                        .translate(spot.scale(-scale));
                    if let Err(err) =
                        window.paint_svg(area, key.into(), Some(picture.as_bytes()), turn, ink, cx)
                    {
                        tracing::debug!(?err, "cannot draw a chart label");
                    }
                    continue;
                }
                let clip = clip.map(|[x0, y0, x1, y1]| ContentMask {
                    bounds: Bounds::from_corners(at(x0, y0), at(x1, y1)),
                });
                window.with_content_mask(clip, |window| {
                    let origin = spot - point(start, height / 2.);
                    let painted = line.paint(origin, height, TextAlign::Left, None, window, cx);
                    if let Err(err) = painted {
                        tracing::debug!(?err, "cannot draw a chart label");
                    }
                });
            }
        }
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

const SVG_FONTS: &str = "Inter, 'DustBunny Arabic', sans-serif";
/// How far a line's baseline sits below its middle, in font sizes.
const BASELINE: f32 = 0.364;

fn label_svg(text: &str, area: gpui::Size<f32>, size: f32, weight: f32) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><text x="{x}" y="{y}" text-anchor="middle" font-family="{SVG_FONTS}" font-size="{size}" font-weight="{weight}">{text}</text></svg>"#,
        w = area.width,
        h = area.height,
        x = area.width / 2.,
        y = area.height / 2. + size * BASELINE,
        text = escape(text),
    )
}

/// The chart as a standalone picture on its card.
pub fn to_svg(ops: &[Op], width: f64, height: f64, light: bool) -> String {
    let css = |[r, g, b]: Rgb| format!("rgb({r},{g},{b})");
    let (cx, cy) = (width / 2., height / 2.);
    let mut defs = String::from(
        r#"<pattern id="hatch" width="8" height="8" patternUnits="userSpaceOnUse"><path d="M-2 6L6 -2M2 10L10 2" stroke="white" stroke-opacity="0.24" stroke-width="1.5"/></pattern>"#,
    );
    let mut body = String::new();
    for (index, op) in ops.iter().enumerate() {
        match op {
            Op::Fill {
                outline,
                colors,
                alpha,
                hatched,
            } => {
                let (shape, ends) = match outline {
                    Outline::Wedge { start, end, .. } => {
                        let Some(([a, b, c, d], inner, outer)) = cut(outline) else {
                            continue;
                        };
                        let polar = |angle: f64, radius: f64| {
                            [cx + angle.sin() * radius, cy - angle.cos() * radius]
                        };
                        let [[ax, ay], [bx, by]] = [polar(a, outer), polar(b, outer)];
                        let [[gx, gy], [hx, hy]] = [polar(c, inner), polar(d, inner)];
                        let (far, near) = (u8::from(b - a > PI), u8::from(c - d > PI));
                        (
                            format!(
                                r#"path d="M{ax} {ay}A{outer} {outer} 0 {far} 1 {bx} {by}L{gx} {gy}A{inner} {inner} 0 {near} 0 {hx} {hy}Z""#
                            ),
                            [polar(*start, outer), polar(*end, outer)],
                        )
                    }
                    Outline::Tile {
                        rect: [x0, y0, x1, y1],
                        radius,
                    } => (
                        format!(
                            r#"rect x="{x0}" y="{y0}" width="{}" height="{}" rx="{radius}""#,
                            x1 - x0,
                            y1 - y0
                        ),
                        [[*x0, *y0], [*x1, *y1]],
                    ),
                    Outline::Disc { radius } => (
                        format!(r#"circle cx="{cx}" cy="{cy}" r="{radius}""#),
                        [[0.; 2]; 2],
                    ),
                };
                let paint = if colors[0] == colors[1] {
                    css(colors[0])
                } else {
                    let [[x1, y1], [x2, y2]] = ends;
                    let _ = write!(
                        defs,
                        r#"<linearGradient id="g{index}" gradientUnits="userSpaceOnUse" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}"><stop offset="0" stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient>"#,
                        css(colors[0]),
                        css(colors[1])
                    );
                    format!("url(#g{index})")
                };
                let _ = write!(body, r#"<{shape} fill="{paint}" fill-opacity="{alpha}"/>"#);
                if *hatched {
                    let _ = write!(
                        body,
                        r#"<{shape} fill="url(#hatch)" fill-opacity="{alpha}"/>"#
                    );
                }
            }
            Op::Text {
                text,
                at: [x, y],
                anchor,
                size,
                weight,
                ink,
                alpha,
                angle,
                ..
            } => {
                let anchor = match anchor {
                    Anchor::Start => "start",
                    Anchor::Middle => "middle",
                    Anchor::End => "end",
                };
                let _ = write!(
                    body,
                    r#"<text transform="translate({x} {y}) rotate({})" y="{}" text-anchor="{anchor}" font-family="{SVG_FONTS}" font-size="{size}" font-weight="{weight}" fill="{}" fill-opacity="{alpha}">{}</text>"#,
                    angle.to_degrees(),
                    size * BASELINE,
                    css(*ink),
                    escape(text)
                );
            }
        }
    }
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><defs>{defs}</defs><rect width="100%" height="100%" fill="{}"/>{body}</svg>"#,
        css(surface(light))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charts::fixture::{node, other};
    use crate::charts::layout::{Key, sunburst, treemap};
    use crate::services::scan::LayoutNode;

    fn focus() -> LayoutNode {
        let inner = node(2, 500, vec![node(3, 300, vec![]), node(4, 200, vec![])]);
        node(1, 1_000, vec![inner, node(5, 400, vec![]), other(100, 8)])
    }

    fn settled(kind: Kind) -> Animator {
        let lay_out = match kind {
            Kind::Sunburst => sunburst,
            Kind::Treemap => treemap,
        };
        let mut animator = Animator::new(kind);
        animator.set_target(
            lay_out(&focus(), Metric::Allocated, 800., 600.).unwrap(),
            false,
        );
        animator
    }

    fn draw(kind: Kind, hovered: Option<Key>, lit: &HashSet<NodeId>) -> Vec<Op> {
        let index = LensIndex::new(Lens::Structure, &focus(), &HashSet::new(), false, 0);
        Scene {
            metric: Metric::Allocated,
            lens: Lens::Structure,
            index: &index,
            palette: &super::super::colors::palette(false, 3),
            light: false,
            width: 800.,
            height: 600.,
            hovered,
            lit,
            center: &Center {
                title: "Disk".into(),
                value: "1 KB".into(),
                caption: None,
            },
            other_label: &|count| format!("{count} others").into(),
        }
        .draw(&settled(kind), kind, &mut |text, size, _| {
            text.chars().count() as f64 * f64::from(size) * 0.55
        })
    }

    fn texts(ops: &[Op]) -> Vec<String> {
        ops.iter()
            .filter_map(|op| match op {
                Op::Text { text, .. } => Some(text.to_string()),
                Op::Fill { .. } => None,
            })
            .collect()
    }

    #[test]
    fn a_pointer_finds_the_shape_drawn_under_it() {
        let animator = settled(Kind::Sunburst);
        let name = |x, y| {
            hit(&animator, Kind::Sunburst, 800., 600., [x, y]).map(|shape| shape.target.mark.key())
        };
        // Just right of twelve o'clock is where the first branch starts.
        assert_eq!(name(410., 190.), Some(Key::Node(2)));
        assert_eq!(name(410., 40.), Some(Key::Node(3)));
        assert_eq!(name(240., 300.), Some(Key::Node(5)));
        assert_eq!(name(390., 190.), Some(Key::Other(Some(1))));
        assert_eq!(name(400., 300.), None);
        assert_eq!(name(4., 4.), None);

        let animator = settled(Kind::Treemap);
        for shape in animator
            .alive()
            .iter()
            .filter(|shape| !shape.target.mark.has_children)
        {
            let [x0, y0, x1, y1] = shape.at;
            let at = [(x0 + x1) / 2., (y0 + y1) / 2.];
            let found = hit(&animator, Kind::Treemap, 800., 600., at).unwrap();
            assert_eq!(found.target.mark.key(), shape.target.mark.key());
        }
        assert!(hit(&animator, Kind::Treemap, 800., 600., [0., 0.]).is_none());
    }

    #[test]
    fn names_and_sizes_are_written_on_the_shapes() {
        let none = HashSet::new();
        let sunburst = texts(&draw(Kind::Sunburst, None, &none));
        for name in ["Disk", "1 KB", "n2", "n3", "n4", "n5"] {
            assert!(
                sunburst.iter().any(|text| text == name),
                "{name} in {sunburst:?}"
            );
        }
        let treemap = texts(&draw(Kind::Treemap, None, &none));
        for name in ["n2", "n3", "8 others"] {
            assert!(
                treemap.iter().any(|text| text == name),
                "{name} in {treemap:?}"
            );
        }
        assert!(treemap.contains(&bytes(300)));
    }

    #[test]
    fn a_hover_lights_one_shape_and_a_selection_everything_inside() {
        let none = HashSet::new();
        for kind in [Kind::Sunburst, Kind::Treemap] {
            let changed = |other: &[Op]| {
                let base = draw(kind, None, &none);
                base.iter()
                    .zip(other)
                    .filter(|(a, b)| a != b && matches!(a, Op::Fill { .. }))
                    .count()
            };
            assert_eq!(changed(&draw(kind, Some(Key::Node(2)), &none)), 1);
            assert_eq!(changed(&draw(kind, None, &HashSet::from([2]))), 3);
        }
    }

    #[test]
    fn a_seam_never_covers_the_slice_it_divides() {
        for span in [0.0005, 0.004, 0.02, 0.3, 6.] {
            let seam = separator(span, 100., 140.);
            assert!(seam <= span * 120. * 0.3);
        }
        assert_eq!(separator(1., 100., 140.), 2.);
    }

    #[test]
    fn the_exported_picture_is_well_formed_and_escapes_names() {
        for kind in [Kind::Sunburst, Kind::Treemap] {
            let mut ops = draw(kind, None, &HashSet::new());
            if let Some(Op::Text { text, .. }) = ops.last_mut() {
                *text = "a <b> & \"c\"".into();
            }
            let svg = to_svg(&ops, 800., 600., false);
            assert!(svg.contains("a &lt;b&gt; &amp; &quot;c&quot;") && !svg.contains("NaN"));
        }
    }
}
