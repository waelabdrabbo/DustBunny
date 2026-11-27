//! Duplicate detection, keep-rule election, and similar-media matching.
//!
//! The exact pass narrows candidates by size, confirms them with CRC-32 and a
//! byte-for-byte comparison, and stops at a read budget. The perceptual pass
//! hashes the luma of downscaled images and clusters near matches under its own
//! file and byte budget. Both passes skip hardlink siblings by `(device,
//! inode)`, because removing one link frees nothing. Keep-rule election is pure,
//! so changing which copy is kept never re-reads the disk.

use crate::cleanup::{CleanupCategory, CleanupItem, DuplicateInfo, SafetyLevel};
use crate::cleanup_env::CleanupEnvironment;
use crate::error::{Error, Result};
use crate::filetypes::{FileType, classify as classify_file_type};
use crate::platform::{EntryKind, FileIdentity};
use crate::store::encode_path;
use crate::tree::{NodeId, Tree};
use image::GenericImageView as _;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering as AtomicOrdering};
use std::time::Instant;

/// Which copy of a duplicate group a bulk rule keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateKeepRule {
    #[default]
    Oldest,
    Newest,
    ShortestPath,
    DeepestPath,
    HighestResolution,
}

/// Why the members of a group belong together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchKind {
    ExactBytes,
    SimilarImage { similarity_pct: u8 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DuplicateMember {
    pub node_id: NodeId,
    pub path: String,
    pub path_b64: String,
    pub name: String,
    pub allocated: u64,
    pub mtime: i64,
    pub file_type: FileType,
    pub dimensions: Option<(u32, u32)>,
    pub kept: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DuplicateGroupDetail {
    pub group_id: u64,
    pub match_kind: MatchKind,
    pub members: Vec<DuplicateMember>,
    pub reclaimable_bytes: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct SimilarScanSummary {
    pub enabled: bool,
    pub truncated: bool,
    pub canceled: bool,
    pub scanned_images: usize,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DuplicateScanResult {
    pub scan_id: String,
    pub groups: Vec<DuplicateGroupDetail>,
    pub reclaimed_bytes: u64,
    pub hashed_files: usize,
    pub truncated: bool,
    pub similar: SimilarScanSummary,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StructuralClutter {
    pub empty_dirs: Vec<NodeId>,
    pub broken_symlinks: Vec<NodeId>,
    pub bytes: u64,
    pub truncated: bool,
}

pub(crate) const DUPLICATE_MIN_BYTES: u64 = 64 * 1024;
pub(crate) const DUPLICATE_MAX_FILES: usize = 2000;
pub(crate) const DUPLICATE_MAX_BYTES: u64 = 16 * 1024 * 1024 * 1024;
pub(crate) const DUPLICATE_MAX_ITEMS: usize = 1000;

const HEAD_SAMPLE_BYTES: usize = 16 * 1024;
const FULL_HASH_BUF_BYTES: usize = 512 * 1024;
const SIMILAR_MIN_BYTES: u64 = 32 * 1024;
const SIMILAR_MAX_IMAGES: usize = 20_000;
const SIMILAR_MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const SIMILAR_MAX_WORKERS: usize = 8;
const DHASH_MAX_DISTANCE: u32 = 6;
const DHASH_BANDS: usize = 7;
const DHASH_BAND_BITS: u32 = 9;
const DHASH_BAND_MASK: u64 = 0x1ff;
const IMAGE_MAX_ALLOC: u64 = 512 * 1024 * 1024;
const THUMBNAIL_MIN_PX: u32 = 16;
const THUMBNAIL_MAX_PX: u32 = 1024;
const CLUTTER_NODE_LIMIT: usize = 500;

/// A regular file considered for duplicate detection. Collecting candidates
/// does not read file contents, so the caller can release the scan-tree lock
/// before hashing.
#[derive(Clone, Debug)]
pub struct DuplicateCandidate {
    pub node_id: NodeId,
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub allocated: u64,
    pub mtime: i64,
}

/// Caps for the content pass. Hashing is bounded so opening the cleanup panel
/// never turns into a full-disk read.
#[derive(Clone, Copy, Debug)]
pub struct DuplicateOptions {
    pub min_bytes: u64,
    pub max_files: usize,
    pub max_bytes: u64,
    pub max_items: usize,
}

impl Default for DuplicateOptions {
    fn default() -> Self {
        Self {
            min_bytes: DUPLICATE_MIN_BYTES,
            max_files: DUPLICATE_MAX_FILES,
            max_bytes: DUPLICATE_MAX_BYTES,
            max_items: DUPLICATE_MAX_ITEMS,
        }
    }
}

#[derive(Debug, Default)]
pub struct DuplicateScan {
    pub items: Vec<CleanupItem>,
    pub truncated: bool,
}

/// Files gathered from a tree before any content is read: exact-pass candidates
/// and the image pool for the perceptual pass.
#[derive(Clone, Debug, Default)]
pub struct DuplicateCandidates {
    pub exact: Vec<DuplicateCandidate>,
    pub images: Vec<DuplicateCandidate>,
}

/// Files eligible for a content comparison. Matched cleanup directories such
/// as `node_modules` or `Caches` are skipped as a whole, because deleting the
/// directory already covers everything below it.
pub fn collect_duplicate_candidates(tree: &Tree, min_bytes: u64) -> Vec<DuplicateCandidate> {
    enum SizeBucket {
        One(NodeId),
        Many(Vec<NodeId>),
    }

    let mut by_size: HashMap<u64, SizeBucket> = HashMap::new();
    let mut stack: Vec<NodeId> = tree.scan_roots();
    while let Some(id) = stack.pop() {
        let node = &tree.nodes[id as usize];
        if node.dead || id == tree.root_id {
            continue;
        }
        if node.kind == EntryKind::Directory {
            if !tree.is_root(id)
                && crate::cleanup::classify_existing(tree.name_bytes(id), false, node.kind, 0, 0)
                    .is_some()
            {
                continue;
            }
            for child in tree.children(id).iter().copied() {
                if !tree.nodes[child as usize].dead {
                    stack.push(child);
                }
            }
            continue;
        }
        if node.kind != EntryKind::File || node.allocated == 0 || node.size < min_bytes {
            continue;
        }
        match by_size.entry(node.size) {
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(SizeBucket::One(id));
            }
            std::collections::hash_map::Entry::Occupied(mut slot) => match slot.get_mut() {
                SizeBucket::One(first) => {
                    let first = *first;
                    slot.insert(SizeBucket::Many(vec![first, id]));
                }
                SizeBucket::Many(ids) => ids.push(id),
            },
        }
    }

    let mut candidates = Vec::new();
    for bucket in by_size.into_values() {
        let SizeBucket::Many(ids) = bucket else {
            continue;
        };
        candidates.reserve(ids.len());
        for id in ids {
            let node = &tree.nodes[id as usize];
            candidates.push(DuplicateCandidate {
                node_id: id,
                name: tree.name(id),
                path: tree.path(id),
                size: node.size,
                allocated: node.allocated,
                mtime: node.mtime,
            });
        }
    }
    candidates
}

pub fn collect_duplicate_candidates_for_env(
    tree: &Tree,
    min_bytes: u64,
    environment: &CleanupEnvironment,
) -> Vec<DuplicateCandidate> {
    collect_duplicate_candidates(tree, min_bytes)
        .into_iter()
        .filter(|candidate| !environment.is_excluded(&candidate.path))
        .collect()
}

/// Regular images large enough for the perceptual pass, outside cache, system,
/// and repository internals.
pub fn collect_image_candidates(tree: &Tree) -> Vec<DuplicateCandidate> {
    let mut images = Vec::new();
    let mut stack: Vec<NodeId> = tree.scan_roots();
    while let Some(id) = stack.pop() {
        let node = &tree.nodes[id as usize];
        if node.dead || id == tree.root_id {
            continue;
        }
        if node.kind == EntryKind::Directory {
            if !tree.is_root(id) && is_protected_component(&tree.name(id)) {
                continue;
            }
            for child in tree.children(id).iter().copied() {
                if !tree.nodes[child as usize].dead {
                    stack.push(child);
                }
            }
            continue;
        }
        if node.kind != EntryKind::File || node.allocated == 0 || node.size < SIMILAR_MIN_BYTES {
            continue;
        }
        let name = tree.name(id);
        if !is_similar_extension(name.as_bytes()) {
            continue;
        }
        let path = tree.path(id);
        if is_cache_or_system_path(&path) {
            continue;
        }
        images.push(DuplicateCandidate {
            node_id: id,
            name,
            path,
            size: node.size,
            allocated: node.allocated,
            mtime: node.mtime,
        });
    }
    images.sort_by(|left, right| left.path.cmp(&right.path));
    images
}

pub fn collect_candidates(tree: &Tree, options: &DuplicateOptions) -> DuplicateCandidates {
    DuplicateCandidates {
        exact: collect_duplicate_candidates(tree, options.min_bytes),
        images: collect_image_candidates(tree),
    }
}

pub fn collect_candidates_for_env(
    tree: &Tree,
    options: &DuplicateOptions,
    environment: &CleanupEnvironment,
) -> DuplicateCandidates {
    let candidates = collect_candidates(tree, options);
    DuplicateCandidates {
        exact: candidates
            .exact
            .into_iter()
            .filter(|candidate| !environment.is_excluded(&candidate.path))
            .collect(),
        images: candidates
            .images
            .into_iter()
            .filter(|candidate| !environment.is_excluded(&candidate.path))
            .collect(),
    }
}

/// Compare file contents and report every copy except the oldest one in each
/// group. Sizes are only the first filter: a CRC pass narrows the candidates,
/// and a byte-for-byte check confirms each reported pair.
pub fn find_duplicates(
    candidates: Vec<DuplicateCandidate>,
    scan_id: &str,
    options: &DuplicateOptions,
) -> DuplicateScan {
    let pass = exact_groups(candidates, options, None, options.max_items);
    let mut items = Vec::new();
    let mut truncated = pass.truncated;
    'groups: for group in &pass.groups {
        let kept = &group[0];
        let copies = group.len();
        let kept_name = kept.name.clone();
        let kept_path = kept.path.display().to_string();
        let kept_node_id = kept.node_id;
        let kept_allocated = kept.allocated;
        let kept_mtime = kept.mtime;
        let kept_file_type = classify_file_type(kept.name.as_bytes());
        for duplicate in group.iter().skip(1) {
            if items.len() >= options.max_items {
                truncated = true;
                break 'groups;
            }
            items.push(CleanupItem {
                node_id: duplicate.node_id,
                scan_id: scan_id.to_owned(),
                category: CleanupCategory::Duplicates,
                safety: SafetyLevel::Review,
                name: duplicate.name.clone(),
                path: duplicate.path.display().to_string(),
                path_b64: encode_path(&duplicate.path),
                size: duplicate.size,
                allocated: duplicate.allocated,
                mtime: duplicate.mtime,
                is_dir: false,
                file_type: classify_file_type(duplicate.name.as_bytes()),
                reason: format!("An identical copy is kept at {kept_path}."),
                duplicate: Some(DuplicateInfo {
                    kept_name: kept_name.clone(),
                    kept_path: kept_path.clone(),
                    kept_node_id,
                    kept_allocated,
                    kept_mtime,
                    kept_file_type,
                    copies,
                }),
            });
        }
    }
    DuplicateScan { items, truncated }
}

/// Every exact and perceptual group the tree holds, with a keep rule already
/// applied. The caller reads the tree, so a long perceptual pass releases the
/// scan-tree lock before hashing when it collects candidates first.
pub fn scan_groups(
    scan_id: &str,
    tree: &Tree,
    options: &DuplicateOptions,
    include_similar: bool,
    keep_rule: DuplicateKeepRule,
    prefer_prefix: Option<&Path>,
    cancel: &AtomicBool,
) -> DuplicateScanResult {
    let candidates = collect_candidates(tree, options);
    scan_groups_from_candidates(
        scan_id,
        candidates,
        options,
        include_similar,
        keep_rule,
        prefer_prefix,
        cancel,
    )
}

/// Build the scan result from candidates gathered under the scan-tree lock, so
/// the lock is not held while content is read.
pub fn scan_groups_from_candidates(
    scan_id: &str,
    candidates: DuplicateCandidates,
    options: &DuplicateOptions,
    include_similar: bool,
    keep_rule: DuplicateKeepRule,
    prefer_prefix: Option<&Path>,
    cancel: &AtomicBool,
) -> DuplicateScanResult {
    let started = Instant::now();
    let exact = exact_groups(candidates.exact, options, Some(cancel), options.max_items);
    let mut groups = Vec::with_capacity(exact.groups.len());
    for group in &exact.groups {
        groups.push(exact_group_detail((groups.len() + 1) as u64, group));
    }
    apply_keep_rule(&mut groups, keep_rule, prefer_prefix);
    let mut exact_excluded: HashSet<NodeId> = HashSet::new();
    for group in &groups {
        for member in &group.members {
            if !member.kept {
                exact_excluded.insert(member.node_id);
            }
        }
    }
    let mut truncated = exact.truncated;
    let hashed_files = exact.hashed_files;

    let (clusters, similar) = if include_similar {
        run_similar(candidates.images, &exact_excluded, cancel)
    } else {
        (
            Vec::new(),
            SimilarScanSummary {
                enabled: false,
                truncated: false,
                canceled: false,
                scanned_images: 0,
                duration_ms: 0,
            },
        )
    };
    truncated |= similar.truncated;
    let similar_start = groups.len();
    for cluster in clusters {
        groups.push(similar_group_detail((groups.len() + 1) as u64, &cluster));
    }
    apply_keep_rule(&mut groups[similar_start..], keep_rule, prefer_prefix);
    let reclaimed_bytes = groups.iter().map(|group| group.reclaimable_bytes).sum();
    DuplicateScanResult {
        scan_id: scan_id.to_owned(),
        groups,
        reclaimed_bytes,
        hashed_files,
        truncated,
        similar,
        duration_ms: started.elapsed().as_millis() as u64,
    }
}

/// Mark exactly one member of every group as kept and recompute each group's
/// reclaimable bytes. Pure and in-memory, so a rule change is instant.
pub fn apply_keep_rule(
    groups: &mut [DuplicateGroupDetail],
    rule: DuplicateKeepRule,
    prefer_prefix: Option<&Path>,
) {
    for group in groups.iter_mut() {
        let elected = elect_member(&group.members, rule, prefer_prefix);
        for (index, member) in group.members.iter_mut().enumerate() {
            member.kept = index == elected;
        }
        group.reclaimable_bytes = group
            .members
            .iter()
            .filter(|member| !member.kept)
            .map(|member| member.allocated)
            .sum();
    }
}

fn elect_member(
    members: &[DuplicateMember],
    rule: DuplicateKeepRule,
    prefer_prefix: Option<&Path>,
) -> usize {
    let preferred: Vec<usize> = match prefer_prefix {
        Some(prefix) => members
            .iter()
            .enumerate()
            .filter(|(_, member)| Path::new(&member.path).starts_with(prefix))
            .map(|(index, _)| index)
            .collect(),
        None => Vec::new(),
    };
    if preferred.is_empty() {
        (0..members.len())
            .min_by(|&left, &right| compare_members(&members[left], &members[right], rule))
            .unwrap_or(0)
    } else {
        preferred
            .into_iter()
            .min_by(|&left, &right| compare_members(&members[left], &members[right], rule))
            .unwrap_or(0)
    }
}

fn compare_members(
    left: &DuplicateMember,
    right: &DuplicateMember,
    rule: DuplicateKeepRule,
) -> Ordering {
    let ordering = match rule {
        DuplicateKeepRule::Oldest => left.mtime.cmp(&right.mtime),
        DuplicateKeepRule::Newest => right.mtime.cmp(&left.mtime),
        DuplicateKeepRule::ShortestPath => path_components(left)
            .cmp(&path_components(right))
            .then_with(|| left.path.len().cmp(&right.path.len())),
        DuplicateKeepRule::DeepestPath => path_components(right).cmp(&path_components(left)),
        DuplicateKeepRule::HighestResolution => resolution(right)
            .cmp(&resolution(left))
            .then_with(|| left.mtime.cmp(&right.mtime)),
    };
    ordering.then_with(|| left.path.cmp(&right.path))
}

fn path_components(member: &DuplicateMember) -> usize {
    Path::new(&member.path).components().count()
}

fn resolution(member: &DuplicateMember) -> u64 {
    member
        .dimensions
        .map(|(width, height)| u64::from(width) * u64::from(height))
        .unwrap_or(0)
}

struct ExactPass {
    groups: Vec<Vec<DuplicateCandidate>>,
    truncated: bool,
    hashed_files: usize,
}

fn exact_groups(
    candidates: Vec<DuplicateCandidate>,
    options: &DuplicateOptions,
    cancel: Option<&AtomicBool>,
    max_groups: usize,
) -> ExactPass {
    let mut by_size: HashMap<u64, Vec<DuplicateCandidate>> = HashMap::new();
    for candidate in candidates {
        if candidate.size < options.min_bytes || candidate.allocated == 0 {
            continue;
        }
        by_size.entry(candidate.size).or_default().push(candidate);
    }
    let mut size_groups: Vec<(u64, Vec<DuplicateCandidate>)> = by_size
        .into_iter()
        .filter(|(_, files)| files.len() > 1)
        .collect();
    for (_, files) in &mut size_groups {
        files.sort_by(|left, right| left.path.cmp(&right.path));
    }
    size_groups.sort_by(|(left_size, left), (right_size, right)| {
        let left_savings = (left.len() as u64 - 1).saturating_mul(*left_size);
        let right_savings = (right.len() as u64 - 1).saturating_mul(*right_size);
        right_savings
            .cmp(&left_savings)
            .then_with(|| right.len().cmp(&left.len()))
            .then_with(|| right_size.cmp(left_size))
            .then_with(|| left[0].path.cmp(&right[0].path))
    });

    let mut matched: Vec<Vec<DuplicateCandidate>> = Vec::new();
    let mut truncated = false;
    let mut hashed_files = 0usize;
    let mut hashed_bytes = 0u64;
    let mut hash_buf = vec![0u8; FULL_HASH_BUF_BYTES];
    let mut verify_left_buf = vec![0u8; FULL_HASH_BUF_BYTES];
    let mut verify_right_buf = vec![0u8; FULL_HASH_BUF_BYTES];

    'groups: for (_, files) in size_groups {
        if matched.len() >= max_groups || canceled(cancel) {
            truncated = true;
            break;
        }
        let remaining_files = options.max_files.saturating_sub(hashed_files);
        if remaining_files < 2 {
            truncated = true;
            break;
        }
        let file_size = files[0].size.max(1);
        let candidates = without_hardlink_siblings(files);
        if candidates.len() < 2 {
            continue;
        }

        let to_hash: Vec<DuplicateCandidate> = if file_size > HEAD_SAMPLE_BYTES as u64 {
            let mut sample_buckets: HashMap<u32, Vec<DuplicateCandidate>> = HashMap::new();
            for file in candidates {
                if canceled(cancel) {
                    truncated = true;
                    break 'groups;
                }
                if let Ok((sample_hash, read_bytes)) =
                    hash_file_head_tail(&file.path, file_size, &mut hash_buf[..HEAD_SAMPLE_BYTES])
                {
                    hashed_bytes = hashed_bytes.saturating_add(read_bytes as u64);
                    sample_buckets.entry(sample_hash).or_default().push(file);
                }
            }
            sample_buckets
                .into_values()
                .filter(|bucket| bucket.len() > 1)
                .flatten()
                .collect()
        } else {
            candidates
        };
        if to_hash.len() < 2 {
            continue;
        }

        let remaining_bytes = options.max_bytes.saturating_sub(hashed_bytes);
        let remaining_files = options.max_files.saturating_sub(hashed_files);
        let budget_files = usize::try_from(remaining_bytes / file_size).unwrap_or(usize::MAX);
        let available = to_hash.len().min(remaining_files).min(budget_files);
        if available < 2 {
            truncated = true;
            continue;
        }
        if available < to_hash.len() {
            truncated = true;
        }

        let mut buckets: HashMap<u32, Vec<DuplicateCandidate>> = HashMap::new();
        for file in to_hash.into_iter().take(available) {
            if canceled(cancel) {
                truncated = true;
                break 'groups;
            }
            if hashed_files >= options.max_files
                || hashed_bytes.saturating_add(file_size) > options.max_bytes
            {
                truncated = true;
                break;
            }
            let hash = hash_file(&file.path, &mut hash_buf, cancel);
            hashed_files += 1;
            hashed_bytes = hashed_bytes.saturating_add(file_size);
            if let Ok(hash) = hash {
                buckets.entry(hash).or_default().push(file);
            }
        }
        let mut buckets: Vec<Vec<DuplicateCandidate>> = buckets
            .into_values()
            .filter(|bucket| bucket.len() > 1)
            .collect();
        buckets.sort_by(|left, right| left[0].path.cmp(&right[0].path));
        for bucket in buckets {
            for mut group in
                verify_bucket(bucket, &mut verify_left_buf, &mut verify_right_buf, cancel)
            {
                group.sort_by(|left, right| {
                    left.mtime
                        .cmp(&right.mtime)
                        .then_with(|| left.path.cmp(&right.path))
                });
                matched.push(group);
                if matched.len() >= max_groups {
                    truncated = true;
                    break 'groups;
                }
            }
        }
    }

    ExactPass {
        groups: matched,
        truncated,
        hashed_files,
    }
}

/// Keep one candidate per `(device, inode)` pair. A second hardlink to the same
/// inode cannot free anything while its sibling exists.
fn without_hardlink_siblings<I>(files: I) -> Vec<DuplicateCandidate>
where
    I: IntoIterator<Item = DuplicateCandidate>,
{
    let mut identities: HashSet<FileIdentity> = HashSet::new();
    let mut kept = Vec::new();
    for file in files {
        if let Some(identity) = file_identity(&file.path)
            && !identities.insert(identity)
        {
            continue;
        }
        kept.push(file);
    }
    kept
}

fn file_identity(path: &Path) -> Option<FileIdentity> {
    let metadata = std::fs::metadata(path).ok()?;
    crate::platform::sized_meta(&metadata, path).identity
}

fn canceled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|flag| flag.load(AtomicOrdering::Relaxed))
}

