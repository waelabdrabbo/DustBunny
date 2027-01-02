use super::draw::{Center, Op, Scene, Widths, hit, paint, to_svg};
use super::layout::{Mark, inner_radius, is_entry, sunburst, treemap};
use super::lenses::{Lens, LensIndex};
use super::motion::Animator;
use super::{Kind, Metric, colors, is_synthetic};
use crate::components::{Hint, Hinted as _, control};
use crate::format::{bytes, count, percent, short_name};
use crate::i18n::{t, t_with};
use crate::services::scan::LayoutNode;
use crate::theme::{FS_BODY, FS_META, FS_MICRO, RADIUS_SM, is_light, tokens};
use dustbunny_core::tree::NodeId;
use gpui::{
    Bounds, Context, CursorStyle, EventEmitter, FocusHandle, FontWeight, HitboxBehavior,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, Role,
    SharedString, Subscription, Window, canvas, deferred, div, prelude::*, px,
};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DRAG_THRESHOLD: f64 = 9.;
const CLICK_PAUSE: Duration = Duration::from_millis(300);
const TOOLTIP_WIDTH: f32 = 205.;

/// What the chart shows; the page that owns it sends a new one on a change.
#[derive(Clone)]
pub struct ChartInput {
    pub kind: Kind,
    pub focus: Rc<LayoutNode>,
    pub metric: Metric,
    pub lens: Lens,
    pub reclaimable: Rc<HashSet<NodeId>>,
    pub selected: Rc<HashSet<NodeId>>,
    /// The row under the pointer in a list beside the chart.
    pub hovered: Option<NodeId>,
    pub caption: Option<SharedString>,
    pub can_go_up: bool,
    pub can_group: bool,
    pub can_carry: bool,
}

