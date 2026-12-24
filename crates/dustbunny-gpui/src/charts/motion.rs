//! Motion between two layouts. Every drawn value approaches the one the layout
//! asks for by `1 - exp(-dt * response)`: no spring, no overshoot, and the same
//! feel at any refresh rate.

use super::Kind;
use super::layout::{Key, Target};
use std::collections::HashMap;
use std::f64::consts::TAU;

const ALPHA_EPSILON: f64 = 0.005;
/// How fast a wedge opens, and how long it waits per ring and per turn.
const REVEAL_RATE: f64 = 2.6;
const STAGGER_PER_RING: f64 = 0.12;
const STAGGER_PER_TURN: f64 = 0.25;
/// How much of its rectangle a new box occupies on its first frame.
const ENTERING_SCALE: f64 = 0.6;

#[derive(Clone, Debug)]
pub struct Shape {
    pub target: Target,
    pub at: [f64; 4],
    pub alpha: f64,
    /// How far the shape has opened: negative while it waits, then 0 to 1.
    pub grow: f64,
}

impl Shape {
    pub fn standing(&self) -> bool {
        self.alpha >= 0.999 && self.grow >= 1.
    }

    fn at_rest(target: Target) -> Self {
        Self {
            at: target.at,
            target,
            alpha: 1.,
            grow: 1.,
        }
    }

    fn entering(target: Target, kind: Kind) -> Self {
        let at = target.at;
        let (at, grow) = match kind {
            Kind::Sunburst => {
                let turn = (at[0] / TAU).clamp(0., 1.);
                let ring = target.mark.depth.max(1) - 1;
                let wait = STAGGER_PER_RING * ring as f64 + STAGGER_PER_TURN * turn;
                (at, -wait)
            }
            Kind::Treemap => {
                let [x0, y0, x1, y1] = at;
                let (cx, cy) = ((x0 + x1) / 2., (y0 + y1) / 2.);
                let half = ENTERING_SCALE / 2.;
                let (w, h) = ((x1 - x0) * half, (y1 - y0) * half);
                ([cx - w, cy - h, cx + w, cy + h], 1.)
            }
        };
        Self {
            target,
            at,
            alpha: 0.,
            grow,
        }
    }

    fn key(&self) -> Key {
        self.target.mark.key()
    }
}

/// How far a wedge has opened from its inner edge: a cubic ease-out.
pub fn ease_out(t: f64) -> f64 {
    1. - (1. - t.clamp(0., 1.)).powi(3)
}

#[derive(Debug, Default)]
pub struct Animator {
    kind: Kind,
    alive: Vec<Shape>,
    fading: Vec<Shape>,
    moving: bool,
}

impl Animator {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    pub fn is_settled(&self) -> bool {
        !self.moving
    }

    pub fn alive(&self) -> &[Shape] {
        &self.alive
    }

    /// Everything to draw, bottom first: what is leaving, what stands, then the
    /// wedges still opening over their neighbours.
    pub fn drawn(&self) -> impl DoubleEndedIterator<Item = &Shape> {
        let sunburst = self.kind == Kind::Sunburst;
        let standing = move |shape: &&Shape| !sunburst || shape.standing();
        self.fading
            .iter()
            .chain(self.alive.iter().filter(standing))
            .chain(self.alive.iter().filter(move |shape| !standing(shape)))
    }

    /// Points the shapes at a layout. Without `animated` it is adopted as it
    /// stands; an empty chart opens instead of moving.
    pub fn set_target(&mut self, targets: Vec<Target>, animated: bool) {
        if !animated {
            self.alive = targets.into_iter().map(Shape::at_rest).collect();
            self.fading.clear();
            self.moving = false;
            return;
        }
        let mut live: HashMap<Key, Shape> = self
            .alive
            .drain(..)
            .map(|shape| (shape.key(), shape))
            .collect();
        // A fresh layout of the same picture is not motion.
        let same = live.len() == targets.len()
            && targets.iter().all(|target| {
                live.get(&target.mark.key()).is_some_and(|shape| {
                    let pairs = shape.target.at.iter().zip(target.at);
                    pairs.into_iter().all(|(a, b)| (a - b).abs() < 1e-9)
                })
            });
        let mut dead: HashMap<Key, Shape> = self
            .fading
            .drain(..)
            .map(|shape| (shape.key(), shape))
            .collect();
        for target in targets {
            let key = target.mark.key();
            let known = live
                .remove(&key)
                .or_else(|| if same { None } else { dead.remove(&key) });
            self.alive.push(match known {
                Some(shape) => Shape { target, ..shape },
                None => Shape::entering(target, self.kind),
            });
        }
        self.fading
            .extend(dead.into_values().chain(live.into_values()));
        self.moving |= !same;
    }