fn verify_bucket(
    bucket: Vec<DuplicateCandidate>,
    left_buf: &mut [u8],
    right_buf: &mut [u8],
    cancel: Option<&AtomicBool>,
) -> Vec<Vec<DuplicateCandidate>> {
    let mut groups = Vec::new();
    let mut used = vec![false; bucket.len()];
    for index in 0..bucket.len() {
        if canceled(cancel) {
            break;
        }
        if used[index] {
            continue;
        }
        used[index] = true;
        let mut group = vec![bucket[index].clone()];
        for candidate in index + 1..bucket.len() {
            if canceled(cancel) {
                break;
            }
            if used[candidate] {
                continue;
            }
            if files_equal(
                &bucket[index].path,
                &bucket[candidate].path,
                left_buf,
                right_buf,
                cancel,
            ) {
                used[candidate] = true;
                group.push(bucket[candidate].clone());
            }
        }
        if group.len() > 1 {
            groups.push(group);
        }
    }
    groups
}

fn read_chunk(file: &mut File, buffer: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0usize;
    while filled < buffer.len() {
        let read = file.read(&mut buffer[filled..])?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    Ok(filled)
}

fn hash_file_head_tail(
    path: &Path,
    file_size: u64,
    buffer: &mut [u8],
) -> std::io::Result<(u32, usize)> {
    use std::io::{Seek, SeekFrom};

    let mut file = File::open(path)?;
    let mut hasher = crc32fast::Hasher::new();
    let head = read_chunk(&mut file, buffer)?;
    hasher.update(&buffer[..head]);
    let mut total_read = head;
    let sample_len = buffer.len() as u64;
    if file_size > sample_len.saturating_mul(2) {
        let tail_offset = file_size.saturating_sub(sample_len);
        if file.seek(SeekFrom::Start(tail_offset)).is_ok() {
            let tail = read_chunk(&mut file, buffer)?;
            hasher.update(&buffer[..tail]);
            total_read = total_read.saturating_add(tail);
        }
    }
    Ok((hasher.finalize(), total_read))
}

fn hash_file(path: &Path, buffer: &mut [u8], cancel: Option<&AtomicBool>) -> std::io::Result<u32> {
    let mut file = File::open(path)?;
    let mut hasher = crc32fast::Hasher::new();
    loop {
        if canceled(cancel) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "canceled",
            ));
        }
        let read = file.read(buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize())
}

