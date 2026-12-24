//! Divides a folder's bytes into rings or boxes.

use super::{Metric, is_synthetic};
use crate::services::scan::LayoutNode;
use dustbunny_core::tree::NodeId;
use std::f64::consts::TAU;
use std::rc::Rc;

/// The thinnest ring a slice may have and still be a target.
const MIN_RING: f64 = 8.;
const PANE_PADDING: f64 = 10.;
/// Where the centre disc ends, as a fraction of the outer radius.
const CENTER_FRACTION: f64 = 0.2;
const MIN_PANE: f64 = 40.;

const OUTER_PADDING: f64 = 4.;
const INNER_PADDING: f64 = 2.;
const SQUARIFY_RATIO: f64 = 1.618;
/// Height of the strip a nested box gives its name and size.
const HEADER_HEIGHT: f64 = 18.;
/// The smallest box that can spare a header and still show its children.
const HEADER_MIN: (f64, f64) = (64., 44.);

/// What a shape stands for, independent of where it is drawn. Remainders share
/// one id, so they are known by the folder that holds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Node(NodeId),
    Other(Option<NodeId>),
}

/// The entry behind a shape. It outlives its layout, so a shape that fades out
/// can still be drawn and named.
#[derive(Debug)]
pub struct Mark {
    pub node: LayoutNode,
    pub parent: Option<Rc<Mark>>,
    /// Palette slot of the top folder it belongs to; none for a remainder.
    pub branch: Option<usize>,
    pub depth: usize,
    pub has_children: bool,
}

impl Mark {
    pub fn key(&self) -> Key {
        if self.node.is_other {
            Key::Other(self.parent.as_ref().map(|parent| parent.node.id))
        } else {
            Key::Node(self.node.id)
        }
    }

    pub fn lineage(&self) -> impl Iterator<Item = &Mark> {
        std::iter::successors(Some(self), |mark| mark.parent.as_deref())
    }

    /// The entry at the first level that this one belongs to.
    pub fn top_id(&self) -> NodeId {
        self.lineage()
            .find(|mark| mark.depth == 1)
            .unwrap_or(self)
            .node
            .id
    }
}

/// A shape as a layout asks for it. `at` is `[start angle, end angle, inner
/// radius, outer radius]` in a sunburst and `[left, top, right, bottom]` in a
/// treemap.
#[derive(Clone, Debug)]
pub struct Target {
    pub mark: Rc<Mark>,
    pub at: [f64; 4],
    /// Height of the strip a folder reserves for its name, or zero.
    pub header: f64,
}

struct Tree {
    mark: Rc<Mark>,
    value: f64,
    children: Vec<Tree>,
}

fn tree(focus: &LayoutNode, metric: Metric, max_depth: usize) -> Tree {
    fn build(
        node: &LayoutNode,
        parent: Option<&Rc<Mark>>,
        branch: Option<usize>,
        metric: Metric,
        max_depth: usize,
    ) -> Tree {
        let depth = parent.map_or(0, |parent| parent.depth + 1);
        let nested = depth < max_depth && !node.is_other;
        let children: &[LayoutNode] = if nested { &node.children } else { &[] };
        let mark = Rc::new(Mark {
            node: shallow(node),
            parent: parent.cloned(),
            branch,
            depth,
            has_children: !children.is_empty(),
        });
        Tree {
            value: metric.of(node) as f64,
            children: children
                .iter()
                .enumerate()
                .map(|(index, child)| {
                    let branch = match (child.is_other, depth) {
                        (true, _) => None,
                        (false, 0) => Some(index),
                        _ => branch,
                    };
                    build(child, Some(&mark), branch, metric, max_depth)
                })
                .collect(),
            mark,
        }
    }
    build(focus, None, None, metric, max_depth)
}

fn shallow(node: &LayoutNode) -> LayoutNode {
    LayoutNode {
        name: node.name.clone(),
        ext_group: node.ext_group.clone(),
        children: Vec::new(),
        ..*node
    }
}

fn height(node: &LayoutNode) -> usize {
    if node.is_other {
        return 0;
    }
    node.children
        .iter()
        .map(|child| 1 + height(child))
        .max()
        .unwrap_or(0)
}

pub fn outer_radius(width: f64, height: f64) -> f64 {
    (width.min(height) / 2. - PANE_PADDING).max(20.)
}

pub fn inner_radius(width: f64, height: f64) -> f64 {
    outer_radius(width, height) * CENTER_FRACTION
}