    /// Finishes the motion at once.
    pub fn settle(&mut self) {
        for shape in &mut self.alive {
            (shape.at, shape.alpha, shape.grow) = (shape.target.at, 1., 1.);
        }
        self.fading.clear();
        self.moving = false;
    }

    /// Advances the motion by `dt` seconds.
    pub fn step(&mut self, dt: f64) {
        if !self.moving || dt <= 0. {
            return;
        }
        let (response, epsilon) = match self.kind {
            Kind::Sunburst => (11., [1e-3, 1e-3, 0.5, 0.5]),
            Kind::Treemap => (12., [0.3; 4]),
        };
        let approach = 1. - (-dt * response).exp();
        let mut moving = false;
        for shape in &mut self.alive {
            for ((at, target), epsilon) in shape.at.iter_mut().zip(shape.target.at).zip(epsilon) {
                *at += (target - *at) * approach;
                moving |= (target - *at).abs() > epsilon;
            }
            shape.alpha += (1. - shape.alpha) * approach;
            shape.grow = (shape.grow + dt * REVEAL_RATE).min(1.);
            moving |= shape.alpha < 1. - ALPHA_EPSILON || shape.grow < 1.;
        }
        self.fading.retain_mut(|shape| {
            shape.alpha -= shape.alpha * approach * 1.4 + dt * 0.5;
            shape.alpha > 0.01
        });
        if !moving && self.fading.is_empty() {
            self.settle();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charts::Metric;
    use crate::charts::fixture::{node, other};
    use crate::charts::layout::{sunburst, treemap};
    use crate::services::scan::LayoutNode;

    const FRAME: f64 = 1. / 60.;

    fn targets(kind: Kind, focus: &LayoutNode) -> Vec<Target> {
        let lay_out = match kind {
            Kind::Sunburst => sunburst,
            Kind::Treemap => treemap,
        };
        lay_out(focus, Metric::Allocated, 600., 400.).unwrap()
    }

    fn before() -> LayoutNode {
        let inner = node(2, 70, vec![node(5, 40, vec![]), node(6, 30, vec![])]);
        node(1, 100, vec![inner, node(3, 20, vec![]), other(10, 4)])
    }

    fn run(animator: &mut Animator) -> usize {
        (0..600)
            .find(|_| {
                animator.step(FRAME);
                animator.is_settled()
            })
            .expect("the motion comes to rest")
    }

    #[test]
    fn a_first_chart_opens_and_lands_on_its_layout() {
        for kind in [Kind::Sunburst, Kind::Treemap] {
            let mut animator = Animator::new(kind);
            animator.set_target(targets(kind, &before()), true);
            assert!(animator.drawn().all(|shape| shape.alpha == 0.));
            animator.step(FRAME);
            assert!(!animator.is_settled());
            run(&mut animator);
            assert!(
                animator
                    .drawn()
                    .all(|shape| shape.standing() && shape.at == shape.target.at)
            );

            animator.set_target(targets(kind, &before()), true);
            assert!(animator.is_settled(), "the same picture is not motion");
        }
    }

    #[test]
    fn a_drill_moves_shared_shapes_and_fades_the_rest() {
        for kind in [Kind::Sunburst, Kind::Treemap] {
            let mut animator = Animator::new(kind);
            animator.set_target(targets(kind, &before()), false);
            assert!(animator.is_settled());
            let inner = before().children.remove(0);
            animator.set_target(targets(kind, &inner), true);
            assert_eq!(animator.alive().len(), 2);
            assert_eq!(animator.drawn().count(), 5);
            let mut gap = f64::MAX;
            while !animator.is_settled() {
                animator.step(FRAME);
                let shape = &animator.alive()[1];
                let next = (shape.target.at[0] - shape.at[0]).abs();
                assert!(next <= gap && shape.alpha <= 1.);
                gap = next;
            }
            assert_eq!(animator.drawn().count(), 2);
        }
    }

    #[test]
    fn a_shape_that_comes_back_is_drawn_once() {
        let mut animator = Animator::new(Kind::Treemap);
        animator.set_target(targets(Kind::Treemap, &before()), false);
        let inner = before().children.remove(0);
        animator.set_target(targets(Kind::Treemap, &inner), true);
        animator.step(FRAME);
        animator.set_target(targets(Kind::Treemap, &before()), true);
        assert_eq!(animator.drawn().count(), 5);
        animator.settle();
        assert!(animator.is_settled());
    }

    #[test]
    fn outer_rings_open_after_inner_ones() {
        let mut animator = Animator::new(Kind::Sunburst);
        animator.set_target(targets(Kind::Sunburst, &before()), true);
        for _ in 0..4 {
            animator.step(FRAME);
        }
        let grow: Vec<_> = animator.alive().iter().map(|shape| shape.grow).collect();
        assert!(grow[0] > 0. && grow[3] < grow[0]);
        assert_eq!((ease_out(-1.), ease_out(2.)), (0., 1.));
        assert!(ease_out(0.5) > 0.8);
    }
}
