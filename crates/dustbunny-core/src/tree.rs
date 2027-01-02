//! The mutable scan tree.
//!
//! Node IDs are stable for the lifetime of a session, including while the live
//! watcher inserts and removes entries. Directories keep their children in
//! separate vectors so live updates do not require renumbering the arena.

use crate::paths::OsBytes;
use crate::platform::{EntryKind, FLAG_DENIED, FLAG_HARDLINK_DUP, FLAG_PARTIAL, FLAG_SCAN_ROOT};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub type NodeId = u32;
pub const NO_NODE: NodeId = u32::MAX;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub parent: NodeId,
    pub name_off: u32,
    pub name_len: u32,
    pub kind: EntryKind,
    pub flags: u16,
    /// For files: logical size. For directories: rolled-up logical size.
    pub size: u64,
    /// For files: allocated bytes. For directories: rolled-up allocated bytes.
    pub allocated: u64,
    /// Files and directories in this subtree, including this directory.
    pub file_count: u32,
    pub dir_count: u32,
    pub mtime: i64,
    /// Index into `Tree::dirs` when this is a directory, else `NO_NODE`.
    pub dir_index: u32,
    /// ASCII letter/digit mask used by search prefiltering.
    pub mask: u64,
    pub dead: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DirData {
    pub children: Vec<NodeId>,
}

#[derive(Clone, Debug, Default)]
struct HardlinkGroup {
    allocated: u64,
    nodes: Vec<NodeId>,
}

#[derive(Clone, Debug, Default)]
struct HardlinkTracker {
    by_identity: HashMap<(u64, u64), HardlinkGroup>,
    by_node: HashMap<NodeId, (u64, u64)>,
}

/// The entries of one hard-linked file, which a stored tree leaves out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkGroup {
    pub identity: (u64, u64),
    pub allocated: u64,
    pub nodes: Vec<NodeId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tree {
    pub nodes: Vec<Node>,
    #[serde(with = "serde_bytes")]
    pub names: Vec<u8>,
    pub dirs: Vec<DirData>,
    pub root_id: NodeId,
    pub dead_count: u32,
    pub total_logical: u64,
    pub total_allocated: u64,
    pub total_files: u32,
    pub total_dirs: u32,
    #[serde(skip)]
    hardlinks: HardlinkTracker,
}

#[derive(Clone, Debug)]
pub struct NewEntry {
    pub name: Vec<u8>,
    pub kind: EntryKind,
    pub flags: u16,
    pub size: u64,
    pub allocated: u64,
    pub mtime: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ChildSort {
    #[default]
    AllocatedDesc,
    SizeDesc,
    MtimeDesc,
    NameAsc,
}

impl Tree {
    pub fn new() -> Self {
        let mut tree = Self {
            nodes: Vec::new(),
            names: Vec::new(),
            dirs: Vec::new(),
            root_id: 0,
            dead_count: 0,
            total_logical: 0,
            total_allocated: 0,
            total_files: 0,
            total_dirs: 0,
            hardlinks: HardlinkTracker::default(),
        };
        let root = tree.push_node(Node {
            parent: 0,
            name_off: 0,
            name_len: 0,
            kind: EntryKind::Directory,
            flags: 0,
            size: 0,
            allocated: 0,
            file_count: 0,
            dir_count: 1,
            mtime: 0,
            dir_index: 0,
            mask: 0,
            dead: false,
        });
        debug_assert_eq!(root, 0);
        tree.dirs.push(DirData::default());
        tree
    }

    fn push_node(&mut self, node: Node) -> NodeId {
        let id = self.nodes.len() as NodeId;
        self.nodes.push(node);
        id
    }

    fn intern_name(&mut self, name: &[u8]) -> (u32, u32) {
        let offset = self.names.len() as u32;
        self.names.extend_from_slice(name);
        (offset, name.len() as u32)
    }

    pub fn name_bytes(&self, id: NodeId) -> &[u8] {
        let node = &self.nodes[id as usize];
        let start = node.name_off as usize;
        let end = start + node.name_len as usize;
        &self.names[start..end]
    }

    pub fn name(&self, id: NodeId) -> String {
        String::from_utf8_lossy(self.name_bytes(id)).into_owned()
    }

    pub fn kind(&self, id: NodeId) -> EntryKind {
        self.nodes[id as usize].kind
    }

    pub fn is_dir(&self, id: NodeId) -> bool {
        self.nodes[id as usize].kind == EntryKind::Directory
    }

    pub fn is_root(&self, id: NodeId) -> bool {
        self.nodes[id as usize].flags & FLAG_SCAN_ROOT != 0
    }

    pub fn is_virtual_root(&self, id: NodeId) -> bool {
        id == self.root_id
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id as usize).filter(|n| !n.dead)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.get_mut(id as usize).filter(|n| !n.dead)
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        if !self.is_dir(id) {
            return &[];
        }
        let node = &self.nodes[id as usize];
        match self.dirs.get(node.dir_index as usize) {
            Some(dir) => &dir.children,
            None => &[],
        }
    }

    pub fn child_count(&self, id: NodeId) -> usize {
        self.children(id)
            .iter()
            .filter(|&&child| !self.nodes[child as usize].dead)
            .count()
    }

