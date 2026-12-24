//! The sunburst and treemap: layout, motion, drawing and pointer handling.

pub mod colors;
mod draw;
mod labels;
mod layout;
pub mod lenses;
mod motion;
mod view;

pub use view::{CarryItem, Chart, ChartEvent, ChartInput};

use crate::services::scan::LayoutNode;
use dustbunny_core::tree::NodeId;

/// Ids from here up stand for things the scan holds no entry for: hidden
/// space, folded groups and remainders.
pub const SYNTHETIC: NodeId = 0xF000_0000;

pub fn is_synthetic(id: NodeId) -> bool {
    id >= SYNTHETIC
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Sunburst,
    Treemap,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Metric {
    #[default]
    Allocated,
    Logical,
}

impl Metric {
    pub fn logical(self) -> bool {
        self == Self::Logical
    }

    pub fn of(self, node: &LayoutNode) -> u64 {
        if self.logical() {
            node.size
        } else {
            node.allocated
        }
    }
}

#[cfg(test)]
pub(crate) mod fixture {
    use super::*;

    pub fn node(id: NodeId, bytes: u64, children: Vec<LayoutNode>) -> LayoutNode {
        LayoutNode {
            id,
            name: format!("n{id}"),
            kind: "dir",
            size: bytes,
            allocated: bytes,
            mtime: 0,
            file_count: 1,
            dir_count: 0,
            flags: 0,
            is_dir: true,
            is_other: false,
            other_count: 0,
            ext_group: None,
            children,
        }
    }

    pub fn other(bytes: u64, count: u32) -> LayoutNode {
        LayoutNode {
            is_dir: false,
            is_other: true,
            other_count: count,
            name: String::new(),
            ..node(NodeId::MAX - 1, bytes, Vec::new())
        }
    }
}