/// An entry picked up from the chart.
#[derive(Clone, Debug, PartialEq)]
pub struct CarryItem {
    pub id: NodeId,
    pub name: SharedString,
    pub is_dir: bool,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChartEvent {
    Hover(Option<NodeId>),
    Select(Option<NodeId>),
    /// Opens the folder a deeper file is in and selects the file there.
    SelectIn {
        folder: NodeId,
        file: NodeId,
    },
    /// Opens a folder as the new centre.
    Focus(NodeId),
    Reveal(NodeId),
    /// Opens the remainder as its own chart.
    Group,
    /// Opens the remainder of a deeper folder.
    GroupIn(NodeId),
    Up,
    CarryStart(CarryItem, Point<Pixels>),
    CarryMove(Point<Pixels>),
    /// Where the entry was let go, or none when the drag was given up.
    CarryEnd(Option<Point<Pixels>>),
}

struct Drag {
    item: CarryItem,
    from: Point<Pixels>,
    active: bool,
}

pub struct Chart {
    input: Option<ChartInput>,
    animator: Animator,
    widths: Widths,
    bounds: Bounds<Pixels>,
    /// The layout no longer matches the input.
    relayout: bool,
    size: [f64; 2],
    last_frame: Option<Instant>,
    hovered: Option<(Rc<Mark>, Point<Pixels>)>,
    reported: Option<NodeId>,
    drag: Option<Drag>,
    quiet_until: Option<Instant>,
    up: FocusHandle,
    _escape: Subscription,
}

impl EventEmitter<ChartEvent> for Chart {}

impl Chart {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            input: None,
            animator: Animator::default(),
            widths: Widths::default(),
            bounds: Bounds::default(),
            relayout: false,
            size: [0.; 2],
            last_frame: None,
            hovered: None,
            reported: None,
            drag: None,
            quiet_until: None,
            up: cx.focus_handle().tab_stop(true),
            _escape: cx.observe_keystrokes(|this: &mut Self, event, _, cx| {
                if event.keystroke.key == "escape" {
                    this.cancel_drag(cx);
                }
            }),
        }
    }

    pub fn set(&mut self, input: ChartInput, cx: &mut Context<Self>) {
        let Some(old) = &self.input else {
            self.animator = Animator::new(input.kind);
            self.input = Some(input);
            self.relayout = true;
            cx.notify();
            return;
        };
        if old.kind != input.kind {
            self.animator = Animator::new(input.kind);
            self.relayout = true;
        }
        self.relayout |= !Rc::ptr_eq(&old.focus, &input.focus) || old.metric != input.metric;
        let changed = self.relayout
            || old.lens != input.lens
            || old.hovered != input.hovered
            || old.caption != input.caption
            || old.selected != input.selected
            || old.reclaimable != input.reclaimable
            || (old.can_go_up, old.can_group, old.can_carry)
                != (input.can_go_up, input.can_group, input.can_carry);
        self.input = Some(input);
        if changed {
            cx.notify();
        }
    }

    /// The marks for this frame, after moving the shapes on to it.
    fn frame(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<Op> {
        self.bounds = bounds;
        let size = [bounds.size.width, bounds.size.height].map(|side| f64::from(f32::from(side)));
        let Some(input) = &self.input else {
            return Vec::new();
        };
        if self.relayout || self.size != size {
            let lay_out = match input.kind {
                Kind::Sunburst => sunburst,
                Kind::Treemap => treemap,
            };
            if let Some(targets) = lay_out(&input.focus, input.metric, size[0], size[1]) {
                // A pane that only changes size carries its picture along; a
                // drill moves it.
                let moves = self.relayout || !self.animator.is_settled();
                self.animator
                    .set_target(targets, moves && !cx.reduce_motion());
                self.relayout = false;
            }
            self.size = size;
        }
        if self.animator.is_settled() {
            self.last_frame = None;
        } else if cx.reduce_motion() {
            self.animator.settle();
        } else {
            let now = Instant::now();
            let last = self.last_frame.replace(now);
            let dt = last.map_or(1. / 60., |last| (now - last).as_secs_f64().min(0.05));
            self.animator.step(dt);
            window.request_animation_frame();
        }
        self.ops(window, cx)
    }

    fn ops(&mut self, window: &Window, cx: &Context<Self>) -> Vec<Op> {
        let Some(input) = &self.input else {
            return Vec::new();
        };
        let light = is_light(cx);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |now| now.as_secs() as i64);
        let index = LensIndex::new(input.lens, &input.focus, &input.reclaimable, light, now);
        let branches = input.focus.children.iter().filter(|child| !child.is_other);
        let palette = colors::palette(light, branches.count());
        let lit: HashSet<_> = input
            .selected
            .iter()
            .copied()
            .chain(self.hovered.is_none().then_some(input.hovered).flatten())
            .collect();
        let center = Center {
            title: title(&input.focus, cx),
            value: bytes(input.metric.of(&input.focus)).into(),
            caption: input.caption.clone(),
        };
        let scene = Scene {
            metric: input.metric,
            lens: input.lens,
            index: &index,
            palette: &palette,
            light,
            width: self.size[0],
            height: self.size[1],
            hovered: self.hovered.as_ref().map(|(mark, _)| mark.key()),
            lit: &lit,
            center: &center,
            other_label: &|items| {
                let count = count(u64::from(items));
                t_with(cx, "chart.otherShort", &[("count", &count)])
            },
        };
        let widths = &mut self.widths;
        scene.draw(&self.animator, input.kind, &mut |text, size, weight| {
            widths.measure(text, size, weight, window, cx)
        })
    }

    /// The chart at rest as a standalone picture.
    pub fn picture(&mut self, window: &Window, cx: &mut Context<Self>) -> String {
        self.animator.settle();
        self.hovered = None;
        let ops = self.ops(window, cx);
        cx.notify();
        to_svg(&ops, self.size[0], self.size[1], is_light(cx))
    }

    pub fn contains(&self, at: Point<Pixels>) -> bool {
        self.bounds.contains(&at)
    }

    fn hit(&self, at: Point<Pixels>) -> Option<Rc<Mark>> {
        let kind = self.input.as_ref()?.kind;
        let at = at - self.bounds.origin;
        let at = [at.x, at.y].map(|side| f64::from(f32::from(side)));
        let shape = hit(&self.animator, kind, self.size[0], self.size[1], at)?;
        Some(shape.target.mark.clone())
    }

    fn pointer_moved(&mut self, at: Point<Pixels>, inside: bool, cx: &mut Context<Self>) {
        if let Some(drag) = &mut self.drag {
            let moved = at - drag.from;
            let far = f64::from(f32::from(moved.x)).hypot(f64::from(f32::from(moved.y)));
            if !drag.active && far >= DRAG_THRESHOLD {
                drag.active = true;
                let item = drag.item.clone();
                self.hovered = None;
                cx.emit(ChartEvent::CarryStart(item, at));
                cx.notify();
            }
        }
        if self.drag.as_ref().is_some_and(|drag| drag.active) {
            cx.emit(ChartEvent::CarryMove(at));
            return;
        }
        let hit = inside.then(|| self.hit(at)).flatten();
        let key = |mark: &Rc<Mark>| mark.key();
        let before = self.hovered.as_ref().map(|(mark, _)| key(mark));
        if before.is_some() || hit.is_some() {
            cx.notify();
        }
        let over = hit.as_ref().and_then(|mark| {
            let named = !mark.node.is_other && !is_synthetic(mark.node.id);
            let group = mark.node.is_other && mark.depth == 1;
            if named {
                Some(mark.top_id())
            } else {
                group.then_some(mark.node.id)
            }
        });
        self.hovered = hit.map(|mark| (mark, at));
        if self.reported != over {
            self.reported = over;
            cx.emit(ChartEvent::Hover(over));
        }
    }

    fn pressed(&mut self, event: &MouseDownEvent) {
        let Some(input) = self.input.as_ref().filter(|input| input.can_carry) else {
            return;
        };
        let metric = input.metric;
        self.drag = self
            .hit(event.position)
            .filter(|mark| is_entry(&mark.node))
            .map(|mark| Drag {
                item: CarryItem {
                    id: mark.node.id,
                    name: mark.node.name.clone().into(),
                    is_dir: mark.node.is_dir,
                    bytes: metric.of(&mark.node),
                },
                from: event.position,
                active: false,
            });
    }

    fn released(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.drag.take().is_some_and(|drag| drag.active) {
            self.quiet_until = Some(Instant::now() + CLICK_PAUSE);
            cx.emit(ChartEvent::CarryEnd(Some(at)));
        }
    }

    fn cancel_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag.take().is_some_and(|drag| drag.active) {
            self.quiet_until = Some(Instant::now() + CLICK_PAUSE);
            cx.emit(ChartEvent::CarryEnd(None));
        }
    }

    fn clicked(&mut self, at: Point<Pixels>, clicks: usize, cx: &mut Context<Self>) {
        if self.quiet_until.is_some_and(|until| Instant::now() < until) {
            return;
        }
        let Some(mark) = self.hit(at) else {
            cx.emit(ChartEvent::Select(None));
            return;
        };
        let node = &mark.node;
        let is_file = is_entry(node) && !node.is_dir;
        let opens = !is_file || mark.depth > 1;
        if clicks == 1 && opens && self.hovered.take().is_some() {
            cx.emit(ChartEvent::Hover(None));
            cx.notify();
        }
        let input = self.input.as_ref();
        if clicks > 1 {
            // The first click may have put another shape under the pointer.
            let picked = input.is_some_and(|input| input.selected.contains(&node.id));
            if clicks == 2 && is_file && picked {
                cx.emit(ChartEvent::Reveal(node.id));
            }
        } else if node.is_other {
            if let Some(folder) = mark.parent.as_ref().filter(|_| mark.depth > 1) {
                cx.emit(ChartEvent::GroupIn(folder.node.id));
            } else if input.is_some_and(|input| input.can_group) {
                cx.emit(ChartEvent::Group);
            }
        } else if is_file {
            let folder = mark.parent.as_ref().filter(|_| mark.depth > 1);
            cx.emit(match folder {
                Some(folder) => ChartEvent::SelectIn {
                    folder: folder.node.id,
                    file: node.id,
                },
                None => ChartEvent::Select(Some(node.id)),
            });
        } else {
            cx.emit(ChartEvent::Focus(node.id));
        }
    }

    fn tooltip(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let (input, (mark, at)) = (self.input.as_ref()?, self.hovered.as_ref()?);
        let at = *at - self.bounds.origin;
        let room = self.bounds.size;
        let left = (at.x + px(14.))
            .min(room.width - px(TOOLTIP_WIDTH + 10.))
            .max(px(8.));
        let top = (at.y + px(14.)).min(room.height - px(76.)).max(px(8.));
        let node = &mark.node;
        let size = input.metric.of(node);
        let total = input.metric.of(&input.focus).max(1);
        let name = if node.is_other {
            let count = count(u64::from(node.other_count));
            t_with(cx, "chart.otherShort", &[("count", &count)])
        } else {
            short_name(&node.name).to_owned().into()
        };
        let colors = tokens(cx);
        Some(deferred(
            div()
                .debug_selector(|| "chart-tooltip".into())
                .absolute()
                .left(left)
                .top(top)
                .w(px(TOOLTIP_WIDTH))
                .px(px(12.))
                .py(px(10.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .rounded(RADIUS_SM)
                .bg(colors.surface_raised)
                .shadow(colors.shadow_dialog.clone())
                .child(
                    div()
                        .truncate()
                        .text_size(FS_BODY)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
                .child(
                    div()
                        .text_size(FS_META)
                        .text_color(colors.accent_text)
                        .child(bytes(size)),
                )
                .child(
                    div()
                        .text_size(FS_MICRO)
                        .text_color(colors.muted)
                        .child(percent(size as f64 / total as f64, 1)),
                ),
        ))
    }

    fn center_button(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let input = self.input.as_ref()?;
        if !input.can_go_up || input.kind != Kind::Sunburst || self.size[0] <= 0. {
            return None;
        }
        let radius = inner_radius(self.size[0], self.size[1]) as f32;
        let hover = tokens(cx).row_hover;
        let label = t(cx, "chart.backToParent");
        Some(
            div()
                .absolute()
                .left(px(self.size[0] as f32 / 2. - radius))
                .top(px(self.size[1] as f32 / 2. - radius))
                .child(
                    control("chart-up", Some(&self.up), cx)
                        .debug_selector(|| "chart-up".into())
                        .size(px(radius * 2.))
                        .rounded_full()
                        .hover(|style| style.bg(hover))
                        .aria_label(label.clone())
                        .hinted(Hint::sentence(label), Some(&self.up))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChartEvent::Up))),
                ),
        )
    }
}