    pub fn add_scan_root(&mut self, path: &Path, size: u64, allocated: u64, mtime: i64) -> NodeId {
        let name = OsBytes::from_path(path).0;

        self.insert_entry(
            self.root_id,
            NewEntry {
                name,
                kind: EntryKind::Directory,
                flags: FLAG_SCAN_ROOT,
                size,
                allocated,
                mtime,
            },
        )
        .expect("virtual root must exist and accept children")
    }

    /// Insert a new child. Directory entries start with their own roll-up
    /// counts; file entries contribute their logical and allocated sizes to
    /// every ancestor immediately.
    pub fn insert_entry(&mut self, parent: NodeId, entry: NewEntry) -> Option<NodeId> {
        if !self.is_dir(parent) || self.nodes.get(parent as usize)?.dead {
            return None;
        }
        let (name_off, name_len) = self.intern_name(&entry.name);
        let mask = ascii_mask(&entry.name);
        let is_dir = entry.kind == EntryKind::Directory;
        let dir_index = if is_dir {
            let index = self.dirs.len() as u32;
            self.dirs.push(DirData::default());
            index
        } else {
            NO_NODE
        };
        let (file_delta, dir_delta) = match entry.kind {
            EntryKind::Directory => (0, 1),
            _ => (1, 0),
        };
        let id = self.push_node(Node {
            parent,
            name_off,
            name_len,
            kind: entry.kind,
            flags: entry.flags,
            size: if is_dir { 0 } else { entry.size },
            allocated: if is_dir { 0 } else { entry.allocated },
            file_count: file_delta,
            dir_count: dir_delta,
            mtime: entry.mtime,
            dir_index,
            mask,
            dead: false,
        });
        let parent_node = &mut self.nodes[parent as usize];
        let parent_dir = parent_node.dir_index as usize;
        self.dirs[parent_dir].children.push(id);
        self.propagate(parent, entry.size, entry.allocated, file_delta, dir_delta);
        self.nodes[parent as usize].flags |= entry.flags & FLAG_PARTIAL;
        self.sync_bottom();
        Some(id)
    }

    /// Insert a batch of children into one directory and roll up their totals once.
    pub fn insert_entries_batch<I>(&mut self, parent: NodeId, entries: I) -> Vec<NodeId>
    where
        I: IntoIterator<Item = NewEntry>,
    {
        if !self.is_dir(parent) || self.nodes.get(parent as usize).is_none_or(|node| node.dead) {
            return Vec::new();
        }
        let iter = entries.into_iter();
        let (lower, _) = iter.size_hint();
        let parent_dir = self.nodes[parent as usize].dir_index as usize;
        if lower > 0 {
            self.nodes.reserve(lower);
            self.dirs[parent_dir].children.reserve(lower);
        }
        let mut inserted = Vec::with_capacity(lower);
        let mut total_size = 0u64;
        let mut total_allocated = 0u64;
        let mut total_files = 0u32;
        let mut total_dirs = 0u32;
        let mut partial_flags = 0u16;

        for entry in iter {
            let (name_off, name_len) = self.intern_name(&entry.name);
            let mask = ascii_mask(&entry.name);
            let is_dir = entry.kind == EntryKind::Directory;
            let dir_index = if is_dir {
                let index = self.dirs.len() as u32;
                self.dirs.push(DirData::default());
                index
            } else {
                NO_NODE
            };
            let (file_delta, dir_delta) = match entry.kind {
                EntryKind::Directory => (0, 1),
                _ => (1, 0),
            };
            let node_size = if is_dir { 0 } else { entry.size };
            let node_allocated = if is_dir { 0 } else { entry.allocated };
            let id = self.push_node(Node {
                parent,
                name_off,
                name_len,
                kind: entry.kind,
                flags: entry.flags,
                size: node_size,
                allocated: node_allocated,
                file_count: file_delta,
                dir_count: dir_delta,
                mtime: entry.mtime,
                dir_index,
                mask,
                dead: false,
            });
            self.dirs[parent_dir].children.push(id);
            total_size = total_size.saturating_add(entry.size);
            total_allocated = total_allocated.saturating_add(entry.allocated);
            total_files = total_files.saturating_add(file_delta);
            total_dirs = total_dirs.saturating_add(dir_delta);
            partial_flags |= entry.flags & FLAG_PARTIAL;
            inserted.push(id);
        }

        if !inserted.is_empty() {
            self.propagate(parent, total_size, total_allocated, total_files, total_dirs);
            self.nodes[parent as usize].flags |= partial_flags;
            self.sync_bottom();
        }
        inserted
    }

    fn propagate(
        &mut self,
        parent: NodeId,
        size_delta: u64,
        alloc_delta: u64,
        file_delta: u32,
        dir_delta: u32,
    ) {
        let mut current = parent;
        loop {
            let node = &mut self.nodes[current as usize];
            if size_delta > 0 {
                node.size = node.size.saturating_add(size_delta);
            }
            if alloc_delta > 0 {
                node.allocated = node.allocated.saturating_add(alloc_delta);
            }
            if file_delta > 0 {
                node.file_count = node.file_count.saturating_add(file_delta);
            }
            if dir_delta > 0 {
                node.dir_count = node.dir_count.saturating_add(dir_delta);
            }
            if current == self.root_id {
                break;
            }
            current = self.nodes[current as usize].parent;
        }
    }