fn files_equal(
    left: &Path,
    right: &Path,
    left_buf: &mut [u8],
    right_buf: &mut [u8],
    cancel: Option<&AtomicBool>,
) -> bool {
    let (Ok(mut left), Ok(mut right)) = (File::open(left), File::open(right)) else {
        return false;
    };
    let mut left_pos = 0usize;
    let mut left_len = 0usize;
    let mut right_pos = 0usize;
    let mut right_len = 0usize;
    loop {
        if canceled(cancel) {
            return false;
        }
        if left_pos == left_len {
            left_pos = 0;
            left_len = match left.read(left_buf) {
                Ok(n) => n,
                Err(_) => return false,
            };
        }
        if right_pos == right_len {
            right_pos = 0;
            right_len = match right.read(right_buf) {
                Ok(n) => n,
                Err(_) => return false,
            };
        }
        if left_len == 0 || right_len == 0 {
            return left_len == 0 && right_len == 0;
        }
        let compared = (left_len - left_pos).min(right_len - right_pos);
        if left_buf[left_pos..left_pos + compared] != right_buf[right_pos..right_pos + compared] {
            return false;
        }
        left_pos += compared;
        right_pos += compared;
    }
}

fn exact_group_detail(group_id: u64, group: &[DuplicateCandidate]) -> DuplicateGroupDetail {
    DuplicateGroupDetail {
        group_id,
        match_kind: MatchKind::ExactBytes,
        members: group
            .iter()
            .map(|candidate| member_from_candidate(candidate, None))
            .collect(),
        reclaimable_bytes: 0,
    }
}