/// Lays out one sunburst. Every child is drawn, however thin; rings share one
/// thickness, so a short pane draws fewer of them and deeper entries keep
/// their bytes in the slice that holds them.
pub fn sunburst(focus: &LayoutNode, metric: Metric, width: f64, pane: f64) -> Option<Vec<Target>> {
    if width < MIN_PANE || pane < MIN_PANE {
        return None;
    }
    let inner = inner_radius(width, pane);
    let available = outer_radius(width, pane) - inner;
    let fit = ((available / MIN_RING) as usize).max(1);
    let depth = height(focus).clamp(1, fit);
    let thickness = available / depth as f64;
    let mut out = Vec::new();
    let mut ring = vec![(tree(focus, metric, depth), 0., TAU)];
    while !ring.is_empty() {
        let mut next = Vec::new();
        for (parent, start, end) in ring {
            let per_byte = if parent.value > 0. {
                (end - start) / parent.value
            } else {
                0.
            };
            let mut angle = start;
            for child in parent.children {
                let (from, to) = (angle, angle + child.value * per_byte);
                angle = to;
                if child.value > 0. {
                    let inner = inner + thickness * (child.mark.depth - 1) as f64;
                    out.push(Target {
                        mark: child.mark.clone(),
                        at: [from, to, inner, inner + thickness],
                        header: 0.,
                    });
                    next.push((child, from, to));
                }
            }
        }
        ring = next;
    }
    Some(out)
}

type Box4 = [f64; 4];

fn collapse(rect: Box4) -> Box4 {
    let [mut x0, mut y0, mut x1, mut y1] = rect;
    if x1 < x0 {
        x0 = (x0 + x1) / 2.;
        x1 = x0;
    }
    if y1 < y0 {
        y0 = (y0 + y1) / 2.;
        y1 = y0;
    }
    [x0, y0, x1, y1]
}

/// Lays out one treemap: squarified boxes on whole pixels, with a header strip
/// on every folder that can spare one.
pub fn treemap(focus: &LayoutNode, metric: Metric, width: f64, pane: f64) -> Option<Vec<Target>> {
    if width < MIN_PANE || pane < MIN_PANE {
        return None;
    }
    let mut out = Vec::new();
    let half = INNER_PADDING / 2.;
    let mut level = vec![(tree(focus, metric, usize::MAX), [0., 0., width, pane])];
    while !level.is_empty() {
        let mut next = Vec::new();
        for (node, [x0, y0, x1, y1]) in level {
            let depth = node.mark.depth;
            let spares = !node.children.is_empty()
                && depth > 0
                && x1 - x0 >= HEADER_MIN.0
                && y1 - y0 >= HEADER_MIN.1;
            let header = if spares { HEADER_HEIGHT } else { 0. };
            if depth > 0 && node.value > 0. {
                out.push(Target {
                    mark: node.mark.clone(),
                    at: [x0, y0, x1, y1].map(f64::round),
                    header,
                });
            }
            let top = if spares { header } else { OUTER_PADDING };
            let area = collapse([
                x0 + OUTER_PADDING - half,
                y0 + top - half,
                x1 - OUTER_PADDING + half,
                y1 - OUTER_PADDING + half,
            ]);
            let boxes = squarify(&node.children, node.value, area);
            next.extend(
                node.children
                    .into_iter()
                    .zip(boxes)
                    .map(|(child, [x0, y0, x1, y1])| {
                        let inset = [x0 + half, y0 + half, x1 - half, y1 - half];
                        (child, collapse(inset))
                    }),
            );
        }
        level = next;
    }
    Some(out)
}

fn squarify(nodes: &[Tree], mut value: f64, [mut x0, mut y0, x1, y1]: Box4) -> Vec<Box4> {
    let mut out = Vec::with_capacity(nodes.len());
    let mut first = 0;
    while first < nodes.len() {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let mut end = first;
        let mut sum = 0.;
        while end < nodes.len() && sum == 0. {
            sum = nodes[end].value;
            end += 1;
        }
        let (mut least, mut most) = (sum, sum);
        let alpha = (dy / dx).max(dx / dy) / (value * SQUARIFY_RATIO);
        let worst = |sum: f64, least: f64, most: f64| {
            let beta = sum * sum * alpha;
            (most / beta).max(beta / least)
        };
        let mut ratio = worst(sum, least, most);
        while end < nodes.len() {
            let next = nodes[end].value;
            let (low, high) = (least.min(next), most.max(next));
            let wider = worst(sum + next, low, high);
            if wider > ratio {
                break;
            }
            (least, most, ratio) = (low, high, wider);
            sum += next;
            end += 1;
        }
        let across = dx < dy;
        let extent = if across { dy } else { dx };
        let thickness = if value > 0. {
            extent * sum / value
        } else {
            extent
        };
        let along = if across { dx } else { dy };
        let per_byte = if sum > 0. { along / sum } else { 0. };
        let mut position = if across { x0 } else { y0 };
        for node in &nodes[first..end] {
            let next = position + node.value * per_byte;
            out.push(if across {
                [position, y0, next, y0 + thickness]
            } else {
                [x0, position, x0 + thickness, next]
            });
            position = next;
        }
        if across {
            y0 += thickness;
        } else {
            x0 += thickness;
        }
        value -= sum;
        first = end;
    }
    out
}