    fn sync_bottom(&mut self) {
        let root = &self.nodes[self.root_id as usize];
        self.total_logical = root.size;
        self.total_allocated = root.allocated;
        self.total_files = root.file_count;
        self.total_dirs = root.dir_count.saturating_sub(1);
    }

    pub fn update_file_metadata(
        &mut self,
        id: NodeId,
        size: u64,
        allocated: u64,
        mtime: i64,
    ) -> bool {
        let Some(node) = self.nodes.get(id as usize) else {
            return false;
        };
        if node.dead || node.kind == EntryKind::Directory {
            return false;
        }
        let parent = node.parent;
        let old_size = node.size;
        let old_alloc = node.allocated;
        {
            let node = &mut self.nodes[id as usize];
            node.size = size;
            node.allocated = allocated;
            node.mtime = mtime;
        }
        if size >= old_size {
            self.propagate(parent, size - old_size, 0, 0, 0);
        } else {
            self.shrink_ancestors(parent, old_size - size, 0);
        }
        if allocated >= old_alloc {
            self.propagate(parent, 0, allocated - old_alloc, 0, 0);
        } else {
            self.shrink_ancestors(parent, 0, old_alloc - allocated);
        }
        self.sync_bottom();
        true
    }

    fn shrink_ancestors(&mut self, parent: NodeId, size_delta: u64, alloc_delta: u64) {
        let mut current = parent;
        loop {
            let node = &mut self.nodes[current as usize];
            node.size = node.size.saturating_sub(size_delta);
            node.allocated = node.allocated.saturating_sub(alloc_delta);
            if current == self.root_id {
                break;
            }
            current = self.nodes[current as usize].parent;
        }
    }

    /// Mark a node and all descendants dead and detach the subtree. Returns the
    /// number of nodes removed. The scan root and virtual root cannot be
    /// removed through this method.
    pub fn remove_subtree(&mut self, id: NodeId) -> Option<u32> {
        let parent = self.nodes.get(id as usize)?.parent;
        let dead = self.kill_subtree(id)?;
        self.detach_children(parent, &HashSet::from([id]));
        Some(dead)
    }

    /// Remove several children of `parent` with their subtrees, detaching them
    /// in one pass over the parent's children. Ids that are not live children
    /// of `parent` are ignored. Returns the number of nodes removed.
    pub fn remove_children(&mut self, parent: NodeId, ids: &[NodeId]) -> u32 {
        let mut removed = HashSet::with_capacity(ids.len());
        let mut dead = 0u32;
        for &id in ids {
            if self.nodes.get(id as usize).map(|node| node.parent) != Some(parent) {
                continue;
            }
            if let Some(count) = self.kill_subtree(id) {
                removed.insert(id);
                dead = dead.saturating_add(count);
            }
        }
        if !removed.is_empty() {
            self.detach_children(parent, &removed);
        }
        dead
    }

    /// Remove any set of nodes with their subtrees, detaching each parent's
    /// children in one pass. Dead ids and roots are ignored. Returns the number
    /// of nodes removed.
    pub fn remove_nodes(&mut self, ids: &[NodeId]) -> u32 {
        let mut by_parent: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for &id in ids {
            if let Some(node) = self.nodes.get(id as usize)
                && !node.dead
            {
                by_parent.entry(node.parent).or_default().push(id);
            }
        }
        by_parent
            .into_iter()
            .map(|(parent, children)| self.remove_children(parent, &children))
            .fold(0u32, u32::saturating_add)
    }

    fn detach_children(&mut self, parent: NodeId, ids: &HashSet<NodeId>) {
        if let Some(parent_node) = self.nodes.get(parent as usize)
            && parent_node.kind == EntryKind::Directory
            && let Some(dir) = self.dirs.get_mut(parent_node.dir_index as usize)
        {
            dir.children.retain(|child| !ids.contains(child));
        }
    }

    /// Mark a subtree dead and take it out of its ancestors' totals, leaving
    /// its id in the parent's children for the caller to detach.
    fn kill_subtree(&mut self, id: NodeId) -> Option<u32> {
        let node = self.nodes.get(id as usize)?.clone();
        if node.dead || id == self.root_id || self.is_root(id) {
            return None;
        }
        let removed_nodes = node.dir_count.saturating_add(node.file_count);
        let parent = node.parent;
        let mut stack = vec![id];
        let mut dead = 0u32;
        let mut lost_primaries: Vec<(u64, u64)> = Vec::new();
        while let Some(current) = stack.pop() {
            let n = &mut self.nodes[current as usize];
            if n.dead {
                continue;
            }
            let was_primary = n.flags & FLAG_HARDLINK_DUP == 0 && n.allocated > 0;
            n.dead = true;
            dead += 1;
            if let Some(identity) = self.hardlinks.by_node.remove(&current)
                && was_primary
            {
                lost_primaries.push(identity);
            }
            if n.kind == EntryKind::Directory {
                let dir_index = n.dir_index as usize;
                if let Some(dir) = self.dirs.get_mut(dir_index) {
                    stack.extend(dir.children.iter().copied());
                    dir.children.clear();
                }
            }
        }
        self.shrink_ancestors(parent, node.size, node.allocated);
        {
            let mut current = parent;
            loop {
                let n = &mut self.nodes[current as usize];
                n.file_count = n.file_count.saturating_sub(node.file_count);
                n.dir_count = n.dir_count.saturating_sub(node.dir_count);
                if current == self.root_id {
                    break;
                }
                current = self.nodes[current as usize].parent;
            }
        }
        for identity in lost_primaries {
            self.promote_hardlink(identity);
        }
        self.dead_count = self.dead_count.saturating_add(dead.max(removed_nodes));
        self.sync_bottom();
        Some(dead)
    }