fn member_from_candidate(
    candidate: &DuplicateCandidate,
    dimensions: Option<(u32, u32)>,
) -> DuplicateMember {
    DuplicateMember {
        node_id: candidate.node_id,
        path: candidate.path.display().to_string(),
        path_b64: encode_path(&candidate.path),
        name: candidate.name.clone(),
        allocated: candidate.allocated,
        mtime: candidate.mtime,
        file_type: classify_file_type(candidate.name.as_bytes()),
        dimensions,
        kept: false,
    }
}

#[derive(Clone, Debug)]
struct ImageFingerprint {
    node_id: NodeId,
    path: PathBuf,
    name: String,
    allocated: u64,
    mtime: i64,
    hash: u64,
    dimensions: (u32, u32),
}

struct SimilarCluster {
    max_distance: u32,
    members: Vec<ImageFingerprint>,
}

fn run_similar(
    candidates: Vec<DuplicateCandidate>,
    exact_members: &HashSet<NodeId>,
    cancel: &AtomicBool,
) -> (Vec<SimilarCluster>, SimilarScanSummary) {
    let started = Instant::now();
    let mut summary = SimilarScanSummary {
        enabled: true,
        truncated: false,
        canceled: cancel.load(AtomicOrdering::Relaxed),
        scanned_images: 0,
        duration_ms: 0,
    };
    if summary.canceled {
        summary.duration_ms = started.elapsed().as_millis() as u64;
        return (Vec::new(), summary);
    }

    let mut images: Vec<DuplicateCandidate> = candidates
        .into_iter()
        .filter(|candidate| !exact_members.contains(&candidate.node_id))
        .filter(|candidate| candidate.size >= SIMILAR_MIN_BYTES && candidate.allocated > 0)
        .filter(|candidate| is_similar_extension(candidate.name.as_bytes()))
        .filter(|candidate| !is_cache_or_system_path(&candidate.path))
        .collect();
    images.sort_by(|left, right| left.path.cmp(&right.path));
    let mut identities: HashSet<FileIdentity> = HashSet::new();
    images.retain(|candidate| match file_identity(&candidate.path) {
        Some(identity) => identities.insert(identity),
        None => true,
    });
    if images.len() > SIMILAR_MAX_IMAGES {
        images.truncate(SIMILAR_MAX_IMAGES);
        summary.truncated = true;
    }

    let count = images.len();
    let next = AtomicUsize::new(0);
    let read_bytes = AtomicU64::new(0);
    let exceeded = AtomicBool::new(false);
    let results: Mutex<Vec<Option<ImageFingerprint>>> =
        Mutex::new((0..count).map(|_| None).collect());
    let workers = similar_workers().min(count.max(1));

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    if cancel.load(AtomicOrdering::Relaxed)
                        || exceeded.load(AtomicOrdering::Relaxed)
                    {
                        break;
                    }
                    let index = next.fetch_add(1, AtomicOrdering::Relaxed);
                    let Some(candidate) = images.get(index) else {
                        break;
                    };
                    let cost = candidate.size.max(1);
                    let previous = read_bytes.fetch_add(cost, AtomicOrdering::Relaxed);
                    if previous.saturating_add(cost) > SIMILAR_MAX_BYTES {
                        exceeded.store(true, AtomicOrdering::Relaxed);
                        break;
                    }
                    if let Ok((hash, dimensions)) = dhash(&candidate.path)
                        && let Ok(mut slot) = results.lock()
                        && let Some(slot) = slot.get_mut(index)
                    {
                        *slot = Some(ImageFingerprint {
                            node_id: candidate.node_id,
                            path: candidate.path.clone(),
                            name: candidate.name.clone(),
                            allocated: candidate.allocated,
                            mtime: candidate.mtime,
                            hash,
                            dimensions,
                        });
                    }
                }
            });
        }
    });

    let fingerprints: Vec<ImageFingerprint> = results
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .into_iter()
        .flatten()
        .collect();
    summary.scanned_images = fingerprints.len();
    summary.truncated |= exceeded.load(AtomicOrdering::Relaxed);
    summary.canceled = cancel.load(AtomicOrdering::Relaxed);
    let clusters = cluster_fingerprints(fingerprints);
    summary.duration_ms = started.elapsed().as_millis() as u64;
    (clusters, summary)
}