fn title(node: &LayoutNode, cx: &gpui::App) -> SharedString {
    if node.name.is_empty() {
        t(cx, "inspector.allLocations")
    } else {
        short_name(&node.name).to_owned().into()
    }
}

impl Render for Chart {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = self.input.as_ref().map(|input| {
            let kind = match input.kind {
                Kind::Sunburst => "chart.sunburst",
                Kind::Treemap => "chart.treemap",
            };
            let size = bytes(input.metric.of(&input.focus));
            let mut label = format!("{}: {}, {size}", t(cx, kind), title(&input.focus, cx));
            if let Some(caption) = &input.caption {
                label.push(' ');
                label.push_str(caption);
            }
            label
        });
        let clickable = self.hovered.is_some();
        let this = cx.entity();
        div()
            .id("chart")
            .debug_selector(|| "chart".into())
            .relative()
            .size_full()
            .role(Role::Image)
            .aria_label(label.unwrap_or_default())
            .when(clickable, |this| this.cursor(CursorStyle::PointingHand))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, _, _| this.pressed(event)),
            )
            .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                this.clicked(event.position(), event.click_count(), cx);
            }))
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, cx| {
                        let ops = this.update(cx, |this, cx| this.frame(bounds, window, cx));
                        paint(&ops, bounds, window, cx);
                        // The carry leaves the chart, so the window reports it.
                        let chart = this.downgrade();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase.bubble() {
                                let inside = hitbox.is_hovered(window);
                                let _ = chart.update(cx, |this, cx| {
                                    this.pointer_moved(event.position, inside, cx);
                                });
                            }
                        });
                        let chart = this.downgrade();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                            if phase.capture() && event.button == MouseButton::Left {
                                let _ = chart.update(cx, |this, cx| {
                                    this.released(event.position, cx);
                                });
                            }
                        });
                    },
                )
                .size_full(),
            )
            .children(self.center_button(cx))
            .children(self.tooltip(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charts::fixture::{node, other};
    use crate::i18n::set_locale;
    use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, point, size};
    use std::cell::RefCell;

    type Log = Rc<RefCell<Vec<ChartEvent>>>;

    fn open(kind: Kind, cx: &mut TestAppContext) -> (Entity<Chart>, Log, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            set_locale(Some("en"), cx);
            crate::theme::set_theme(dustbunny_core::settings::Theme::Dark, cx);
            cx.set_reduce_motion(true);
        });
        let inner = node(2, 500, vec![node(3, 300, vec![]), node(4, 200, vec![])]);
        let file = LayoutNode {
            is_dir: false,
            ..node(5, 400, vec![])
        };
        let focus = Rc::new(node(1, 1_000, vec![inner, file, other(100, 8)]));
        let log = Log::default();
        let events = log.clone();
        let (chart, cx) = cx.add_window_view(|_, cx| {
            let mut chart = Chart::new(cx);
            chart.set(
                ChartInput {
                    kind,
                    focus,
                    metric: Metric::Allocated,
                    lens: Lens::Structure,
                    reclaimable: Rc::default(),
                    selected: Rc::default(),
                    hovered: None,
                    caption: None,
                    can_go_up: true,
                    can_group: true,
                    can_carry: true,
                },
                cx,
            );
            chart
        });
        cx.update(|_, cx| {
            cx.subscribe(&chart, move |_, event: &ChartEvent, _| {
                events.borrow_mut().push(event.clone())
            })
            .detach();
        });
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.run_until_parked();
        (chart, log, cx)
    }

    #[gpui::test]
    fn clicks_open_a_folder_or_the_remainder_and_go_up(cx: &mut TestAppContext) {
        let (_, log, cx) = open(Kind::Sunburst, cx);
        let none = Modifiers::default();
        cx.simulate_click(point(px(410.), px(40.)), none);
        cx.simulate_click(point(px(390.), px(190.)), none);
        cx.simulate_click(point(px(4.), px(4.)), none);
        cx.simulate_click(point(px(400.), px(300.)), none);
        let events: Vec<_> = log
            .take()
            .into_iter()
            .filter(|event| !matches!(event, ChartEvent::Hover(_)))
            .collect();
        assert_eq!(
            events,
            [
                ChartEvent::Focus(3),
                ChartEvent::Group,
                ChartEvent::Select(None),
                ChartEvent::Up,
            ]
        );
    }

    #[gpui::test]
    fn a_click_selects_a_file_where_it_is_and_a_second_one_reveals_it(cx: &mut TestAppContext) {
        let (chart, log, cx) = open(Kind::Treemap, cx);
        let deep = LayoutNode {
            is_dir: false,
            ..node(6, 600, vec![])
        };
        let mut click = |children, selected: &[NodeId], clicks| {
            let input = chart.read_with(cx, |chart, _| chart.input.clone().unwrap());
            chart.update(cx, |chart, cx| {
                let input = ChartInput {
                    focus: Rc::new(node(1, 600, children)),
                    selected: Rc::new(selected.iter().copied().collect()),
                    ..input
                };
                chart.set(input, cx);
            });
            cx.run_until_parked();
            log.take();
            chart.update(cx, |chart, cx| {
                chart.clicked(point(px(400.), px(300.)), clicks, cx);
            });
            cx.run_until_parked();
            log.take()
        };
        let nested = vec![node(2, 600, vec![deep.clone()])];
        let rest = vec![node(2, 600, vec![other(600, 9)])];
        assert_eq!(click(rest, &[], 1), [ChartEvent::GroupIn(2)]);
        let select_in = ChartEvent::SelectIn { folder: 2, file: 6 };
        assert_eq!(click(nested.clone(), &[], 1), [select_in]);
        assert_eq!(click(nested, &[], 2), []);
        let top = vec![deep];
        assert_eq!(click(top.clone(), &[], 1), [ChartEvent::Select(Some(6))]);
        assert_eq!(click(top.clone(), &[], 2), []);
        assert_eq!(click(top, &[6], 2), [ChartEvent::Reveal(6)]);
    }

    #[gpui::test]
    fn a_hover_names_the_shape_and_a_drag_carries_it_out(cx: &mut TestAppContext) {
        let (chart, log, cx) = open(Kind::Treemap, cx);
        let none = Modifiers::default();
        let start = chart.read_with(cx, |chart, _| {
            let shapes = chart.animator.alive();
            let file = shapes.iter().find(|shape| shape.target.mark.node.id == 5);
            let [x0, y0, x1, y1] = file.unwrap().at.map(|side| px(side as f32));
            point((x0 + x1) / 2., (y0 + y1) / 2.)
        });
        cx.simulate_mouse_move(start, None, none);
        cx.run_until_parked();
        assert!(cx.debug_bounds("chart-tooltip").is_some());
        assert_eq!(log.take(), [ChartEvent::Hover(Some(5))]);

        cx.simulate_mouse_down(start, MouseButton::Left, none);
        let near = start + point(px(3.), px(3.));
        cx.simulate_mouse_move(near, MouseButton::Left, none);
        assert!(log.take().is_empty());
        let out = point(px(400.), px(900.));
        cx.simulate_mouse_move(out, MouseButton::Left, none);
        cx.simulate_mouse_up(out, MouseButton::Left, none);
        let item = CarryItem {
            id: 5,
            name: "n5".into(),
            is_dir: false,
            bytes: 400,
        };
        assert_eq!(
            log.take(),
            [
                ChartEvent::CarryStart(item, out),
                ChartEvent::CarryMove(out),
                ChartEvent::CarryEnd(Some(out)),
            ]
        );
    }
}