    pub fn has_live_hardlink(&self, identity: (u64, u64)) -> bool {
        self.hardlinks
            .by_identity
            .get(&identity)
            .is_some_and(|group| {
                group
                    .nodes
                    .iter()
                    .any(|&node_id| !self.nodes[node_id as usize].dead)
            })
    }

    /// Whether a live link of `identity` other than `except` already carries
    /// the group's bytes.
    pub fn has_other_counted_hardlink(&self, identity: (u64, u64), except: NodeId) -> bool {
        self.hardlinks
            .by_identity
            .get(&identity)
            .is_some_and(|group| {
                group.nodes.iter().any(|&node_id| {
                    let node = &self.nodes[node_id as usize];
                    node_id != except && !node.dead && node.flags & FLAG_HARDLINK_DUP == 0
                })
            })
    }

    pub fn register_hardlink(&mut self, identity: (u64, u64), id: NodeId, allocated: u64) {
        self.hardlinks.by_node.insert(id, identity);
        let group = self.hardlinks.by_identity.entry(identity).or_default();
        if allocated > 0 {
            group.allocated = allocated;
        }
        if !group.nodes.contains(&id) {
            group.nodes.push(id);
        }
    }

    pub fn link_groups(&self) -> Vec<LinkGroup> {
        self.hardlinks
            .by_identity
            .iter()
            .map(|(&identity, group)| LinkGroup {
                identity,
                allocated: group.allocated,
                nodes: group.nodes.clone(),
            })
            .collect()
    }

    /// Put back the groups of the tree this one was stored from.
    pub fn restore_link_groups(&mut self, groups: Vec<LinkGroup>) {
        for group in groups {
            for node in group.nodes {
                if (node as usize) < self.nodes.len() {
                    self.register_hardlink(group.identity, node, group.allocated);
                }
            }
        }
    }

    /// Give every entry the id the same path has in `earlier`, so ids handed out
    /// from that tree stay good. An id whose path is gone stays behind dead.
    pub fn keep_ids_of(&mut self, earlier: &Tree) {
        let kept = earlier.nodes.len();
        let mut ids = vec![NO_NODE; self.nodes.len()];
        ids[self.root_id as usize] = earlier.root_id;
        let mut pairs = vec![(earlier.root_id, self.root_id)];
        let mut named: HashMap<&[u8], NodeId> = HashMap::new();
        while let Some((old, new)) = pairs.pop() {
            named.clear();
            let children = earlier.children(old).iter();
            named.extend(children.map(|&child| (earlier.name_bytes(child), child)));
            for &child in self.children(new) {
                let Some(&same) = named.get(self.name_bytes(child)) else {
                    continue;
                };
                if earlier.is_dir(same) == self.is_dir(child) {
                    ids[child as usize] = same;
                    if self.is_dir(child) {
                        pairs.push((same, child));
                    }
                }
            }
        }
        let mut next = kept as NodeId;
        for id in &mut ids {
            if *id == NO_NODE {
                *id = next;
                next += 1;
            }
        }

        let gone = Node {
            parent: earlier.root_id,
            name_off: 0,
            name_len: 0,
            kind: EntryKind::File,
            flags: 0,
            size: 0,
            allocated: 0,
            file_count: 0,
            dir_count: 0,
            mtime: 0,
            dir_index: NO_NODE,
            mask: 0,
            dead: true,
        };
        let count = self.nodes.len();
        let mut nodes = vec![gone; next as usize];
        for (node, &id) in self.nodes.drain(..).zip(&ids) {
            nodes[id as usize] = Node {
                parent: ids[node.parent as usize],
                ..node
            };
        }
        self.dead_count += (nodes.len() - count) as u32;
        self.nodes = nodes;
        self.root_id = earlier.root_id;
        for child in self.dirs.iter_mut().flat_map(|dir| &mut dir.children) {
            *child = ids[*child as usize];
        }
        let groups = self.link_groups();
        self.hardlinks = HardlinkTracker::default();
        self.restore_link_groups(
            groups
                .into_iter()
                .map(|group| LinkGroup {
                    nodes: group.nodes.iter().map(|&id| ids[id as usize]).collect(),
                    ..group
                })
                .collect(),
        );
    }

    pub fn update_hardlink_allocated(&mut self, identity: (u64, u64), allocated: u64) {
        if let Some(group) = self.hardlinks.by_identity.get_mut(&identity) {
            group.allocated = allocated;
        }
    }