fn similar_workers() -> usize {
    std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(2)
        .clamp(2, SIMILAR_MAX_WORKERS)
}

fn dhash(path: &Path) -> std::result::Result<(u64, (u32, u32)), image::ImageError> {
    let image = decode_image(path)?;
    let dimensions = image.dimensions();
    let luma = image.to_luma8();
    let small = image::imageops::resize(&luma, 9, 8, image::imageops::FilterType::Triangle);
    let mut hash = 0u64;
    let mut bit = 0u32;
    for row in 0..8u32 {
        for column in 0..8u32 {
            let left = small.get_pixel(column, row)[0];
            let right = small.get_pixel(column + 1, row)[0];
            if left > right {
                hash |= 1u64 << bit;
            }
            bit += 1;
        }
    }
    Ok((hash, dimensions))
}

fn decode_image(path: &Path) -> std::result::Result<image::DynamicImage, image::ImageError> {
    let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(IMAGE_MAX_ALLOC);
    reader.limits(limits);
    reader.decode()
}

fn image_error(error: image::ImageError) -> Error {
    match error {
        image::ImageError::IoError(error) => Error::Io(error),
        other => Error::UnsupportedFormat(format!("not a readable image: {other}")),
    }
}

fn band_key(hash: u64, band: usize) -> u16 {
    ((hash >> (band as u32 * DHASH_BAND_BITS)) & DHASH_BAND_MASK) as u16
}

fn cluster_fingerprints(fingerprints: Vec<ImageFingerprint>) -> Vec<SimilarCluster> {
    let mut clusters = SimilarClusters::new(fingerprints.len());
    for band in 0..DHASH_BANDS {
        let mut buckets: HashMap<u16, Vec<usize>> = HashMap::new();
        for (index, fingerprint) in fingerprints.iter().enumerate() {
            buckets
                .entry(band_key(fingerprint.hash, band))
                .or_default()
                .push(index);
        }
        for bucket in buckets.values() {
            if bucket.len() < 2 {
                continue;
            }
            for (position, &left) in bucket.iter().enumerate() {
                for &right in &bucket[position + 1..] {
                    if clusters.same(left, right) {
                        continue;
                    }
                    let distance =
                        (fingerprints[left].hash ^ fingerprints[right].hash).count_ones();
                    if distance <= DHASH_MAX_DISTANCE {
                        clusters.union(left, right, distance);
                    }
                }
            }
        }
    }

    let mut grouped: HashMap<usize, Vec<usize>> = HashMap::new();
    for index in 0..fingerprints.len() {
        let root = clusters.root(index);
        grouped.entry(root).or_default().push(index);
    }
    let mut similar = Vec::new();
    for (root, mut members) in grouped {
        if members.len() < 2 {
            continue;
        }
        members.sort_by(|&left, &right| fingerprints[left].path.cmp(&fingerprints[right].path));
        let max_distance = clusters.distance(root);
        similar.push(SimilarCluster {
            max_distance,
            members: members
                .into_iter()
                .map(|index| fingerprints[index].clone())
                .collect(),
        });
    }
    similar.sort_by(|left, right| {
        let left_total: u64 = left.members.iter().map(|member| member.allocated).sum();
        let right_total: u64 = right.members.iter().map(|member| member.allocated).sum();
        right_total
            .cmp(&left_total)
            .then_with(|| left.members[0].path.cmp(&right.members[0].path))
    });
    similar
}

struct SimilarClusters {
    parent: Vec<usize>,
    max_distance: Vec<u32>,
}

impl SimilarClusters {
    fn new(len: usize) -> Self {
        Self {
            parent: (0..len).collect(),
            max_distance: vec![0; len],
        }
    }

    fn root(&mut self, mut index: usize) -> usize {
        while self.parent[index] != index {
            self.parent[index] = self.parent[self.parent[index]];
            index = self.parent[index];
        }
        index
    }

    fn same(&mut self, left: usize, right: usize) -> bool {
        self.root(left) == self.root(right)
    }

    fn union(&mut self, left: usize, right: usize, distance: u32) {
        let left_root = self.root(left);
        let right_root = self.root(right);
        if left_root == right_root {
            return;
        }
        let combined = self.max_distance[left_root]
            .max(self.max_distance[right_root])
            .max(distance);
        self.parent[right_root] = left_root;
        self.max_distance[left_root] = combined;
    }

    fn distance(&self, root: usize) -> u32 {
        self.max_distance[root]
    }
}

fn similarity_pct(max_distance: u32) -> u8 {
    let lost = (max_distance.saturating_mul(100) + 32) / 64;
    u8::try_from(100u32.saturating_sub(lost)).unwrap_or(0)
}

fn similar_group_detail(group_id: u64, cluster: &SimilarCluster) -> DuplicateGroupDetail {
    DuplicateGroupDetail {
        group_id,
        match_kind: MatchKind::SimilarImage {
            similarity_pct: similarity_pct(cluster.max_distance),
        },
        members: cluster
            .members
            .iter()
            .map(|fingerprint| DuplicateMember {
                node_id: fingerprint.node_id,
                path: fingerprint.path.display().to_string(),
                path_b64: encode_path(&fingerprint.path),
                name: fingerprint.name.clone(),
                allocated: fingerprint.allocated,
                mtime: fingerprint.mtime,
                file_type: classify_file_type(fingerprint.name.as_bytes()),
                dimensions: Some(fingerprint.dimensions),
                kept: false,
            })
            .collect(),
        reclaimable_bytes: 0,
    }
}

fn is_similar_extension(name: &[u8]) -> bool {
    let Some(dot) = name.iter().rposition(|byte| *byte == b'.') else {
        return false;
    };
    let extension = &name[dot + 1..];
    extension.eq_ignore_ascii_case(b"jpg")
        || extension.eq_ignore_ascii_case(b"jpeg")
        || extension.eq_ignore_ascii_case(b"png")
        || extension.eq_ignore_ascii_case(b"webp")
}

fn is_protected_component(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".app")
        || matches!(
            lower.as_str(),
            ".git"
                | "library"
                | "appdata"
                | "node_modules"
                | "system"
                | "$recycle.bin"
                | ".trash"
                | "caches"
                | "cache"
                | ".cache"
        )
}

fn is_cache_or_system_path(path: &Path) -> bool {
    path.components().any(|component| match component {
        Component::Normal(name) => is_protected_component(&name.to_string_lossy()),
        _ => false,
    })
}

fn node_path_is_protected(tree: &Tree, id: NodeId) -> bool {
    let mut current = id;
    loop {
        if tree.is_root(current) {
            return is_cache_or_system_path(&tree.path(current));
        }
        if current == tree.root_id {
            return false;
        }
        if is_protected_component(&tree.name(current)) {
            return true;
        }
        current = tree.nodes[current as usize].parent;
    }
}

fn is_broken_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok() && std::fs::metadata(path).is_err()
}

