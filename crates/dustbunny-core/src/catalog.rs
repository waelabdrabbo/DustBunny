//! A compact summary of one run, persisted with its history record.
//!
//! History keeps no tree, so a comparison can only name what each run wrote
//! down: its largest folders and files, and how its bytes split across file
//! types. Both lists are capped, which is why a comparison describes them as
//! the largest recorded entries rather than as the complete set of changes.
//! A path only one run recorded counts only above the other run's cutoff; at
//! or below it the other list never reached that entry.

use crate::filetypes::{FileType, classify};
use crate::platform::EntryKind;
use crate::tree::{NodeId, Tree};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Folders and files kept per run. Enough to show where a delta came from
/// while keeping `meta.json` small enough to list a long history quickly.
pub const MAX_DIRS: usize = 40;
pub const MAX_FILES: usize = 40;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub path: String,
    pub allocated: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TypeTotal {
    pub file_type: FileType,
    pub bytes: u64,
    pub files: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ScanCatalog {
    /// Largest folders, excluding the scan roots, by allocated bytes.
    pub dirs: Vec<CatalogEntry>,
    /// Largest files by allocated bytes.
    pub files: Vec<CatalogEntry>,
    /// Bytes and file count per type, largest first, zero-byte types omitted.
    pub types: Vec<TypeTotal>,
}

/// One entry of a comparison: what the earlier and later runs recorded for a
/// path. A path missing from a catalog contributes zero, which is why the
/// result is a delta rather than an added/removed verdict.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogChange {
    pub path: String,
    pub base_allocated: u64,
    pub target_allocated: u64,
    pub delta: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TypeChange {
    pub file_type: FileType,
    pub base_bytes: u64,
    pub target_bytes: u64,
    pub delta: i64,
    pub base_files: u32,
    pub target_files: u32,
}

pub fn build(tree: &Tree) -> ScanCatalog {
    build_with(tree, false)
}

/// Build a catalog for a remote origin, where display paths use `/` on every
/// platform.
pub fn build_with(tree: &Tree, posix_paths: bool) -> ScanCatalog {
    let mut dirs = TopNodes::new(MAX_DIRS);
    let mut files = TopNodes::new(MAX_FILES);
    let mut type_bytes = [0u64; FileType::ALL.len()];
    let mut type_files = [0u32; FileType::ALL.len()];

    for (index, node) in tree.nodes.iter().enumerate() {
        if node.dead || index as NodeId == tree.root_id {
            continue;
        }
        let id = index as NodeId;
        if node.kind == EntryKind::Directory {
            // A scan root only restates the run's own totals.
            if !tree.is_root(id) {
                dirs.push(node.allocated, id);
            }
        } else {
            files.push(node.allocated, id);
            let slot = classify(tree.name_bytes(id)).index();
            type_bytes[slot] = type_bytes[slot].saturating_add(node.allocated);
            type_files[slot] = type_files[slot].saturating_add(1);
        }
    }

    let mut types: Vec<TypeTotal> = FileType::ALL
        .iter()
        .filter(|file_type| type_bytes[file_type.index()] > 0)
        .map(|file_type| TypeTotal {
            file_type: *file_type,
            bytes: type_bytes[file_type.index()],
            files: type_files[file_type.index()],
        })
        .collect();
    types.sort_by_key(|entry| std::cmp::Reverse(entry.bytes));

    ScanCatalog {
        dirs: entries(tree, dirs.into_nodes(), posix_paths),
        files: entries(tree, files.into_nodes(), posix_paths),
        types,
    }
}

/// Compare two recorded entry lists. Only paths whose bytes differ make a row.
///
/// A path only one run recorded is a change only when it is larger than the
/// other run's cutoff: a capped list drops everything at or below its smallest
/// entry, so an entry below that line may simply have gone unrecorded rather
/// than been added or removed. `capacity` is the cap both lists were built
/// with, which tells a full list from a run that had nothing left to drop.
pub fn compare_entries(
    base: &[CatalogEntry],
    target: &[CatalogEntry],
    capacity: usize,
) -> Vec<CatalogChange> {
    let base_cutoff = cutoff(base, capacity);
    let target_cutoff = cutoff(target, capacity);
    let recorded = |list: &[CatalogEntry], path: &str| list.iter().any(|entry| entry.path == path);
    let mut rows: Vec<CatalogChange> = Vec::new();
    for entry in base {
        if !recorded(target, &entry.path) && below(entry.allocated, target_cutoff) {
            continue;
        }
        rows.push(CatalogChange {
            path: entry.path.clone(),
            base_allocated: entry.allocated,
            target_allocated: 0,
            delta: -(entry.allocated as i64),
        });
    }
    for entry in target {
        match rows.iter_mut().find(|row| row.path == entry.path) {
            Some(row) => {
                row.target_allocated = entry.allocated;
                row.delta = entry.allocated as i64 - row.base_allocated as i64;
            }
            None => {
                if below(entry.allocated, base_cutoff) {
                    continue;
                }
                rows.push(CatalogChange {
                    path: entry.path.clone(),
                    base_allocated: 0,
                    target_allocated: entry.allocated,
                    delta: entry.allocated as i64,
                });
            }
        }
    }
    rows.retain(|row| row.delta != 0);
    rows.sort_by(|a, b| {
        b.delta
            .abs()
            .cmp(&a.delta.abs())
            .then_with(|| a.path.cmp(&b.path))
    });
    rows
}

/// The smallest size a list recorded, when the list is full and so dropped
/// entries. An empty or short list recorded everything it found.
pub(crate) fn cutoff(entries: &[CatalogEntry], capacity: usize) -> Option<u64> {
    if entries.len() < capacity {
        return None;
    }
    entries.iter().map(|entry| entry.allocated).min()
}

fn below(size: u64, cutoff: Option<u64>) -> bool {
    cutoff.is_some_and(|cutoff| size <= cutoff)
}

pub fn compare_types(base: &[TypeTotal], target: &[TypeTotal]) -> Vec<TypeChange> {
    let mut rows: Vec<TypeChange> = Vec::new();
    for entry in base {
        rows.push(TypeChange {
            file_type: entry.file_type,
            base_bytes: entry.bytes,
            target_bytes: 0,
            delta: -(entry.bytes as i64),
            base_files: entry.files,
            target_files: 0,
        });
    }
    for entry in target {
        match rows.iter_mut().find(|row| row.file_type == entry.file_type) {
            Some(row) => {
                row.target_bytes = entry.bytes;
                row.target_files = entry.files;
                row.delta = entry.bytes as i64 - row.base_bytes as i64;
            }
            None => rows.push(TypeChange {
                file_type: entry.file_type,
                base_bytes: 0,
                target_bytes: entry.bytes,
                delta: entry.bytes as i64,
                base_files: 0,
                target_files: entry.files,
            }),
        }
    }
    rows.retain(|row| row.delta != 0);
    rows.sort_by_key(|row| std::cmp::Reverse(row.delta.abs()));
    rows
}

fn entries(tree: &Tree, top: Vec<(u64, NodeId)>, posix_paths: bool) -> Vec<CatalogEntry> {
    let mut entries: Vec<CatalogEntry> = top
        .into_iter()
        .map(|(allocated, id)| CatalogEntry {
            path: tree.display_path_for(id, posix_paths),
            allocated,
        })
        .collect();
    entries.sort_by(|a, b| {
        b.allocated
            .cmp(&a.allocated)
            .then_with(|| a.path.cmp(&b.path))
    });
    entries
}

/// Keeps the `capacity` largest nodes seen so far without holding the rest.
struct TopNodes {
    capacity: usize,
    heap: BinaryHeap<Reverse<(u64, NodeId)>>,
}

impl TopNodes {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            heap: BinaryHeap::new(),
        }
    }

    fn push(&mut self, allocated: u64, id: NodeId) {
        let ranked = Reverse((allocated, id));
        if self.heap.len() < self.capacity {
            self.heap.push(ranked);
        } else if let Some(Reverse((smallest, _))) = self.heap.peek()
            && allocated > *smallest
        {
            self.heap.pop();
            self.heap.push(ranked);
        }
    }

    fn into_nodes(self) -> Vec<(u64, NodeId)> {
        self.heap.into_iter().map(|Reverse(node)| node).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::NewEntry;
    use std::path::Path;

    fn file(name: &str, allocated: u64) -> NewEntry {
        NewEntry {
            name: name.as_bytes().to_vec(),
            kind: EntryKind::File,
            flags: 0,
            size: allocated,
            allocated,
            mtime: 1,
        }
    }

    fn tree() -> Tree {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/root"), 0, 0, 1);
        let pictures = tree
            .insert_entry(
                root,
                NewEntry {
                    name: b"Pictures".to_vec(),
                    kind: EntryKind::Directory,
                    flags: 0,
                    size: 0,
                    allocated: 0,
                    mtime: 1,
                },
            )
            .expect("Pictures");
        tree.insert_entry(pictures, file("holiday.jpg", 300));
        tree.insert_entry(pictures, file("clip.mp4", 200));
        tree.insert_entry(root, file("notes.txt", 50));
        tree.insert_entry(root, file("archive.tar.gz", 25));
        tree.insert_entry(root, file("README", 5));
        tree
    }

    #[test]
    fn keeps_the_largest_entries_and_skips_scan_roots() {
        let catalog = build(&tree());
        assert_eq!(catalog.files.len(), 5);
        let expected = Path::new("/tmp/root").join("Pictures").join("holiday.jpg");
        assert_eq!(catalog.files[0].path, expected.display().to_string());
        assert_eq!(catalog.files[0].allocated, 300);
        // The root stands for the whole run, so it is not a folder row.
        assert_eq!(catalog.dirs.len(), 1);
        assert_eq!(
            catalog.dirs[0].path,
            Path::new("/tmp/root")
                .join("Pictures")
                .display()
                .to_string()
        );
    }

    #[test]
    fn total_bytes_per_type_match_the_files() {
        let catalog = build(&tree());
        let bytes = |file_type: FileType| {
            catalog
                .types
                .iter()
                .find(|entry| entry.file_type == file_type)
                .map(|entry| entry.bytes)
                .unwrap_or(0)
        };
        assert_eq!(bytes(FileType::Image), 300);
        assert_eq!(bytes(FileType::Video), 200);
        assert_eq!(bytes(FileType::Document), 50);
        assert_eq!(bytes(FileType::Archive), 25);
        assert_eq!(bytes(FileType::Other), 5);
        assert_eq!(catalog.types[0].file_type, FileType::Image);
    }

    #[test]
    fn reports_only_the_paths_whose_bytes_moved() {
        let base = vec![
            CatalogEntry {
                path: "/a".into(),
                allocated: 100,
            },
            CatalogEntry {
                path: "/b".into(),
                allocated: 50,
            },
        ];
        let target = vec![
            CatalogEntry {
                path: "/a".into(),
                allocated: 100,
            },
            CatalogEntry {
                path: "/b".into(),
                allocated: 10,
            },
            CatalogEntry {
                path: "/c".into(),
                allocated: 400,
            },
        ];
        let rows = compare_entries(&base, &target, MAX_FILES);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].path, "/c");
        assert_eq!(rows[0].delta, 400);
        assert_eq!(rows[1].path, "/b");
        assert_eq!(rows[1].delta, -40);
        assert_eq!(rows[1].base_allocated, 50);
        assert_eq!(rows[1].target_allocated, 10);
    }

    #[test]
    fn ignores_a_path_that_only_entered_a_full_list() {
        let fixed = |index: u32| CatalogEntry {
            path: format!("/big-{index}"),
            allocated: 1_000,
        };
        let mut base: Vec<CatalogEntry> = (0..MAX_FILES as u32 - 1).map(fixed).collect();
        base.push(CatalogEntry {
            path: "/large.iso".into(),
            allocated: 5_000,
        });
        let mut target: Vec<CatalogEntry> = (0..MAX_FILES as u32 - 1).map(fixed).collect();
        target.push(CatalogEntry {
            path: "/promoted.ipa".into(),
            allocated: 900,
        });

        let rows = compare_entries(&base, &target, MAX_FILES);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].path, "/large.iso");
        assert_eq!(rows[0].delta, -5_000);
    }

    #[test]
    fn a_short_list_reports_every_missing_path() {
        let base = vec![CatalogEntry {
            path: "/a".into(),
            allocated: 10,
        }];
        let rows = compare_entries(&base, &[], MAX_FILES);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].path, "/a");
    }

    #[test]
    fn reports_only_the_types_whose_bytes_moved() {
        let base = vec![TypeTotal {
            file_type: FileType::Image,
            bytes: 100,
            files: 2,
        }];
        let target = vec![
            TypeTotal {
                file_type: FileType::Image,
                bytes: 100,
                files: 2,
            },
            TypeTotal {
                file_type: FileType::Video,
                bytes: 900,
                files: 1,
            },
        ];
        let rows = compare_types(&base, &target);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].file_type, FileType::Video);
        assert_eq!(rows[0].delta, 900);
        assert_eq!(rows[0].target_files, 1);
    }
}