    pub fn set_flag(&mut self, id: NodeId, flag: u16, enabled: bool) {
        if let Some(node) = self.nodes.get_mut(id as usize) {
            if enabled {
                node.flags |= flag;
            } else {
                node.flags &= !flag;
            }
        }
    }

    fn promote_hardlink(&mut self, identity: (u64, u64)) {
        let Some(group) = self.hardlinks.by_identity.get_mut(&identity) else {
            return;
        };
        group
            .nodes
            .retain(|&node_id| !self.nodes[node_id as usize].dead);
        if group.nodes.is_empty() {
            self.hardlinks.by_identity.remove(&identity);
            return;
        }
        let already_billed = group
            .nodes
            .iter()
            .any(|&node_id| self.nodes[node_id as usize].flags & FLAG_HARDLINK_DUP == 0);
        if already_billed {
            return;
        }
        let allocated = group.allocated;
        let survivor = group.nodes[0];
        let node = &mut self.nodes[survivor as usize];
        node.flags &= !FLAG_HARDLINK_DUP;
        let parent = node.parent;
        let old_alloc = node.allocated;
        node.allocated = allocated;
        if allocated > old_alloc {
            self.propagate(parent, 0, allocated - old_alloc, 0, 0);
        }
    }

    pub fn mark_flag(&mut self, id: NodeId, flag: u16) {
        if let Some(node) = self.nodes.get_mut(id as usize) {
            node.flags |= flag;
        }
    }

    pub fn mark_partial_up(&mut self, id: NodeId) {
        let mut current = id;
        loop {
            let node = &mut self.nodes[current as usize];
            node.flags |= FLAG_PARTIAL;
            if current == self.root_id {
                break;
            }
            current = node.parent;
        }
    }

    /// Derive every partial mark again from the folders still refused.
    pub fn refresh_partial(&mut self) {
        let mut refused = Vec::new();
        for (id, node) in self.nodes.iter_mut().enumerate() {
            node.flags &= !FLAG_PARTIAL;
            if !node.dead && node.flags & FLAG_DENIED != 0 {
                refused.push(id as NodeId);
            }
        }
        for id in refused {
            self.mark_partial_up(id);
        }
    }

    pub fn set_denied(&mut self, id: NodeId) {
        if let Some(node) = self.nodes.get_mut(id as usize) {
            node.flags |= FLAG_DENIED;
        }
        self.mark_partial_up(id);
    }

    fn live_children(&self, id: NodeId) -> Vec<NodeId> {
        self.children(id)
            .iter()
            .copied()
            .filter(|&child| !self.nodes[child as usize].dead)
            .collect()
    }

    /// Ordering used by both the full sort and the top-N selection, so a chart
    /// shows the same rows either way. Names compare as bytes, so sorting does
    /// not build a display string for every comparison.
    fn compare_children(&self, sort: ChildSort, left: NodeId, right: NodeId) -> std::cmp::Ordering {
        let left_node = &self.nodes[left as usize];
        let right_node = &self.nodes[right as usize];
        match sort {
            ChildSort::AllocatedDesc => right_node
                .allocated
                .cmp(&left_node.allocated)
                .then_with(|| self.name_bytes(left).cmp(self.name_bytes(right))),
            ChildSort::SizeDesc => right_node
                .size
                .cmp(&left_node.size)
                .then_with(|| self.name_bytes(left).cmp(self.name_bytes(right))),
            ChildSort::MtimeDesc => right_node
                .mtime
                .cmp(&left_node.mtime)
                .then_with(|| self.name_bytes(left).cmp(self.name_bytes(right))),
            ChildSort::NameAsc => self.name_bytes(left).cmp(self.name_bytes(right)),
        }
    }

    fn compare_name_asc(&self, left: NodeId, right: NodeId) -> std::cmp::Ordering {
        let left_bytes = self.name_bytes(left);
        let right_bytes = self.name_bytes(right);
        let ord = if left_bytes.is_ascii() && right_bytes.is_ascii() {
            left_bytes
                .iter()
                .map(u8::to_ascii_lowercase)
                .cmp(right_bytes.iter().map(u8::to_ascii_lowercase))
        } else {
            self.name(left)
                .to_lowercase()
                .cmp(&self.name(right).to_lowercase())
        };
        ord.then_with(|| left.cmp(&right))
    }

    pub fn children_sorted(&self, id: NodeId, sort: ChildSort) -> Vec<NodeId> {
        let mut out = self.live_children(id);
        if sort == ChildSort::NameAsc {
            out.sort_unstable_by(|left, right| self.compare_name_asc(*left, *right));
            return out;
        }
        out.sort_unstable_by(|left, right| self.compare_children(sort, *left, *right));
        out
    }

    /// The `limit` highest-ranked children, best first. Only the wanted slice is
    /// ordered: a folder with tens of thousands of entries must not pay for a
    /// full sort when a chart or a page needs a dozen rows.
    pub fn top_children(&self, id: NodeId, sort: ChildSort, limit: usize) -> Vec<NodeId> {
        let mut children = self.live_children(id);
        self.partial_sort_children(&mut children, sort, limit);
        children
    }