/// Empty directories and dangling symlinks that are safe to surface. Package
/// and repository internals are never candidates.
pub fn structural_clutter(tree: &Tree) -> StructuralClutter {
    let mut empty_dirs = Vec::new();
    let mut broken_symlinks = Vec::new();
    let mut bytes = 0u64;
    let mut truncated = false;
    for id in (0..tree.nodes.len() as NodeId).rev() {
        let node = &tree.nodes[id as usize];
        if node.dead || id == tree.root_id || tree.is_root(id) {
            continue;
        }
        match node.kind {
            EntryKind::Directory => {
                if tree.child_count(id) != 0 {
                    continue;
                }
            }
            EntryKind::Symlink => {
                if !is_broken_symlink(&tree.path(id)) {
                    continue;
                }
            }
            _ => continue,
        }
        if node_path_is_protected(tree, id) {
            continue;
        }
        match node.kind {
            EntryKind::Directory => {
                if empty_dirs.len() >= CLUTTER_NODE_LIMIT {
                    truncated = true;
                    continue;
                }
                empty_dirs.push(id);
            }
            EntryKind::Symlink => {
                if broken_symlinks.len() >= CLUTTER_NODE_LIMIT {
                    truncated = true;
                    continue;
                }
                broken_symlinks.push(id);
            }
            _ => unreachable!(),
        }
        bytes = bytes.saturating_add(node.allocated);
    }
    StructuralClutter {
        empty_dirs,
        broken_symlinks,
        bytes,
        truncated,
    }
}

