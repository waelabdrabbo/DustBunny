use dustbunny_core::tree::NodeId;
use std::collections::HashSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub ids: Vec<NodeId>,
    /// The row a Shift-click extends from.
    anchor: Option<NodeId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Replace,
    Extend,
    Toggle,
}

impl Pick {
    pub fn of(modifiers: gpui::Modifiers) -> Self {
        if modifiers.shift {
            Self::Extend
        } else if modifiers.platform || modifiers.control {
            Self::Toggle
        } else {
            Self::Replace
        }
    }
}

impl Selection {
    pub fn one(id: NodeId) -> Self {
        Self {
            ids: vec![id],
            anchor: Some(id),
        }
    }

    pub fn all(order: &[NodeId]) -> Self {
        Self {
            ids: order.to_vec(),
            anchor: order.first().copied(),
        }
    }

    /// A plain click replaces the selection, Shift extends it from the anchor,
    /// and Cmd or Ctrl toggles one row.
    pub fn pick(&mut self, order: &[NodeId], id: NodeId, pick: Pick) {
        let place = |id| order.iter().position(|other| *other == id);
        match pick {
            Pick::Toggle if self.ids.contains(&id) => {
                self.ids.retain(|other| *other != id);
                if self.anchor == Some(id) {
                    self.anchor = self.ids.first().copied();
                }
            }
            Pick::Toggle => {
                self.ids.push(id);
                self.anchor = Some(id);
            }
            Pick::Extend => match (self.anchor.and_then(place), place(id)) {
                (Some(from), Some(to)) => {
                    self.ids = order[from.min(to)..=from.max(to)].to_vec();
                }
                _ => *self = Self::one(id),
            },
            Pick::Replace => *self = Self::one(id),
        }
    }

    /// The selected rows in list order, or the focused one when none is.
    pub fn acted(&self, order: &[NodeId], focused: Option<NodeId>) -> Vec<NodeId> {
        if self.ids.is_empty() {
            return focused.into_iter().collect();
        }
        let chosen: HashSet<_> = self.ids.iter().collect();
        order
            .iter()
            .copied()
            .filter(|id| chosen.contains(id))
            .collect()
    }

    /// Drops the rows the list no longer has.
    pub fn prune(&mut self, order: &[NodeId]) -> bool {
        let before = self.ids.len();
        if before == 0 {
            return false;
        }
        let present: HashSet<_> = order.iter().collect();
        self.ids.retain(|id| present.contains(id));
        if !self.anchor.is_some_and(|id| present.contains(&id)) {
            self.anchor = self.ids.first().copied();
        }
        self.ids.len() != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_replace_extend_and_toggle_and_lost_rows_leave() {
        let order = [1, 2, 3, 4, 5];
        let mut picked = Selection::default();
        assert_eq!(picked.acted(&order, Some(4)), [4]);
        picked.pick(&order, 4, Pick::Replace);
        picked.pick(&order, 2, Pick::Extend);
        assert_eq!(picked.ids, [2, 3, 4]);
        picked.pick(&order, 5, Pick::Extend);
        assert_eq!(picked.ids, [4, 5]);
        picked.pick(&order, 1, Pick::Toggle);
        assert_eq!(picked.acted(&order, None), [1, 4, 5]);
        picked.pick(&order, 1, Pick::Toggle);
        assert_eq!(picked.anchor, Some(4));
        assert!(picked.prune(&[5, 1]));
        assert_eq!((picked.ids.clone(), picked.anchor), (vec![5], Some(5)));
        assert!(!picked.prune(&[5]));
    }
}