    pub fn filtered_children_page(
        &self,
        id: NodeId,
        sort: ChildSort,
        needle: &str,
        limit: usize,
    ) -> (Vec<NodeId>, usize) {
        let needle_lower = needle.to_lowercase();
        let ascii_needle = needle_lower.is_ascii().then_some(needle_lower.as_bytes());
        let mut matched: Vec<NodeId> = self
            .children(id)
            .iter()
            .copied()
            .filter(|&child| {
                if self.nodes[child as usize].dead {
                    return false;
                }
                let raw = self.name_bytes(child);
                if let Some(needle_bytes) = ascii_needle
                    && raw.is_ascii()
                {
                    return contains_ascii_case_insensitive(raw, needle_bytes);
                }
                self.name(child).to_lowercase().contains(&needle_lower)
            })
            .collect();
        let total = matched.len();
        self.partial_sort_children(&mut matched, sort, limit);
        (matched, total)
    }

    fn partial_sort_children(&self, children: &mut Vec<NodeId>, sort: ChildSort, limit: usize) {
        if sort == ChildSort::NameAsc {
            if limit < children.len() {
                children.select_nth_unstable_by(limit, |left, right| {
                    self.compare_name_asc(*left, *right)
                });
                children.truncate(limit);
            }
            children.sort_unstable_by(|left, right| self.compare_name_asc(*left, *right));
            return;
        }
        if limit < children.len() {
            children.select_nth_unstable_by(limit, |left, right| {
                self.compare_children(sort, *left, *right)
            });
            children.truncate(limit);
        }
        children.sort_unstable_by(|left, right| self.compare_children(sort, *left, *right));
    }

    /// Append the full path of a node as platform-native bytes into `out`.
    pub fn path_bytes_into(&self, id: NodeId, out: &mut Vec<u8>) {
        if id == self.root_id {
            return;
        }
        let mut stack_chain = [0u32; 32];
        let mut stack_len = 0usize;
        let mut heap_chain: Vec<NodeId> = Vec::new();
        let mut current = id;
        loop {
            if heap_chain.is_empty() && stack_len < stack_chain.len() {
                stack_chain[stack_len] = current;
                stack_len += 1;
            } else {
                if heap_chain.is_empty() {
                    heap_chain.reserve(stack_len + 16);
                    heap_chain.extend_from_slice(&stack_chain[..stack_len]);
                }
                heap_chain.push(current);
            }
            let node = &self.nodes[current as usize];
            if node.flags & FLAG_SCAN_ROOT != 0 || current == self.root_id {
                break;
            }
            current = node.parent;
        }

        let chain: &[NodeId] = if heap_chain.is_empty() {
            &stack_chain[..stack_len]
        } else {
            &heap_chain
        };
        let Some(&first) = chain.last() else {
            return;
        };
        let sep = std::path::MAIN_SEPARATOR as u8;
        let first_bytes = self.name_bytes(first);
        let mut total_len = first_bytes.len();
        for &node_id in chain[..chain.len() - 1].iter().rev() {
            total_len += 1 + self.name_bytes(node_id).len();
        }
        out.reserve(total_len);
        out.extend_from_slice(first_bytes);
        for &node_id in chain[..chain.len() - 1].iter().rev() {
            let component = self.name_bytes(node_id);
            if component.is_empty() {
                continue;
            }
            let needs_sep = match out.last().copied() {
                None => false,
                Some(b'/') => false,
                #[cfg(windows)]
                Some(b'\\') => false,
                Some(_) => true,
            };
            if needs_sep {
                out.push(sep);
            }
            out.extend_from_slice(component);
        }
    }

    /// Full path of a node as platform-native bytes.
    pub fn path_bytes(&self, id: NodeId) -> Vec<u8> {
        let mut out = Vec::new();
        self.path_bytes_into(id, &mut out);
        out
    }

    pub fn path(&self, id: NodeId) -> PathBuf {
        OsBytes::from(self.path_bytes(id)).into_path_buf()
    }