/// Downscaled PNG preview as a data URL. The image is never enlarged, and an
/// unreadable file reports the decode error rather than an empty thumbnail.
pub fn thumbnail_data_url(path: &Path, max_px: u32) -> Result<String> {
    use base64::Engine as _;

    let metadata = std::fs::metadata(path)?;
    if !metadata.is_file() {
        return Err(Error::UnsupportedFormat(format!(
            "not a regular file: {}",
            path.display()
        )));
    }
    let image = decode_image(path).map_err(image_error)?;
    let max_px = max_px.clamp(THUMBNAIL_MIN_PX, THUMBNAIL_MAX_PX);
    let (width, height) = image.dimensions();
    let thumbnail = if width <= max_px && height <= max_px {
        image
    } else {
        let scale = (f64::from(max_px) / f64::from(width.max(1)))
            .min(f64::from(max_px) / f64::from(height.max(1)));
        let target_width = ((f64::from(width) * scale).round() as u32).max(1);
        let target_height = ((f64::from(height) * scale).round() as u32).max(1);
        image.thumbnail(target_width, target_height)
    };
    let mut bytes = Vec::new();
    thumbnail
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .map_err(image_error)?;
    Ok(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

pub fn rgba_to_png_data_url(width: u32, height: u32, rgba: Vec<u8>, max_px: u32) -> Result<String> {
    use base64::Engine as _;

    let buffer = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| Error::internal("invalid RGBA image buffer dimensions"))?;
    let image = image::DynamicImage::ImageRgba8(buffer);
    let max_px = max_px.clamp(THUMBNAIL_MIN_PX, THUMBNAIL_MAX_PX);
    let resized = if width <= max_px && height <= max_px {
        image
    } else {
        image.thumbnail(max_px, max_px)
    };
    let mut bytes = Vec::new();
    resized
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .map_err(image_error)?;
    Ok(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::NewEntry;
    use base64::Engine as _;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "dustbunny-{label}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn insert(
        tree: &mut Tree,
        parent: NodeId,
        name: &str,
        kind: EntryKind,
        size: u64,
        mtime: i64,
    ) -> NodeId {
        tree.insert_entry(
            parent,
            NewEntry {
                name: name.as_bytes().to_vec(),
                kind,
                flags: 0,
                size,
                allocated: size,
                mtime,
            },
        )
        .expect("fixture entry")
    }

    fn insert_file(tree: &mut Tree, parent: NodeId, name: &str, size: u64, mtime: i64) -> NodeId {
        insert(tree, parent, name, EntryKind::File, size, mtime)
    }

    fn small_options() -> DuplicateOptions {
        DuplicateOptions {
            min_bytes: 1,
            max_files: 100,
            max_bytes: 1 << 20,
            max_items: 100,
        }
    }

    fn member(
        path: &str,
        mtime: i64,
        allocated: u64,
        dimensions: Option<(u32, u32)>,
    ) -> DuplicateMember {
        DuplicateMember {
            node_id: 0,
            path: path.to_owned(),
            path_b64: String::new(),
            name: path.rsplit('/').next().unwrap_or(path).to_owned(),
            allocated,
            mtime,
            file_type: FileType::Other,
            dimensions,
            kept: false,
        }
    }

    fn group(members: Vec<DuplicateMember>) -> DuplicateGroupDetail {
        DuplicateGroupDetail {
            group_id: 1,
            match_kind: MatchKind::ExactBytes,
            members,
            reclaimable_bytes: 0,
        }
    }

    fn kept_path(group: &DuplicateGroupDetail) -> &str {
        group
            .members
            .iter()
            .find(|member| member.kept)
            .map(|member| member.path.as_str())
            .expect("exactly one kept member")
    }

    #[test]
    fn dto_json_matches_the_frontend_contract() {
        assert_eq!(
            serde_json::to_value(MatchKind::ExactBytes).unwrap(),
            serde_json::json!("exact_bytes")
        );
        assert_eq!(
            serde_json::to_value(MatchKind::SimilarImage { similarity_pct: 91 }).unwrap(),
            serde_json::json!({"similar_image": {"similarity_pct": 91}})
        );
        assert_eq!(
            serde_json::to_value(DuplicateKeepRule::HighestResolution).unwrap(),
            serde_json::json!("highest_resolution")
        );
    }

    #[test]
    fn every_keep_rule_elects_the_right_member() {
        let members = vec![
            member("/alpha/b.jpg", 300, 10, Some((100, 100))),
            member("/beta/a.jpg", 200, 20, Some((200, 100))),
            member("/zz.jpg", 300, 30, None),
        ];
        for (rule, expected, reclaimable) in [
            (DuplicateKeepRule::Oldest, "/beta/a.jpg", 40),
            (DuplicateKeepRule::Newest, "/alpha/b.jpg", 50),
            (DuplicateKeepRule::ShortestPath, "/zz.jpg", 30),
            (DuplicateKeepRule::DeepestPath, "/alpha/b.jpg", 50),
            (DuplicateKeepRule::HighestResolution, "/beta/a.jpg", 40),
        ] {
            let mut selection = group(members.clone());
            apply_keep_rule(std::slice::from_mut(&mut selection), rule, None);
            assert_eq!(kept_path(&selection), expected, "{rule:?}");
            assert_eq!(selection.reclaimable_bytes, reclaimable, "{rule:?}");
        }

        let mut selection = group(members);
        apply_keep_rule(
            std::slice::from_mut(&mut selection),
            DuplicateKeepRule::Oldest,
            Some(Path::new("/alpha")),
        );
        assert_eq!(kept_path(&selection), "/alpha/b.jpg");
        assert_eq!(selection.reclaimable_bytes, 50);
    }

    fn elected(
        rule: DuplicateKeepRule,
        members: Vec<DuplicateMember>,
        prefer: Option<&Path>,
    ) -> (String, u64) {
        let mut selection = group(members);
        apply_keep_rule(std::slice::from_mut(&mut selection), rule, prefer);
        (
            kept_path(&selection).to_owned(),
            selection.reclaimable_bytes,
        )
    }

    #[test]
    fn keep_rule_ties_and_preferred_folder_are_deterministic() {
        let tie = vec![
            member("/x/a.jpg", 100, 5, None),
            member("/x/aaaaaa.jpg", 100, 7, None),
        ];
        let (path, reclaimable) = elected(DuplicateKeepRule::ShortestPath, tie.clone(), None);
        assert_eq!(path, "/x/a.jpg");
        assert_eq!(reclaimable, 7);

        let (path, _) = elected(DuplicateKeepRule::Oldest, tie.clone(), None);
        assert_eq!(path, "/x/a.jpg");

        let (path, _) = elected(
            DuplicateKeepRule::Newest,
            tie.clone(),
            Some(Path::new("/x/aaaaaa.jpg")),
        );
        assert_eq!(path, "/x/aaaaaa.jpg");

        let (path, _) = elected(
            DuplicateKeepRule::ShortestPath,
            tie,
            Some(Path::new("/x/aaaaaa.jpg")),
        );
        assert_eq!(path, "/x/aaaaaa.jpg");
    }

    #[test]
    fn highest_resolution_ties_fall_back_to_oldest() {
        let members = vec![
            member("/a/late.png", 300, 10, Some((100, 100))),
            member("/a/early.png", 100, 20, Some((100, 100))),
            member("/a/small-r.png", 50, 30, Some((10, 10))),
        ];
        let (path, _) = elected(DuplicateKeepRule::HighestResolution, members, None);
        assert_eq!(path, "/a/early.png");
    }

    #[test]
    fn exact_scan_matches_the_cleanup_duplicate_engine() {
        let root = temp_root("exact");
        fs::create_dir_all(&root).unwrap();
        for name in ["copy-a.bin", "copy-b.bin", "copy-c.bin"] {
            fs::write(root.join(name), [7u8; 4096]).unwrap();
        }
        fs::write(root.join("different.bin"), [8u8; 4096]).unwrap();

        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 1_700_000_000);
        insert_file(&mut tree, scan_root, "copy-a.bin", 4096, 1_600_000_000);
        insert_file(&mut tree, scan_root, "copy-b.bin", 4096, 1_650_000_000);
        insert_file(&mut tree, scan_root, "copy-c.bin", 4096, 1_700_000_000);
        insert_file(&mut tree, scan_root, "different.bin", 4096, 1_700_000_000);

        let options = small_options();
        let cancel = AtomicBool::new(false);
        let result = scan_groups(
            "scan",
            &tree,
            &options,
            false,
            DuplicateKeepRule::Oldest,
            None,
            &cancel,
        );
        assert_eq!(result.groups.len(), 1);
        assert_eq!(result.groups[0].group_id, 1);
        assert_eq!(result.groups[0].members.len(), 3);
        assert_eq!(result.groups[0].match_kind, MatchKind::ExactBytes);
        assert_eq!(result.reclaimed_bytes, 4096 * 2);
        assert_eq!(
            result.groups[0]
                .members
                .iter()
                .filter(|member| member.kept)
                .count(),
            1
        );
        assert_eq!(
            kept_path(&result.groups[0]),
            &root.join("copy-a.bin").display().to_string()
        );
        assert!(!result.truncated);
        assert_eq!(result.hashed_files, 4);

        let cleanup_scan = find_duplicates(
            collect_duplicate_candidates(&tree, options.min_bytes),
            "scan",
            &options,
        );
        assert_eq!(cleanup_scan.items.len(), 2);
        let cleanup_bytes: u64 = cleanup_scan.items.iter().map(|item| item.allocated).sum();
        assert_eq!(cleanup_bytes, result.reclaimed_bytes);
        assert_eq!(cleanup_scan.truncated, result.truncated);
        assert_eq!(
            cleanup_scan.items[0].duplicate.as_ref().unwrap().kept_name,
            "copy-a.bin"
        );

        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn hardlinked_copies_are_never_reclaimable() {
        let root = temp_root("hardlink");
        fs::create_dir_all(&root).unwrap();
        let original = root.join("original.bin");
        fs::write(&original, [3u8; 4096]).unwrap();
        fs::hard_link(&original, root.join("linked.bin")).unwrap();

        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 1_700_000_000);
        insert_file(&mut tree, scan_root, "original.bin", 4096, 1_600_000_000);
        insert_file(&mut tree, scan_root, "linked.bin", 4096, 1_600_000_000);

        let options = small_options();
        let cancel = AtomicBool::new(false);
        let result = scan_groups(
            "scan",
            &tree,
            &options,
            false,
            DuplicateKeepRule::Oldest,
            None,
            &cancel,
        );
        assert!(result.groups.is_empty());
        assert_eq!(result.reclaimed_bytes, 0);

        let cleanup_scan = find_duplicates(
            collect_duplicate_candidates(&tree, options.min_bytes),
            "scan",
            &options,
        );
        assert!(cleanup_scan.items.is_empty());

        let _ = fs::remove_dir_all(root);
    }

    fn gradient(width: u32, height: u32, descending: bool, seed: u32) -> image::RgbImage {
        let mut state: u32 = seed;
        image::RgbImage::from_fn(width, height, |x, y| {
            state = state
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223)
                .wrapping_add(y);
            let noise = i32::try_from((state >> 16) % 41).unwrap_or(0) - 20;
            let fraction = if descending { width - 1 - x } else { x };
            let base = (fraction as i32 * 255) / i32::try_from(width.max(2) - 1).unwrap_or(1);
            let value = u8::try_from((base + noise).clamp(0, 255)).unwrap_or(0);
            image::Rgb([value, value, value])
        })
    }

    fn insert_image_tree(tree: &mut Tree, root: &Path, names: &[&str]) -> NodeId {
        let scan_root = tree.add_scan_root(root, 0, 0, 1_700_000_000);
        for name in names {
            let size = fs::metadata(root.join(name)).unwrap().len();
            insert_file(tree, scan_root, name, size, 1_700_000_000);
        }
        scan_root
    }

    #[test]
    fn identical_images_hash_to_the_same_value() {
        let root = temp_root("dhash-identical");
        fs::create_dir_all(&root).unwrap();
        let image = gradient(400, 300, false, 0x9e37_79b9);
        let first = root.join("first.png");
        let second = root.join("second.png");
        image.save(&first).unwrap();
        image.save(&second).unwrap();
        let (left, dimensions) = dhash(&first).unwrap();
        let (right, _) = dhash(&second).unwrap();
        assert_eq!(dimensions, (400, 300));
        assert_eq!((left ^ right).count_ones(), 0);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn resized_reencoded_copy_groups_and_unrelated_image_does_not() {
        let root = temp_root("similar");
        fs::create_dir_all(&root).unwrap();
        gradient(800, 600, false, 0x9e37_79b9)
            .save(root.join("burst.png"))
            .unwrap();
        gradient(800, 600, false, 0x51ed_270b)
            .save(root.join("burst-copy.jpg"))
            .unwrap();
        gradient(800, 600, true, 0x2545_f491)
            .save(root.join("other.png"))
            .unwrap();
        for name in ["burst.png", "burst-copy.jpg", "other.png"] {
            assert!(
                fs::metadata(root.join(name)).unwrap().len() >= SIMILAR_MIN_BYTES,
                "{name} is large enough for the perceptual pass"
            );
        }

        let mut tree = Tree::new();
        insert_image_tree(
            &mut tree,
            &root,
            &["burst.png", "burst-copy.jpg", "other.png"],
        );

        let cancel = AtomicBool::new(false);
        let result = scan_groups(
            "scan",
            &tree,
            &DuplicateOptions::default(),
            true,
            DuplicateKeepRule::Oldest,
            None,
            &cancel,
        );
        assert!(result.similar.enabled);
        assert!(!result.similar.canceled);
        assert!(!result.similar.truncated);
        assert_eq!(result.similar.scanned_images, 3);
        assert_eq!(result.groups.len(), 1);
        let similar = &result.groups[0];
        assert!(matches!(
            similar.match_kind,
            MatchKind::SimilarImage { similarity_pct } if similarity_pct >= 91
        ));
        assert_eq!(similar.members.len(), 2);
        assert!(
            similar
                .members
                .iter()
                .all(|member| member.name != "other.png")
        );
        assert!(
            similar
                .members
                .iter()
                .any(|member| member.name == "burst.png")
        );
        assert!(
            similar
                .members
                .iter()
                .any(|member| member.name == "burst-copy.jpg")
        );
        assert!(
            similar
                .members
                .iter()
                .all(|member| member.dimensions.is_some())
        );
        assert_eq!(
            similar.members.iter().filter(|member| member.kept).count(),
            1
        );

        let other = dhash(&root.join("other.png")).unwrap().0;
        let burst = dhash(&root.join("burst.png")).unwrap().0;
        assert!(
            (other ^ burst).count_ones() > 12,
            "unrelated images stay far apart"
        );

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn canceled_similar_pass_returns_partial_groups() {
        let root = temp_root("similar-cancel");
        fs::create_dir_all(&root).unwrap();
        gradient(400, 300, false, 0x9e37_79b9)
            .save(root.join("shot.png"))
            .unwrap();
        let mut tree = Tree::new();
        insert_image_tree(&mut tree, &root, &["shot.png"]);

        let cancel = AtomicBool::new(true);
        let result = scan_groups(
            "scan",
            &tree,
            &DuplicateOptions::default(),
            true,
            DuplicateKeepRule::Oldest,
            None,
            &cancel,
        );
        assert!(result.similar.canceled);
        assert_eq!(result.similar.scanned_images, 0);
        assert!(result.groups.is_empty());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn structural_clutter_skips_protected_folders() {
        let root = temp_root("clutter");
        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 0);
        for (name, child) in [
            (".git", "empty-in-repo"),
            ("Mail.app", "empty-in-app"),
            ("node_modules", "empty-in-modules"),
            ("Library", "empty-in-library"),
            ("AppData", "empty-in-appdata"),
        ] {
            let protected = insert(&mut tree, scan_root, name, EntryKind::Directory, 0, 0);
            insert(&mut tree, protected, child, EntryKind::Directory, 0, 0);
        }
        let projects = insert(&mut tree, scan_root, "Projects", EntryKind::Directory, 0, 0);
        let empty = insert(
            &mut tree,
            projects,
            "empty-folder",
            EntryKind::Directory,
            0,
            0,
        );

        let clutter = structural_clutter(&tree);
        assert_eq!(clutter.empty_dirs, vec![empty]);
        assert!(clutter.broken_symlinks.is_empty());
        assert!(!clutter.truncated);
    }

    #[cfg(unix)]
    #[test]
    fn structural_clutter_finds_broken_symlinks() {
        let root = temp_root("clutter-symlink");
        fs::create_dir_all(&root).unwrap();
        std::os::unix::fs::symlink(root.join("missing"), root.join("broken")).unwrap();
        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 0);
        let broken = insert(&mut tree, scan_root, "broken", EntryKind::Symlink, 1, 0);

        let clutter = structural_clutter(&tree);
        assert_eq!(clutter.broken_symlinks, vec![broken]);
        assert!(clutter.empty_dirs.is_empty());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn thumbnail_is_a_bounded_png_data_url() {
        let root = temp_root("thumbnail");
        fs::create_dir_all(&root).unwrap();
        let path = root.join("photo.png");
        gradient(400, 300, false, 0x9e37_79b9).save(&path).unwrap();

        let data = thumbnail_data_url(&path, 64).unwrap();
        let encoded = data
            .strip_prefix("data:image/png;base64,")
            .expect("png data url");
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        let decoded = image::load_from_memory(&bytes).unwrap();
        assert_eq!(decoded.dimensions(), (64, 48));

        let full = thumbnail_data_url(&path, 1000).unwrap();
        let full_bytes = base64::engine::general_purpose::STANDARD
            .decode(full.strip_prefix("data:image/png;base64,").unwrap())
            .unwrap();
        assert_eq!(
            image::load_from_memory(&full_bytes).unwrap().dimensions(),
            (400, 300),
            "a thumbnail is never enlarged"
        );

        let notes = root.join("notes.txt");
        fs::write(&notes, b"plain text").unwrap();
        assert!(thumbnail_data_url(&notes, 64).is_err());
        assert!(thumbnail_data_url(&root.join("missing.png"), 64).is_err());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn head_tail_prefilter_rejects_tail_differences_without_full_hashing() {
        let root = temp_root("head-tail");
        fs::create_dir_all(&root).unwrap();
        let size = HEAD_SAMPLE_BYTES * 4;
        let mut left = vec![1u8; size];
        let mut right = vec![1u8; size];
        left[size - 1] = 2;
        right[size - 1] = 3;
        fs::write(root.join("left.bin"), &left).unwrap();
        fs::write(root.join("right.bin"), &right).unwrap();

        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 1_700_000_000);
        insert_file(&mut tree, scan_root, "left.bin", size as u64, 1_700_000_000);
        insert_file(
            &mut tree,
            scan_root,
            "right.bin",
            size as u64,
            1_700_000_000,
        );

        let options = DuplicateOptions {
            min_bytes: 1,
            max_files: 100,
            // Smaller than 2 * size so a full hash would truncate if pre-filter didn't eliminate them.
            max_bytes: size as u64,
            max_items: 100,
        };
        let cancel = AtomicBool::new(false);
        let result = scan_groups(
            "scan",
            &tree,
            &options,
            false,
            DuplicateKeepRule::Oldest,
            None,
            &cancel,
        );
        assert!(result.groups.is_empty());
        assert_eq!(result.hashed_files, 0);
        assert!(!result.truncated);
        assert!(DuplicateOptions::default().max_bytes >= 16 * 1024 * 1024 * 1024);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn similar_pool_retains_one_representative_from_exact_duplicate_group() {
        let root = temp_root("exact-plus-similar");
        fs::create_dir_all(&root).unwrap();
        let base = gradient(800, 600, false, 0x9e37_79b9);
        base.save(root.join("exact-a.png")).unwrap();
        fs::copy(root.join("exact-a.png"), root.join("exact-b.png")).unwrap();
        gradient(800, 600, false, 0x51ed_270b)
            .save(root.join("similar-c.jpg"))
            .unwrap();

        let mut tree = Tree::new();
        insert_image_tree(
            &mut tree,
            &root,
            &["exact-a.png", "exact-b.png", "similar-c.jpg"],
        );

        let cancel = AtomicBool::new(false);
        let result = scan_groups(
            "scan",
            &tree,
            &DuplicateOptions::default(),
            true,
            DuplicateKeepRule::Oldest,
            None,
            &cancel,
        );
        assert_eq!(result.groups.len(), 2);
        assert!(
            result
                .groups
                .iter()
                .any(|g| g.match_kind == MatchKind::ExactBytes)
        );
        assert!(
            result
                .groups
                .iter()
                .any(|g| matches!(g.match_kind, MatchKind::SimilarImage { .. }))
        );
        let _ = fs::remove_dir_all(root);
    }
}