/// Whether a shape opens or selects an entry the scan holds.
pub fn is_entry(node: &LayoutNode) -> bool {
    !node.is_other && !is_synthetic(node.id) && node.ext_group.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charts::fixture::{node, other};

    fn sample() -> LayoutNode {
        let inner = node(2, 600, vec![node(3, 400, vec![]), other(200, 9)]);
        node(1, 1_000, vec![inner, node(4, 399, vec![]), other(1, 3)])
    }

    #[test]
    fn a_sunburst_keeps_every_byte_and_every_sibling() {
        let slices = sunburst(&sample(), Metric::Allocated, 500., 400.).unwrap();
        let keys: Vec<_> = slices.iter().map(|slice| slice.mark.key()).collect();
        assert_eq!(
            keys,
            [
                Key::Node(2),
                Key::Node(4),
                Key::Other(Some(1)),
                Key::Node(3),
                Key::Other(Some(2)),
            ]
        );
        let spans: Vec<_> = slices.iter().map(|s| (s.at[1] - s.at[0]) / TAU).collect();
        for (span, share) in spans.iter().zip([0.6, 0.399, 0.001, 0.4, 0.2]) {
            assert!((span - share).abs() < 1e-9);
        }
        let widths: Vec<_> = slices.iter().map(|s| s.at[3] - s.at[2]).collect();
        assert!(widths.iter().all(|width| (width - widths[0]).abs() < 1e-9));
        assert_eq!(slices[3].at[3], outer_radius(500., 400.));
        assert_eq!(slices[3].mark.branch, Some(0));
        assert_eq!(slices[4].mark.branch, None);
        assert_eq!(slices[4].mark.top_id(), 2);
    }

    #[test]
    fn a_short_pane_draws_only_the_rings_that_fit() {
        let deep = (2..40).fold(node(1, 9, vec![]), |child, id| node(id, 9, vec![child]));
        let slices = sunburst(&deep, Metric::Logical, 120., 120.).unwrap();
        assert_eq!(slices.len(), 5);
        assert!(slices.iter().all(|s| s.at[3] - s.at[2] >= MIN_RING));
        assert!(sunburst(&deep, Metric::Logical, 39., 120.).is_none());
        assert!(treemap(&deep, Metric::Logical, 120., 39.).is_none());
    }

    #[test]
    fn a_treemap_nests_boxes_without_overlap_and_keeps_their_share() {
        let children: Vec<_> = (0..12)
            .map(|i| node(10 + i, 1_200 - 90 * u64::from(i), vec![]))
            .collect();
        let total = children.iter().map(|child| child.size).sum();
        let root = node(1, total, vec![node(2, total, children)]);
        let boxes = treemap(&root, Metric::Allocated, 640., 480.).unwrap();
        assert_eq!(boxes.len(), 13);
        let [x0, y0, x1, y1] = boxes[0].at;
        assert_eq!(boxes[0].header, HEADER_HEIGHT);
        let area = |at: Box4| (at[2] - at[0]) * (at[3] - at[1]);
        for (index, tile) in boxes[1..].iter().enumerate() {
            let at = tile.at;
            assert!(at[0] >= x0 && at[1] >= y0 + HEADER_HEIGHT - 1. && at[2] <= x1 && at[3] <= y1);
            for other in &boxes[index + 2..] {
                let b = other.at;
                assert!(at[2] <= b[0] || b[2] <= at[0] || at[3] <= b[1] || b[3] <= at[1]);
            }
        }
        let ratio = area(boxes[1].at) / area(boxes[12].at);
        let expected = boxes[1].mark.node.size as f64 / boxes[12].mark.node.size as f64;
        assert!((ratio / expected - 1.).abs() < 0.25, "{ratio} {expected}");
    }
}