    pub fn display_path(&self, id: NodeId) -> String {
        let bytes = self.path_bytes(id);
        match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(err) => OsBytes::from(err.into_bytes()).display(),
        }
    }

    /// A display path for a remote source keeps forward slashes on every
    /// platform; local paths stay native.
    pub fn display_path_for(&self, id: NodeId, posix: bool) -> String {
        let path = self.display_path(id);
        if posix { path.replace('\\', "/") } else { path }
    }

    pub fn set_mtime(&mut self, id: NodeId, mtime: i64) {
        if let Some(node) = self.nodes.get_mut(id as usize)
            && !node.dead
        {
            node.mtime = mtime;
        }
    }

    pub fn find_child(&self, parent: NodeId, name: &[u8]) -> Option<NodeId> {
        self.children(parent)
            .iter()
            .copied()
            .find(|&child| !self.nodes[child as usize].dead && self.name_bytes(child) == name)
    }

    /// Resolve an absolute path to a node by walking scan roots by component.
    /// Used by the live watcher, where events are few compared to a full scan.
    pub fn find_by_path(&self, path: &Path) -> Option<NodeId> {
        for root in self.scan_roots() {
            let root_path = self.path(root);
            let Ok(rest) = path.strip_prefix(&root_path) else {
                continue;
            };
            let mut current = root;
            for component in rest.components() {
                let name = OsBytes::from_os(component.as_os_str());
                current = self.find_child(current, &name.0)?;
            }
            return Some(current);
        }
        None
    }

    /// Nearest existing ancestor for a path, starting with the path itself.
    pub fn nearest_existing(&self, path: &Path) -> Option<NodeId> {
        let mut current = path;
        loop {
            if let Some(node) = self.find_by_path(current) {
                return Some(node);
            }
            current = current.parent()?;
        }
    }

    /// Depth-first count of nodes, useful for diagnostics/tests.
    pub fn live_node_count(&self) -> usize {
        self.nodes.iter().filter(|n| !n.dead).count()
    }

    pub fn scan_roots(&self) -> Vec<NodeId> {
        self.children(self.root_id)
            .iter()
            .copied()
            .filter(|&id| self.is_root(id) && !self.nodes[id as usize].dead)
            .collect()
    }

    /// A node that is a good default focus for charts.
    pub fn default_focus(&self) -> NodeId {
        let roots = self.scan_roots();
        if roots.len() == 1 {
            roots[0]
        } else {
            self.root_id
        }
    }

    pub fn fit_to_root(&self, node: Option<NodeId>) -> NodeId {
        let Some(node) = node else {
            return self.default_focus();
        };
        if node as usize >= self.nodes.len() || self.nodes[node as usize].dead {
            return self.default_focus();
        }
        node
    }

    pub fn ensure_consistent(&self) -> bool {
        let mut sum_size = 0u64;
        let mut sum_alloc = 0u64;
        let mut sum_files = 0u32;
        let mut sum_dirs = 0u32;
        for (id, node) in self.nodes.iter().enumerate() {
            if node.dead {
                continue;
            }
            if id != self.root_id as usize && (node.parent as usize) >= id {
                return false;
            }
            if node.kind == EntryKind::Directory {
                sum_dirs += 1;
                if self.dirs.get(node.dir_index as usize).is_none() {
                    return false;
                }
            } else {
                sum_files += 1;
                sum_size += node.size;
                sum_alloc += node.allocated;
            }
        }
        let root = &self.nodes[self.root_id as usize];
        root.size == sum_size
            && root.allocated == sum_alloc
            && root.file_count == sum_files
            && root.dir_count == sum_dirs
    }
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

fn contains_ascii_case_insensitive(haystack: &[u8], needle_lower: &[u8]) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.len() < needle_lower.len() {
        return false;
    }
    let first = needle_lower[0];
    let limit = haystack.len() - needle_lower.len();
    for start in 0..=limit {
        if haystack[start].to_ascii_lowercase() == first
            && haystack[start + 1..start + needle_lower.len()]
                .iter()
                .zip(&needle_lower[1..])
                .all(|(h, n)| h.to_ascii_lowercase() == *n)
        {
            return true;
        }
    }
    false
}

/// Build a 64-bit ASCII letter/digit mask. Non-ASCII names deliberately return
/// zero so the search engine does not incorrectly prefilter them out.
pub fn ascii_mask(name: &[u8]) -> u64 {
    let mut mask = 0u64;
    for byte in name {
        let b = byte.to_ascii_lowercase();
        if b.is_ascii_lowercase() {
            mask |= 1u64 << (b - b'a');
        } else if b.is_ascii_digit() {
            mask |= 1u64 << (26 + (b - b'0'));
        }
    }
    mask
}

/// Mask used for query prefiltering; returns None when the query contains
/// non-ASCII characters that the mask cannot represent.
pub fn query_mask(query: &str) -> Option<u64> {
    let mut mask = 0u64;
    let mut has_ascii = false;
    for byte in query.bytes() {
        let b = byte.to_ascii_lowercase();
        if b.is_ascii_lowercase() {
            mask |= 1u64 << (b - b'a');
            has_ascii = true;
        } else if b.is_ascii_digit() {
            mask |= 1u64 << (26 + (b - b'0'));
            has_ascii = true;
        }
    }
    if !has_ascii || !query.is_ascii() {
        None
    } else {
        Some(mask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{FLAG_DENIED, FLAG_SCAN_ROOT};

    fn file(name: &str, size: u64, alloc: u64) -> NewEntry {
        NewEntry {
            name: name.as_bytes().to_vec(),
            kind: EntryKind::File,
            flags: 0,
            size,
            allocated: alloc,
            mtime: 1,
        }
    }

    fn dir(name: &str) -> NewEntry {
        NewEntry {
            name: name.as_bytes().to_vec(),
            kind: EntryKind::Directory,
            flags: 0,
            size: 0,
            allocated: 0,
            mtime: 1,
        }
    }

    #[test]
    fn inserts_and_aggregates() {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/example"), 0, 0, 1);
        assert!(tree.nodes[root as usize].flags & FLAG_SCAN_ROOT != 0);
        let docs = tree.insert_entry(root, dir("docs")).unwrap();
        let a = tree.insert_entry(docs, file("a.txt", 100, 4096)).unwrap();
        tree.insert_entry(docs, file("b.txt", 200, 4096)).unwrap();
        tree.insert_entry(root, file("top.bin", 50, 8192)).unwrap();
        assert_eq!(tree.nodes[docs as usize].size, 300);
        assert_eq!(tree.nodes[docs as usize].allocated, 8192);
        assert_eq!(tree.total_logical, 350);
        assert_eq!(tree.total_allocated, 16384);
        assert_eq!(tree.total_files, 3);
        assert_eq!(tree.total_dirs, 2); // scan root + docs
        assert_eq!(tree.path(a), PathBuf::from("/tmp/example/docs/a.txt"));
        assert!(tree.ensure_consistent());
    }

    #[test]
    fn updates_and_removes() {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/example"), 0, 0, 1);
        let docs = tree.insert_entry(root, dir("docs")).unwrap();
        let a = tree.insert_entry(docs, file("a.txt", 100, 4096)).unwrap();
        tree.update_file_metadata(a, 300, 8192, 2);
        assert_eq!(tree.nodes[root as usize].size, 300);
        tree.remove_subtree(docs).unwrap();
        assert_eq!(tree.total_logical, 0);
        assert_eq!(tree.total_files, 0);
        assert_eq!(tree.children(root).len(), 0);
        assert!(tree.ensure_consistent());
    }

    #[test]
    fn removes_many_nodes_in_one_pass_per_parent() {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/example"), 0, 0, 1);
        let docs = tree.insert_entry(root, dir("docs")).unwrap();
        let nested = tree
            .insert_entry(docs, file("nested.txt", 10, 4096))
            .unwrap();
        let mut files = Vec::new();
        for index in 0..10 {
            files.push(
                tree.insert_entry(root, file(&format!("f{index}"), 10, 4096))
                    .unwrap(),
            );
        }
        let mut doomed: Vec<NodeId> = files.iter().copied().step_by(2).collect();
        doomed.extend([nested, docs, nested, root]);

        let removed = tree.remove_nodes(&doomed);
        assert_eq!(removed, 5 + 2);
        assert_eq!(tree.total_files, 5);
        assert_eq!(tree.total_dirs, 1);
        assert_eq!(tree.total_allocated, 5 * 4096);
        let left: Vec<NodeId> = files.iter().copied().skip(1).step_by(2).collect();
        assert_eq!(tree.children(root), left.as_slice());
        assert!(tree.ensure_consistent());
    }

    #[test]
    fn scopes_mask() {
        let mask = ascii_mask(b"Report-2026.pdf");
        let query = query_mask("rep").unwrap();
        assert_eq!(mask & query, query);
        assert!(query_mask("تقرير").is_none());
    }

    #[test]
    fn marks_denied_paths() {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/example"), 0, 0, 1);
        let protected = tree.insert_entry(root, dir("protected")).unwrap();
        tree.set_denied(protected);
        assert!(tree.nodes[protected as usize].flags & FLAG_DENIED != 0);
        assert!(tree.nodes[root as usize].flags & FLAG_PARTIAL != 0);
    }

    #[test]
    fn top_children_matches_the_full_sort() {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/example"), 0, 0, 1);
        // Equal sizes exercise the name tie-break; differing sizes exercise the
        // ranking. Insertion order is deliberately unrelated to both.
        for (index, name) in ["m", "c", "z", "a", "Q", "b", "y"].iter().enumerate() {
            let allocated = if index % 3 == 0 { 8192 } else { 4096 };
            tree.insert_entry(root, file(name, allocated, allocated))
                .unwrap();
        }
        for sort in [
            ChildSort::AllocatedDesc,
            ChildSort::SizeDesc,
            ChildSort::MtimeDesc,
            ChildSort::NameAsc,
        ] {
            let all = tree.children_sorted(root, sort);
            for limit in 1..=all.len() {
                let top = tree.top_children(root, sort, limit);
                assert_eq!(top, all[..limit].to_vec(), "sort {sort:?} limit {limit}");
            }
            assert_eq!(tree.top_children(root, sort, all.len() + 5), all);
        }
        assert!(
            tree.top_children(root, ChildSort::AllocatedDesc, 0)
                .is_empty()
        );
        let names: Vec<String> = tree
            .children_sorted(root, ChildSort::NameAsc)
            .into_iter()
            .map(|id| tree.name(id))
            .collect();
        assert_eq!(names, ["a", "b", "c", "m", "Q", "y", "z"]);
    }

    #[test]
    fn hardlink_promotion_preserves_allocated_bytes_when_primary_removed() {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/hardlinks"), 0, 0, 1);
        let first = tree.insert_entry(root, file("a.bin", 4096, 8192)).unwrap();
        tree.register_hardlink((1, 99), first, 8192);
        let mut second_entry = file("b.bin", 4096, 0);
        second_entry.flags = crate::platform::FLAG_HARDLINK_DUP;
        let second = tree.insert_entry(root, second_entry).unwrap();
        tree.register_hardlink((1, 99), second, 8192);

        assert_eq!(tree.nodes[root as usize].allocated, 8192);
        assert!(tree.nodes[second as usize].flags & crate::platform::FLAG_HARDLINK_DUP != 0);

        tree.remove_subtree(first);
        assert_eq!(tree.nodes[root as usize].allocated, 8192);
        assert_eq!(tree.nodes[second as usize].allocated, 8192);
        assert_eq!(
            tree.nodes[second as usize].flags & crate::platform::FLAG_HARDLINK_DUP,
            0
        );
        assert!(tree.ensure_consistent());
    }
}
