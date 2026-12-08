//! Duplicate detection, zero-loss deduplication, keep-rule election, and
//! similar-media matching.
//!
//! The exact pass narrows candidates by size, pre-filters with multi-threaded
//! head+tail BLAKE3 samples, and confirms matches with multi-threaded full-file
//! BLAKE3 hashing using 1 MiB I/O buffers. The perceptual pass supports dHash
//! and pHash over images (including HEIC/RAW/TIFF/AVIF via platform decoders),
//! keyframe-hashed videos, and energy-envelope hashed audio files.

use crate::blake3_hash::Blake3Hasher;
use crate::cleanup::{
    CleanupCategory, CleanupFailure, CleanupItem, DuplicateInfo, SafetyLevel,
    validate_path_for_cleanup_with_protected,
};
use crate::cleanup_env::CleanupEnvironment;
use crate::error::{Error, Result};
use crate::filetypes::{FileType, classify as classify_file_type};
use crate::platform::{EntryKind, FLAG_DENIED, FLAG_EXCLUDED, FLAG_PARTIAL, FileIdentity};
use crate::scan::ScanStatus;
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
    SimilarVideo { similarity_pct: u8 },
    SimilarAudio { similarity_pct: u8 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerceptualHashAlgorithm {
    #[default]
    DHash,
    PHash,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SimilarMediaOptions {
    pub threshold_pct: u8,
    pub algorithm: PerceptualHashAlgorithm,
    pub include_video: bool,
    pub include_audio: bool,
}

impl Default for SimilarMediaOptions {
    fn default() -> Self {
        Self {
            threshold_pct: 90,
            algorithm: PerceptualHashAlgorithm::DHash,
            include_video: false,
            include_audio: false,
        }
    }
}

impl SimilarMediaOptions {
    pub fn clamped_threshold_pct(self) -> u8 {
        self.threshold_pct.clamp(70, 99)
    }

    pub fn max_distance(self) -> u32 {
        let pct = u32::from(self.clamped_threshold_pct());
        let allowed_diff = 100u32.saturating_sub(pct);
        ((allowed_diff * 64) / 100).clamp(1, 20)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeduplicateMode {
    #[default]
    Auto,
    CloneOrReflink,
    Hardlink,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ZeroLossDeduplicateResult {
    pub replaced: usize,
    pub failed: usize,
    pub bytes_reclaimed: u64,
    pub strategy_used: String,
    pub errors: Vec<CleanupFailure>,
    pub finished_at: String,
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
    #[serde(default)]
    pub scanned_videos: usize,
    #[serde(default)]
    pub scanned_audios: usize,
    pub duration_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuplicatePhase {
    Exact,
    Similar,
}

/// How far a duplicate search has come. `total` is zero while the phase cannot
/// say how much work remains.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuplicateProgress {
    pub phase: DuplicatePhase,
    pub done: u64,
    pub total: u64,
}

/// Counts similar-media files as the workers start them. The total begins as
/// every raw candidate and shrinks to each filtered pool once it is known, so
/// the share only moves forward.
struct SimilarTracker<'a> {
    progress: &'a (dyn Fn(DuplicateProgress) + Sync),
    done: AtomicU64,
    total: AtomicU64,
}

impl SimilarTracker<'_> {
    fn settle(&self, raw: usize, pool: usize) {
        self.total
            .fetch_sub(raw.saturating_sub(pool) as u64, AtomicOrdering::Relaxed);
        self.report(self.done.load(AtomicOrdering::Relaxed));
    }

    fn step(&self) {
        let done = self.done.fetch_add(1, AtomicOrdering::Relaxed) + 1;
        self.report(done);
    }

    fn report(&self, done: u64) {
        (self.progress)(DuplicateProgress {
            phase: DuplicatePhase::Similar,
            done,
            total: self.total.load(AtomicOrdering::Relaxed).max(done),
        });
    }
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
const FULL_HASH_BUF_BYTES: usize = 1024 * 1024;
const SIMILAR_MIN_BYTES: u64 = 32 * 1024;
const SIMILAR_VIDEO_MIN_BYTES: u64 = 128 * 1024;
const SIMILAR_AUDIO_MIN_BYTES: u64 = 32 * 1024;
const SIMILAR_MAX_IMAGES: usize = 20_000;
const SIMILAR_MAX_VIDEOS: usize = 1_500;
const SIMILAR_MAX_AUDIOS: usize = 4_000;
const SIMILAR_MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const SIMILAR_MAX_WORKERS: usize = 8;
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
/// and the image/video/audio pools for the perceptual pass.
#[derive(Clone, Debug, Default)]
pub struct DuplicateCandidates {
    pub exact: Vec<DuplicateCandidate>,
    pub images: Vec<DuplicateCandidate>,
    pub videos: Vec<DuplicateCandidate>,
    pub audios: Vec<DuplicateCandidate>,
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

pub fn collect_media_candidates(
    tree: &Tree,
) -> (
    Vec<DuplicateCandidate>,
    Vec<DuplicateCandidate>,
    Vec<DuplicateCandidate>,
) {
    let mut images = Vec::new();
    let mut videos = Vec::new();
    let mut audios = Vec::new();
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
        if node.kind != EntryKind::File || node.allocated == 0 {
            continue;
        }
        let name = tree.name(id);
        let bytes = name.as_bytes();
        let is_img = node.size >= SIMILAR_MIN_BYTES && is_similar_extension(bytes);
        let is_vid = !is_img && node.size >= SIMILAR_VIDEO_MIN_BYTES && is_video_extension(bytes);
        let is_aud =
            !is_img && !is_vid && node.size >= SIMILAR_AUDIO_MIN_BYTES && is_audio_extension(bytes);
        if !is_img && !is_vid && !is_aud {
            continue;
        }
        let path = tree.path(id);
        if is_cache_or_system_path(&path) {
            continue;
        }
        let candidate = DuplicateCandidate {
            node_id: id,
            name,
            path,
            size: node.size,
            allocated: node.allocated,
            mtime: node.mtime,
        };
        if is_img {
            images.push(candidate);
        } else if is_vid {
            videos.push(candidate);
        } else {
            audios.push(candidate);
        }
    }
    images.sort_by(|left, right| left.path.cmp(&right.path));
    videos.sort_by(|left, right| left.path.cmp(&right.path));
    audios.sort_by(|left, right| left.path.cmp(&right.path));
    (images, videos, audios)
}

pub fn collect_candidates(tree: &Tree, options: &DuplicateOptions) -> DuplicateCandidates {
    let (images, videos, audios) = collect_media_candidates(tree);
    DuplicateCandidates {
        exact: collect_duplicate_candidates(tree, options.min_bytes),
        images,
        videos,
        audios,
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
        videos: candidates
            .videos
            .into_iter()
            .filter(|candidate| !environment.is_excluded(&candidate.path))
            .collect(),
        audios: candidates
            .audios
            .into_iter()
            .filter(|candidate| !environment.is_excluded(&candidate.path))
            .collect(),
    }
}

/// Compare file contents and report every copy except the oldest one in each
/// group. Sizes are only the first filter: a BLAKE3 hash of each file's head
/// and tail narrows the candidates, and a BLAKE3 hash of the whole content
/// confirms every reported group.
pub fn find_duplicates(
    candidates: Vec<DuplicateCandidate>,
    scan_id: &str,
    options: &DuplicateOptions,
) -> DuplicateScan {
    let pass = exact_groups(candidates, options, None, options.max_items, &|_| {});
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
    scan_groups_with_options(
        scan_id,
        candidates,
        options,
        include_similar,
        SimilarMediaOptions::default(),
        keep_rule,
        prefer_prefix,
        cancel,
        &|_| {},
    )
}

#[allow(clippy::too_many_arguments)]
pub fn scan_groups_with_options(
    scan_id: &str,
    candidates: DuplicateCandidates,
    options: &DuplicateOptions,
    include_similar: bool,
    similar_options: SimilarMediaOptions,
    keep_rule: DuplicateKeepRule,
    prefer_prefix: Option<&Path>,
    cancel: &AtomicBool,
    progress: &(dyn Fn(DuplicateProgress) + Sync),
) -> DuplicateScanResult {
    let started = Instant::now();
    let exact = exact_groups(
        candidates.exact,
        options,
        Some(cancel),
        options.max_items,
        progress,
    );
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
        run_similar_media(
            candidates.images,
            candidates.videos,
            candidates.audios,
            &exact_excluded,
            similar_options,
            cancel,
            progress,
        )
    } else {
        (
            Vec::new(),
            SimilarScanSummary {
                enabled: false,
                truncated: false,
                canceled: false,
                scanned_images: 0,
                scanned_videos: 0,
                scanned_audios: 0,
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

/// Drop the members a cleanup removed from a finished search instead of
/// searching again. A group left with one member is no longer a duplicate; a
/// group that lost its kept copy elects a new one by `rule`. Returns whether
/// anything changed.
pub fn prune_removed_members(
    result: &mut DuplicateScanResult,
    is_gone: impl Fn(NodeId) -> bool,
    rule: DuplicateKeepRule,
) -> bool {
    let mut changed = false;
    result.groups.retain_mut(|group| {
        let before = group.members.len();
        let lost_kept = group
            .members
            .iter()
            .any(|member| member.kept && is_gone(member.node_id));
        group.members.retain(|member| !is_gone(member.node_id));
        if group.members.len() == before {
            return true;
        }
        changed = true;
        if group.members.len() < 2 {
            return false;
        }
        if lost_kept {
            apply_keep_rule(std::slice::from_mut(group), rule, None);
        } else {
            group.reclaimable_bytes = group
                .members
                .iter()
                .filter(|member| !member.kept)
                .map(|member| member.allocated)
                .sum();
        }
        true
    });
    if changed {
        result.reclaimed_bytes = result
            .groups
            .iter()
            .map(|group| group.reclaimable_bytes)
            .sum();
    }
    changed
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
    #[cfg(test)]
    hashed_bytes: u64,
}

fn exact_groups(
    candidates: Vec<DuplicateCandidate>,
    options: &DuplicateOptions,
    cancel: Option<&AtomicBool>,
    max_groups: usize,
    progress: &dyn Fn(DuplicateProgress),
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
    let total = size_groups
        .iter()
        .map(|(_, files)| files.len() as u64)
        .sum();
    let mut done = 0u64;
    let report = |done: u64| {
        progress(DuplicateProgress {
            phase: DuplicatePhase::Exact,
            done,
            total,
        })
    };

    // Size groups are hashed a window at a time, so the many small groups a
    // real tree holds (mostly pairs) share one worker pool instead of being
    // read one group after another.
    let mut size_groups = size_groups.into_iter();
    let mut exhausted = false;
    while !exhausted {
        let mut window: Vec<(u64, bool, Vec<DuplicateCandidate>)> = Vec::new();
        let mut window_files = 0usize;
        let mut reserved_bytes = 0u64;
        while window_files < HASH_WINDOW_FILES {
            let Some((_, files)) = size_groups.next() else {
                exhausted = true;
                break;
            };
            report(done);
            done += files.len() as u64;
            if matched.len() >= max_groups || canceled(cancel) {
                truncated = true;
                exhausted = true;
                break;
            }
            if options.max_files.saturating_sub(hashed_files) < 2 {
                truncated = true;
                exhausted = true;
                break;
            }
            let file_size = files[0].size.max(1);
            let sampled = file_size > HEAD_SAMPLE_BYTES as u64;
            let read_cost = if sampled {
                2 * HEAD_SAMPLE_BYTES as u64
            } else {
                file_size
            };
            let affordable = usize::try_from(
                options
                    .max_bytes
                    .saturating_sub(hashed_bytes.saturating_add(reserved_bytes))
                    / read_cost,
            )
            .unwrap_or(usize::MAX);
            if affordable < 2 {
                truncated = true;
                continue;
            }
            let mut candidates = without_hardlink_siblings(files);
            if candidates.len() < 2 {
                continue;
            }
            if candidates.len() > affordable {
                candidates.truncate(affordable);
                truncated = true;
            }
            if sampled {
                reserved_bytes = reserved_bytes
                    .saturating_add(read_cost.saturating_mul(candidates.len() as u64));
            }
            window_files += candidates.len();
            window.push((file_size, sampled, candidates));
        }
        if window.is_empty() {
            continue;
        }

        let sampled_files: Vec<&DuplicateCandidate> = window
            .iter()
            .filter(|(_, sampled, _)| *sampled)
            .flat_map(|(_, _, files)| files.iter())
            .collect();
        let (sample_hashes, sample_bytes, sample_canceled) =
            parallel_hash(&sampled_files, cancel, |file, buffer| {
                hash_file_head_tail_blake3(
                    &file.path,
                    file.size.max(1),
                    &mut buffer[..HEAD_SAMPLE_BYTES],
                )
                .map(|(digest, read)| (digest, read as u64))
            });
        hashed_bytes = hashed_bytes.saturating_add(sample_bytes);
        if sample_canceled {
            truncated = true;
            break;
        }
        let mut sample_hashes = sample_hashes.into_iter();
        let mut to_hash_groups: Vec<(u64, Vec<DuplicateCandidate>)> = Vec::new();
        for (file_size, sampled, candidates) in window {
            let to_hash = if sampled {
                let mut sample_buckets: HashMap<[u8; 32], Vec<DuplicateCandidate>> = HashMap::new();
                for file in candidates {
                    if let Some(Some(digest)) = sample_hashes.next() {
                        sample_buckets.entry(digest).or_default().push(file);
                    }
                }
                let mut surviving: Vec<DuplicateCandidate> = sample_buckets
                    .into_values()
                    .filter(|bucket| bucket.len() > 1)
                    .flatten()
                    .collect();
                surviving.sort_by(|left, right| left.path.cmp(&right.path));
                surviving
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
            hashed_files += available;
            hashed_bytes =
                hashed_bytes.saturating_add((available as u64).saturating_mul(file_size));
            to_hash_groups.push((file_size, to_hash.into_iter().take(available).collect()));
        }

        let full_files: Vec<&DuplicateCandidate> = to_hash_groups
            .iter()
            .flat_map(|(_, files)| files.iter())
            .collect();
        let (full_hashes, _, full_canceled) = parallel_hash(&full_files, cancel, |file, buffer| {
            hash_file_blake3(&file.path, buffer, cancel).map(|digest| (digest, 0))
        });
        if full_canceled {
            truncated = true;
            break;
        }
        let mut full_hashes = full_hashes.into_iter();
        for (_, batch) in to_hash_groups {
            let mut buckets: HashMap<[u8; 32], Vec<DuplicateCandidate>> = HashMap::new();
            for file in batch {
                if let Some(Some(digest)) = full_hashes.next() {
                    buckets.entry(digest).or_default().push(file);
                }
            }
            let mut buckets: Vec<Vec<DuplicateCandidate>> = buckets
                .into_values()
                .filter(|bucket| bucket.len() > 1)
                .collect();
            buckets.sort_by(|left, right| left[0].path.cmp(&right[0].path));
            for mut group in buckets {
                group.sort_by(|left, right| {
                    left.mtime
                        .cmp(&right.mtime)
                        .then_with(|| left.path.cmp(&right.path))
                });
                matched.push(group);
                if matched.len() >= max_groups {
                    truncated = true;
                    exhausted = true;
                    break;
                }
            }
            if exhausted && matched.len() >= max_groups {
                break;
            }
        }
    }

    report(done);
    ExactPass {
        groups: matched,
        truncated,
        hashed_files,
        #[cfg(test)]
        hashed_bytes,
    }
}

/// Files hashed per pass of the exact search. Large enough to keep every
/// worker busy across many small size groups.
const HASH_WINDOW_FILES: usize = 256;

/// Hash `files` on a bounded pool, one buffer per worker. Returns each file's
/// digest in order (`None` when it could not be read), the bytes the hasher
/// reported reading, and whether the pass was canceled.
fn parallel_hash(
    files: &[&DuplicateCandidate],
    cancel: Option<&AtomicBool>,
    hash: impl Fn(&DuplicateCandidate, &mut [u8]) -> std::io::Result<([u8; 32], u64)> + Sync,
) -> (Vec<Option<[u8; 32]>>, u64, bool) {
    let count = files.len();
    let next = AtomicUsize::new(0);
    let total_bytes = AtomicU64::new(0);
    let was_canceled = AtomicBool::new(false);
    let results: Mutex<Vec<Option<[u8; 32]>>> = Mutex::new(vec![None; count]);
    let workers = similar_workers().min(count);
    let work = || {
        let mut buffer = vec![0u8; FULL_HASH_BUF_BYTES.max(HEAD_SAMPLE_BYTES)];
        loop {
            if canceled(cancel) {
                was_canceled.store(true, AtomicOrdering::Relaxed);
                break;
            }
            let index = next.fetch_add(1, AtomicOrdering::Relaxed);
            let Some(file) = files.get(index) else {
                break;
            };
            if let Ok((digest, read)) = hash(file, &mut buffer)
                && let Ok(mut guard) = results.lock()
            {
                total_bytes.fetch_add(read, AtomicOrdering::Relaxed);
                guard[index] = Some(digest);
            }
        }
    };
    if workers <= 1 {
        work();
    } else {
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(work);
            }
        });
    }
    (
        results
            .into_inner()
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
        total_bytes.load(AtomicOrdering::Relaxed),
        was_canceled.load(AtomicOrdering::Relaxed) || canceled(cancel),
    )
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

fn hash_file_head_tail_blake3(
    path: &Path,
    file_size: u64,
    buffer: &mut [u8],
) -> std::io::Result<([u8; 32], usize)> {
    use std::io::{Seek, SeekFrom};

    let mut file = File::open(path)?;
    let mut hasher = Blake3Hasher::new();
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

fn hash_file_blake3(
    path: &Path,
    buffer: &mut [u8],
    cancel: Option<&AtomicBool>,
) -> std::io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hasher = Blake3Hasher::new();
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

/// Replace byte-identical duplicates with APFS clones (`clonefile`), Btrfs/XFS
/// reflinks (`FICLONE`), or hardlinks so every file path remains intact while
/// reclaiming physical disk blocks.
pub fn deduplicate_group_zero_loss(
    kept_path: &Path,
    target_paths: &[PathBuf],
    mode: DeduplicateMode,
    scope_roots: &[PathBuf],
    data_dir: &Path,
    user_protected: &[PathBuf],
) -> Result<ZeroLossDeduplicateResult> {
    let kept_meta = std::fs::metadata(kept_path)?;
    if !kept_meta.is_file() {
        return Err(Error::InvalidPath(format!(
            "kept path is not a regular file: {}",
            kept_path.display()
        )));
    }
    let kept_size = kept_meta.len();
    let kept_id = crate::platform::sized_meta(&kept_meta, kept_path).identity;
    let mut buf = vec![0u8; FULL_HASH_BUF_BYTES];
    let kept_digest = hash_file_blake3(kept_path, &mut buf, None)?;

    let mut replaced = 0usize;
    let mut failed = 0usize;
    let mut bytes_reclaimed = 0u64;
    let mut used_clone = false;
    let mut used_hardlink = false;
    let mut errors = Vec::new();

    for target in target_paths {
        if target == kept_path {
            continue;
        }
        if let Err(err) =
            validate_path_for_cleanup_with_protected(target, scope_roots, data_dir, user_protected)
        {
            failed += 1;
            errors.push(CleanupFailure {
                path: target.display().to_string(),
                message: err.to_string(),
            });
            continue;
        }
        let target_meta = match std::fs::symlink_metadata(target) {
            Ok(meta) if meta.is_file() => meta,
            Ok(_) => {
                failed += 1;
                errors.push(CleanupFailure {
                    path: target.display().to_string(),
                    message: "target is not a regular file".to_owned(),
                });
                continue;
            }
            Err(err) => {
                failed += 1;
                errors.push(CleanupFailure {
                    path: target.display().to_string(),
                    message: err.to_string(),
                });
                continue;
            }
        };
        let target_sized = crate::platform::sized_meta(&target_meta, target);
        if kept_id.is_some() && target_sized.identity == kept_id {
            continue;
        }
        if target_meta.len() != kept_size {
            failed += 1;
            errors.push(CleanupFailure {
                path: target.display().to_string(),
                message: "file size changed since scan; skipped for safety".to_owned(),
            });
            continue;
        }
        match hash_file_blake3(target, &mut buf, None) {
            Ok(digest) if digest == kept_digest => {}
            Ok(_) => {
                failed += 1;
                errors.push(CleanupFailure {
                    path: target.display().to_string(),
                    message: "file contents differ from kept copy; skipped for safety".to_owned(),
                });
                continue;
            }
            Err(err) => {
                failed += 1;
                errors.push(CleanupFailure {
                    path: target.display().to_string(),
                    message: err.to_string(),
                });
                continue;
            }
        }

        match replace_duplicate_zero_loss(kept_path, target, mode) {
            Ok(strategy) => {
                replaced += 1;
                bytes_reclaimed = bytes_reclaimed.saturating_add(target_sized.allocated);
                if strategy == "hardlink" {
                    used_hardlink = true;
                } else {
                    used_clone = true;
                }
            }
            Err(err) => {
                failed += 1;
                errors.push(CleanupFailure {
                    path: target.display().to_string(),
                    message: err.to_string(),
                });
            }
        }
    }

    let strategy_used = match (used_clone, used_hardlink) {
        (true, true) => "mixed".to_owned(),
        (true, false) => {
            #[cfg(target_os = "macos")]
            {
                "apfs_clone".to_owned()
            }
            #[cfg(not(target_os = "macos"))]
            {
                "reflink".to_owned()
            }
        }
        (false, true) => "hardlink".to_owned(),
        (false, false) => "none".to_owned(),
    };

    Ok(ZeroLossDeduplicateResult {
        replaced,
        failed,
        bytes_reclaimed,
        strategy_used,
        errors,
        finished_at: crate::now_rfc3339(),
    })
}

fn replace_duplicate_zero_loss(
    kept_path: &Path,
    target_path: &Path,
    mode: DeduplicateMode,
) -> std::io::Result<&'static str> {
    let parent = target_path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "target has no parent dir")
    })?;
    let temp_name = format!(".dustbunny-dedup-{}.tmp", uuid::Uuid::now_v7());
    let temp_path = parent.join(temp_name);

    let strategy = match mode {
        DeduplicateMode::CloneOrReflink => {
            create_cow_clone(kept_path, &temp_path)?;
            "clone"
        }
        DeduplicateMode::Hardlink => {
            std::fs::hard_link(kept_path, &temp_path)?;
            "hardlink"
        }
        DeduplicateMode::Auto => {
            if create_cow_clone(kept_path, &temp_path).is_ok() {
                "clone"
            } else {
                let _ = std::fs::remove_file(&temp_path);
                std::fs::hard_link(kept_path, &temp_path)?;
                "hardlink"
            }
        }
    };

    if let Err(err) = atomic_replace_file(&temp_path, target_path) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(err);
    }
    Ok(strategy)
}

fn atomic_replace_file(source: &Path, destination: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::rename(source, destination)
    }
    #[cfg(windows)]
    {
        let backup = destination.with_extension(format!("dustbunny-bak-{}", uuid::Uuid::now_v7()));
        std::fs::rename(destination, &backup)?;
        match std::fs::rename(source, destination) {
            Ok(()) => {
                let _ = std::fs::remove_file(&backup);
                Ok(())
            }
            Err(err) => {
                let _ = std::fs::rename(&backup, destination);
                Err(err)
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn create_cow_clone(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt as _;

    unsafe extern "C" {
        fn clonefile(src: *const libc::c_char, dst: *const libc::c_char, flags: u32)
        -> libc::c_int;
    }

    let c_src = CString::new(src.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "nul in src path"))?;
    let c_dst = CString::new(dst.as_os_str().as_bytes())
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "nul in dst path"))?;
    let rc = unsafe { clonefile(c_src.as_ptr(), c_dst.as_ptr(), 0) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(target_os = "linux")]
fn create_cow_clone(src: &Path, dst: &Path) -> std::io::Result<()> {
    use std::os::unix::io::AsRawFd as _;

    const FICLONE: libc::c_ulong = 0x4004_9409;
    let src_file = File::open(src)?;
    let dst_file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dst)?;
    let rc = unsafe { libc::ioctl(dst_file.as_raw_fd(), FICLONE as _, src_file.as_raw_fd()) };
    if rc == 0 {
        Ok(())
    } else {
        let err = std::io::Error::last_os_error();
        drop(dst_file);
        let _ = std::fs::remove_file(dst);
        Err(err)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn create_cow_clone(_src: &Path, _dst: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "copy-on-write cloning is not supported on this platform",
    ))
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SimilarMediaKind {
    Image,
    Video,
    Audio,
}

#[derive(Clone, Debug)]
struct MediaFingerprint {
    node_id: NodeId,
    path: PathBuf,
    name: String,
    allocated: u64,
    mtime: i64,
    hash: u64,
    dimensions: Option<(u32, u32)>,
}

struct SimilarCluster {
    kind: SimilarMediaKind,
    max_distance: u32,
    members: Vec<MediaFingerprint>,
}

fn run_similar_media(
    image_candidates: Vec<DuplicateCandidate>,
    video_candidates: Vec<DuplicateCandidate>,
    audio_candidates: Vec<DuplicateCandidate>,
    exact_members: &HashSet<NodeId>,
    options: SimilarMediaOptions,
    cancel: &AtomicBool,
    progress: &(dyn Fn(DuplicateProgress) + Sync),
) -> (Vec<SimilarCluster>, SimilarScanSummary) {
    let started = Instant::now();
    let raw_total = image_candidates.len()
        + if options.include_video {
            video_candidates.len()
        } else {
            0
        }
        + if options.include_audio {
            audio_candidates.len()
        } else {
            0
        };
    let tracker = SimilarTracker {
        progress,
        done: AtomicU64::new(0),
        total: AtomicU64::new(raw_total as u64),
    };
    tracker.report(0);
    let max_distance = options.max_distance();
    let mut summary = SimilarScanSummary {
        enabled: true,
        truncated: false,
        canceled: cancel.load(AtomicOrdering::Relaxed),
        scanned_images: 0,
        scanned_videos: 0,
        scanned_audios: 0,
        duration_ms: 0,
    };
    if summary.canceled {
        summary.duration_ms = started.elapsed().as_millis() as u64;
        return (Vec::new(), summary);
    }

    let mut all_clusters = Vec::new();

    let (img_clusters, img_scanned, img_trunc) = run_similar_images(
        image_candidates,
        exact_members,
        options.algorithm,
        max_distance,
        cancel,
        &tracker,
    );
    summary.scanned_images = img_scanned;
    summary.truncated |= img_trunc;
    all_clusters.extend(img_clusters);

    if options.include_video && !cancel.load(AtomicOrdering::Relaxed) {
        let (vid_clusters, vid_scanned, vid_trunc) = run_similar_videos(
            video_candidates,
            exact_members,
            options.algorithm,
            max_distance,
            cancel,
            &tracker,
        );
        summary.scanned_videos = vid_scanned;
        summary.truncated |= vid_trunc;
        all_clusters.extend(vid_clusters);
    }

    if options.include_audio && !cancel.load(AtomicOrdering::Relaxed) {
        let (aud_clusters, aud_scanned, aud_trunc) = run_similar_audios(
            audio_candidates,
            exact_members,
            max_distance,
            cancel,
            &tracker,
        );
        summary.scanned_audios = aud_scanned;
        summary.truncated |= aud_trunc;
        all_clusters.extend(aud_clusters);
    }

    all_clusters.sort_by(|left, right| {
        let left_total: u64 = left.members.iter().map(|member| member.allocated).sum();
        let right_total: u64 = right.members.iter().map(|member| member.allocated).sum();
        right_total
            .cmp(&left_total)
            .then_with(|| left.members[0].path.cmp(&right.members[0].path))
    });

    summary.canceled = cancel.load(AtomicOrdering::Relaxed);
    summary.duration_ms = started.elapsed().as_millis() as u64;
    (all_clusters, summary)
}

fn filter_similar_pool(
    candidates: Vec<DuplicateCandidate>,
    exact_members: &HashSet<NodeId>,
    min_bytes: u64,
    max_items: usize,
    ext_check: fn(&[u8]) -> bool,
) -> (Vec<DuplicateCandidate>, bool) {
    let mut items: Vec<DuplicateCandidate> = candidates
        .into_iter()
        .filter(|candidate| !exact_members.contains(&candidate.node_id))
        .filter(|candidate| candidate.size >= min_bytes && candidate.allocated > 0)
        .filter(|candidate| ext_check(candidate.name.as_bytes()))
        .filter(|candidate| !is_cache_or_system_path(&candidate.path))
        .collect();
    items.sort_by(|left, right| left.path.cmp(&right.path));
    let mut identities: HashSet<FileIdentity> = HashSet::new();
    items.retain(|candidate| match file_identity(&candidate.path) {
        Some(identity) => identities.insert(identity),
        None => true,
    });
    let mut truncated = false;
    if items.len() > max_items {
        items.truncate(max_items);
        truncated = true;
    }
    (items, truncated)
}

fn run_similar_images(
    candidates: Vec<DuplicateCandidate>,
    exact_members: &HashSet<NodeId>,
    algorithm: PerceptualHashAlgorithm,
    max_distance: u32,
    cancel: &AtomicBool,
    tracker: &SimilarTracker<'_>,
) -> (Vec<SimilarCluster>, usize, bool) {
    let raw = candidates.len();
    let (images, mut truncated) = filter_similar_pool(
        candidates,
        exact_members,
        SIMILAR_MIN_BYTES,
        SIMILAR_MAX_IMAGES,
        is_similar_extension,
    );
    let count = images.len();
    tracker.settle(raw, count);
    if count == 0 {
        return (Vec::new(), 0, truncated);
    }
    let next = AtomicUsize::new(0);
    let read_bytes = AtomicU64::new(0);
    let exceeded = AtomicBool::new(false);
    let results: Mutex<Vec<Option<MediaFingerprint>>> =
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
                    tracker.step();
                    let cost = candidate.size.max(1);
                    let previous = read_bytes.fetch_add(cost, AtomicOrdering::Relaxed);
                    if previous.saturating_add(cost) > SIMILAR_MAX_BYTES {
                        exceeded.store(true, AtomicOrdering::Relaxed);
                        break;
                    }
                    if let Ok((hash, dimensions)) = hash_image(&candidate.path, algorithm)
                        && let Ok(mut slot) = results.lock()
                        && let Some(slot) = slot.get_mut(index)
                    {
                        *slot = Some(MediaFingerprint {
                            node_id: candidate.node_id,
                            path: candidate.path.clone(),
                            name: candidate.name.clone(),
                            allocated: candidate.allocated,
                            mtime: candidate.mtime,
                            hash,
                            dimensions: Some(dimensions),
                        });
                    }
                }
            });
        }
    });

    let fingerprints: Vec<MediaFingerprint> = results
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .into_iter()
        .flatten()
        .collect();
    let scanned = fingerprints.len();
    truncated |= exceeded.load(AtomicOrdering::Relaxed);
    let clusters = cluster_fingerprints(fingerprints, SimilarMediaKind::Image, max_distance);
    (clusters, scanned, truncated)
}

fn run_similar_videos(
    candidates: Vec<DuplicateCandidate>,
    exact_members: &HashSet<NodeId>,
    algorithm: PerceptualHashAlgorithm,
    max_distance: u32,
    cancel: &AtomicBool,
    tracker: &SimilarTracker<'_>,
) -> (Vec<SimilarCluster>, usize, bool) {
    let raw = candidates.len();
    let (videos, mut truncated) = filter_similar_pool(
        candidates,
        exact_members,
        SIMILAR_VIDEO_MIN_BYTES,
        SIMILAR_MAX_VIDEOS,
        is_video_extension,
    );
    let count = videos.len();
    tracker.settle(raw, count);
    if count < 2 {
        return (Vec::new(), 0, truncated);
    }
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<MediaFingerprint>>> =
        Mutex::new((0..count).map(|_| None).collect());
    let workers = similar_workers().min(4).min(count);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    if cancel.load(AtomicOrdering::Relaxed) {
                        break;
                    }
                    let index = next.fetch_add(1, AtomicOrdering::Relaxed);
                    let Some(candidate) = videos.get(index) else {
                        break;
                    };
                    tracker.step();
                    if let Ok((hash, dimensions)) = video_keyframe_hash(&candidate.path, algorithm)
                        && let Ok(mut slot) = results.lock()
                        && let Some(slot) = slot.get_mut(index)
                    {
                        *slot = Some(MediaFingerprint {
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

    let fingerprints: Vec<MediaFingerprint> = results
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .into_iter()
        .flatten()
        .collect();
    let scanned = fingerprints.len();
    truncated |= false;
    let clusters = cluster_fingerprints(fingerprints, SimilarMediaKind::Video, max_distance);
    (clusters, scanned, truncated)
}

fn run_similar_audios(
    candidates: Vec<DuplicateCandidate>,
    exact_members: &HashSet<NodeId>,
    max_distance: u32,
    cancel: &AtomicBool,
    tracker: &SimilarTracker<'_>,
) -> (Vec<SimilarCluster>, usize, bool) {
    let raw = candidates.len();
    let (audios, truncated) = filter_similar_pool(
        candidates,
        exact_members,
        SIMILAR_AUDIO_MIN_BYTES,
        SIMILAR_MAX_AUDIOS,
        is_audio_extension,
    );
    let count = audios.len();
    tracker.settle(raw, count);
    if count < 2 {
        return (Vec::new(), 0, truncated);
    }
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<MediaFingerprint>>> =
        Mutex::new((0..count).map(|_| None).collect());
    let workers = similar_workers().min(count);

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    if cancel.load(AtomicOrdering::Relaxed) {
                        break;
                    }
                    let index = next.fetch_add(1, AtomicOrdering::Relaxed);
                    let Some(candidate) = audios.get(index) else {
                        break;
                    };
                    tracker.step();
                    if let Ok(hash) = audio_envelope_hash(&candidate.path)
                        && let Ok(mut slot) = results.lock()
                        && let Some(slot) = slot.get_mut(index)
                    {
                        *slot = Some(MediaFingerprint {
                            node_id: candidate.node_id,
                            path: candidate.path.clone(),
                            name: candidate.name.clone(),
                            allocated: candidate.allocated,
                            mtime: candidate.mtime,
                            hash,
                            dimensions: None,
                        });
                    }
                }
            });
        }
    });

    let fingerprints: Vec<MediaFingerprint> = results
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .into_iter()
        .flatten()
        .collect();
    let scanned = fingerprints.len();
    let clusters = cluster_fingerprints(fingerprints, SimilarMediaKind::Audio, max_distance);
    (clusters, scanned, truncated)
}

fn similar_workers() -> usize {
    std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(2)
        .clamp(2, SIMILAR_MAX_WORKERS)
}

fn hash_image(
    path: &Path,
    algorithm: PerceptualHashAlgorithm,
) -> std::result::Result<(u64, (u32, u32)), image::ImageError> {
    match algorithm {
        PerceptualHashAlgorithm::DHash => dhash(path),
        PerceptualHashAlgorithm::PHash => phash(path),
    }
}

fn dhash_from_image(image: &image::DynamicImage) -> (u64, (u32, u32)) {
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
    (hash, dimensions)
}

fn phash_from_image(image: &image::DynamicImage) -> (u64, (u32, u32)) {
    let dimensions = image.dimensions();
    let luma = image.to_luma8();
    let small = image::imageops::resize(&luma, 32, 32, image::imageops::FilterType::Triangle);

    let mut pixels = [[0.0f64; 32]; 32];
    for (y, row) in pixels.iter_mut().enumerate() {
        for (x, cell) in row.iter_mut().enumerate() {
            *cell = f64::from(small.get_pixel(x as u32, y as u32)[0]);
        }
    }

    let mut cos_table = [[0.0f64; 32]; 8];
    for (u, row) in cos_table.iter_mut().enumerate() {
        let alpha = if u == 0 {
            std::f64::consts::FRAC_1_SQRT_2
        } else {
            1.0
        };
        for (x, entry) in row.iter_mut().enumerate() {
            *entry =
                alpha * ((2.0 * x as f64 + 1.0) * u as f64 * std::f64::consts::PI / 64.0).cos();
        }
    }

    let mut row_dct = [[0.0f64; 8]; 32];
    for y in 0..32 {
        for u in 0..8 {
            let mut sum = 0.0;
            for x in 0..32 {
                sum += pixels[y][x] * cos_table[u][x];
            }
            row_dct[y][u] = sum;
        }
    }

    let mut dct = [0.0f64; 64];
    for v in 0..8 {
        for u in 0..8 {
            let mut sum = 0.0;
            for y in 0..32 {
                sum += row_dct[y][u] * cos_table[v][y];
            }
            dct[v * 8 + u] = sum;
        }
    }

    let mut ac_values: Vec<f64> = dct[1..].to_vec();
    ac_values.sort_by(|a, b| a.total_cmp(b));
    let median = ac_values[ac_values.len() / 2];

    let mut hash = 0u64;
    for (index, &value) in dct.iter().enumerate() {
        if index > 0 && value > median {
            hash |= 1u64 << index;
        }
    }
    (hash, dimensions)
}

fn dhash(path: &Path) -> std::result::Result<(u64, (u32, u32)), image::ImageError> {
    let image = decode_image(path)?;
    Ok(dhash_from_image(&image))
}

pub fn phash(path: &Path) -> std::result::Result<(u64, (u32, u32)), image::ImageError> {
    let image = decode_image(path)?;
    Ok(phash_from_image(&image))
}

fn decode_image(path: &Path) -> std::result::Result<image::DynamicImage, image::ImageError> {
    let primary = (|| -> std::result::Result<image::DynamicImage, image::ImageError> {
        let mut reader = image::ImageReader::open(path)?.with_guessed_format()?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(IMAGE_MAX_ALLOC);
        reader.limits(limits);
        reader.decode()
    })();
    if primary.is_ok() {
        return primary;
    }
    if needs_external_image_decoder(path)
        && let Ok(decoded) = decode_image_via_platform_tool(path)
    {
        return Ok(decoded);
    }
    primary
}

fn needs_external_image_decoder(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| is_extended_image_extension(name.as_bytes()))
        .unwrap_or(false)
}

fn decode_image_via_platform_tool(
    path: &Path,
) -> std::result::Result<image::DynamicImage, image::ImageError> {
    let temp = std::env::temp_dir().join(format!("dustbunny-img-{}.png", uuid::Uuid::now_v7()));

    #[cfg(target_os = "macos")]
    let converted = crate::process::command("/usr/bin/sips")
        .args(["-s", "format", "png", "-Z", "512"])
        .arg(path)
        .arg("--out")
        .arg(&temp)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success());

    #[cfg(not(target_os = "macos"))]
    let converted = crate::process::command("ffmpeg")
        .args(["-y", "-v", "error", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-vf", "scale='min(512,iw)':-1"])
        .arg(&temp)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
        || crate::process::command("magick")
            .arg(path)
            .args(["-thumbnail", "512x512>"])
            .arg(&temp)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());

    if !converted {
        let _ = std::fs::remove_file(&temp);
        return Err(image::ImageError::Unsupported(
            image::error::UnsupportedError::from_format_and_kind(
                image::error::ImageFormatHint::Unknown,
                image::error::UnsupportedErrorKind::Format(image::error::ImageFormatHint::Unknown),
            ),
        ));
    }

    let decoded = image::open(&temp);
    let _ = std::fs::remove_file(&temp);
    decoded
}

fn video_keyframe_hash(
    path: &Path,
    algorithm: PerceptualHashAlgorithm,
) -> std::io::Result<(u64, Option<(u32, u32)>)> {
    let temp = std::env::temp_dir().join(format!("dustbunny-vid-{}.png", uuid::Uuid::now_v7()));
    let ok = crate::process::command("ffmpeg")
        .args(["-y", "-v", "error", "-ss", "00:00:01", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-vf", "scale='min(320,iw)':-1"])
        .arg(&temp)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success() && temp.is_file());

    let extracted = if ok {
        Some(temp.clone())
    } else {
        let _ = std::fs::remove_file(&temp);
        #[cfg(target_os = "macos")]
        {
            let dir = std::env::temp_dir().join(format!("dustbunny-ql-{}", uuid::Uuid::now_v7()));
            if std::fs::create_dir_all(&dir).is_ok() {
                let status = crate::process::command("qlmanage")
                    .args(["-t", "-s", "256", "-o"])
                    .arg(&dir)
                    .arg(path)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
                let found = if status.is_ok_and(|s| s.success()) {
                    std::fs::read_dir(&dir).ok().and_then(|entries| {
                        entries
                            .flatten()
                            .map(|entry| entry.path())
                            .find(|p| p.extension().is_some_and(|e| e == "png"))
                    })
                } else {
                    None
                };
                if let Some(png) = found {
                    if std::fs::rename(&png, &temp).is_ok() {
                        let _ = std::fs::remove_dir_all(&dir);
                        Some(temp.clone())
                    } else {
                        let _ = std::fs::remove_dir_all(&dir);
                        None
                    }
                } else {
                    let _ = std::fs::remove_dir_all(&dir);
                    None
                }
            } else {
                None
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    };

    let Some(frame_path) = extracted else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "no video keyframe decoder available",
        ));
    };

    let result = image::open(&frame_path)
        .map(|img| {
            let (hash, dims) = match algorithm {
                PerceptualHashAlgorithm::DHash => dhash_from_image(&img),
                PerceptualHashAlgorithm::PHash => phash_from_image(&img),
            };
            (hash, Some(dims))
        })
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err.to_string()));
    let _ = std::fs::remove_file(&frame_path);
    result
}

pub fn audio_envelope_hash(path: &Path) -> std::io::Result<u64> {
    if let Ok(samples) = decode_wav_mono_samples(path)
        && samples.len() >= 65
    {
        return Ok(energy_envelope_dhash(&samples));
    }
    let output = crate::process::command("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-t", "60", "-ac", "1", "-ar", "8000", "-f", "s16le", "-"])
        .output()?;
    if !output.status.success() || output.stdout.len() < 130 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "cannot decode audio stream",
        ));
    }
    let samples: Vec<f32> = output
        .stdout
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32768.0)
        .collect();
    Ok(energy_envelope_dhash(&samples))
}

fn decode_wav_mono_samples(path: &Path) -> std::io::Result<Vec<f32>> {
    let mut file = File::open(path)?;
    let mut header = [0u8; 12];
    file.read_exact(&mut header)?;
    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "not a WAV file",
        ));
    }

    let mut audio_format = 1u16;
    let mut channels = 1u16;
    let mut bits_per_sample = 16u16;
    let mut data_bytes: Vec<u8> = Vec::new();
    let max_read = 8 * 1024 * 1024usize;

    loop {
        let mut chunk_head = [0u8; 8];
        if file.read_exact(&mut chunk_head).is_err() {
            break;
        }
        let chunk_id = &chunk_head[0..4];
        let chunk_size = u32::from_le_bytes(chunk_head[4..8].try_into().unwrap()) as usize;
        if chunk_id == b"fmt " && chunk_size >= 16 {
            let mut fmt = vec![0u8; chunk_size.min(64)];
            file.read_exact(&mut fmt)?;
            audio_format = u16::from_le_bytes([fmt[0], fmt[1]]);
            channels = u16::from_le_bytes([fmt[2], fmt[3]]).max(1);
            bits_per_sample = u16::from_le_bytes([fmt[14], fmt[15]]);
            if chunk_size > fmt.len() {
                use std::io::{Seek, SeekFrom};
                let _ = file.seek(SeekFrom::Current((chunk_size - fmt.len()) as i64));
            }
        } else if chunk_id == b"data" {
            let to_read = chunk_size.min(max_read);
            data_bytes.resize(to_read, 0);
            let n = read_chunk(&mut file, &mut data_bytes)?;
            data_bytes.truncate(n);
            break;
        } else {
            use std::io::{Seek, SeekFrom};
            let skip = chunk_size + (chunk_size & 1);
            if file.seek(SeekFrom::Current(skip as i64)).is_err() {
                break;
            }
        }
    }

    if data_bytes.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "WAV missing data chunk",
        ));
    }

    let ch = usize::from(channels);
    let mut samples = Vec::new();
    match (audio_format, bits_per_sample) {
        (1, 16) => {
            let frame_bytes = 2 * ch;
            for frame in data_bytes.chunks_exact(frame_bytes) {
                let mut sum = 0.0f32;
                for c in 0..ch {
                    let v = i16::from_le_bytes([frame[c * 2], frame[c * 2 + 1]]);
                    sum += f32::from(v) / 32768.0;
                }
                samples.push(sum / ch as f32);
            }
        }
        (1, 8) => {
            for frame in data_bytes.chunks_exact(ch) {
                let mut sum = 0.0f32;
                for &b in frame {
                    sum += (f32::from(b) - 128.0) / 128.0;
                }
                samples.push(sum / ch as f32);
            }
        }
        (3, 32) => {
            let frame_bytes = 4 * ch;
            for frame in data_bytes.chunks_exact(frame_bytes) {
                let mut sum = 0.0f32;
                for c in 0..ch {
                    let v = f32::from_le_bytes(frame[c * 4..c * 4 + 4].try_into().unwrap());
                    sum += v;
                }
                samples.push(sum / ch as f32);
            }
        }
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "unsupported WAV encoding",
            ));
        }
    }
    Ok(samples)
}

fn energy_envelope_dhash(samples: &[f32]) -> u64 {
    const WINDOWS: usize = 65;
    let chunk_size = (samples.len() / WINDOWS).max(1);
    let mut energies = [0.0f64; WINDOWS];
    for (idx, energy) in energies.iter_mut().enumerate() {
        let start = idx * chunk_size;
        let end = ((idx + 1) * chunk_size).min(samples.len());
        if start >= end {
            break;
        }
        let sum_sq: f64 = samples[start..end]
            .iter()
            .map(|&s| f64::from(s) * f64::from(s))
            .sum();
        *energy = (sum_sq / (end - start) as f64).sqrt();
    }
    let mut hash = 0u64;
    for bit in 0..64 {
        if energies[bit] > energies[bit + 1] {
            hash |= 1u64 << bit;
        }
    }
    hash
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

fn cluster_fingerprints(
    fingerprints: Vec<MediaFingerprint>,
    kind: SimilarMediaKind,
    max_distance: u32,
) -> Vec<SimilarCluster> {
    let mut clusters = SimilarClusters::new(fingerprints.len());
    if max_distance <= 6 && fingerprints.len() > 256 {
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
                        if distance <= max_distance {
                            clusters.union(left, right, distance);
                        }
                    }
                }
            }
        }
    } else {
        for left in 0..fingerprints.len() {
            for right in left + 1..fingerprints.len() {
                if clusters.same(left, right) {
                    continue;
                }
                let distance = (fingerprints[left].hash ^ fingerprints[right].hash).count_ones();
                if distance <= max_distance {
                    clusters.union(left, right, distance);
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
            kind,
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
    let pct = similarity_pct(cluster.max_distance);
    let match_kind = match cluster.kind {
        SimilarMediaKind::Image => MatchKind::SimilarImage {
            similarity_pct: pct,
        },
        SimilarMediaKind::Video => MatchKind::SimilarVideo {
            similarity_pct: pct,
        },
        SimilarMediaKind::Audio => MatchKind::SimilarAudio {
            similarity_pct: pct,
        },
    };
    DuplicateGroupDetail {
        group_id,
        match_kind,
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
                dimensions: fingerprint.dimensions,
                kept: false,
            })
            .collect(),
        reclaimable_bytes: 0,
    }
}

pub fn is_extended_image_extension(name: &[u8]) -> bool {
    let Some(dot) = name.iter().rposition(|byte| *byte == b'.') else {
        return false;
    };
    let extension = &name[dot + 1..];
    extension.eq_ignore_ascii_case(b"heic")
        || extension.eq_ignore_ascii_case(b"heif")
        || extension.eq_ignore_ascii_case(b"tif")
        || extension.eq_ignore_ascii_case(b"tiff")
        || extension.eq_ignore_ascii_case(b"avif")
        || extension.eq_ignore_ascii_case(b"dng")
        || extension.eq_ignore_ascii_case(b"cr2")
        || extension.eq_ignore_ascii_case(b"cr3")
        || extension.eq_ignore_ascii_case(b"nef")
        || extension.eq_ignore_ascii_case(b"arw")
        || extension.eq_ignore_ascii_case(b"orf")
        || extension.eq_ignore_ascii_case(b"rw2")
        || extension.eq_ignore_ascii_case(b"raf")
}

pub fn is_similar_extension(name: &[u8]) -> bool {
    let Some(dot) = name.iter().rposition(|byte| *byte == b'.') else {
        return false;
    };
    let extension = &name[dot + 1..];
    extension.eq_ignore_ascii_case(b"jpg")
        || extension.eq_ignore_ascii_case(b"jpeg")
        || extension.eq_ignore_ascii_case(b"png")
        || extension.eq_ignore_ascii_case(b"webp")
        || is_extended_image_extension(name)
}

fn is_video_extension(name: &[u8]) -> bool {
    let Some(dot) = name.iter().rposition(|byte| *byte == b'.') else {
        return false;
    };
    let extension = &name[dot + 1..];
    extension.eq_ignore_ascii_case(b"mp4")
        || extension.eq_ignore_ascii_case(b"mov")
        || extension.eq_ignore_ascii_case(b"mkv")
        || extension.eq_ignore_ascii_case(b"m4v")
        || extension.eq_ignore_ascii_case(b"avi")
        || extension.eq_ignore_ascii_case(b"webm")
}

fn is_audio_extension(name: &[u8]) -> bool {
    let Some(dot) = name.iter().rposition(|byte| *byte == b'.') else {
        return false;
    };
    let extension = &name[dot + 1..];
    extension.eq_ignore_ascii_case(b"wav")
        || extension.eq_ignore_ascii_case(b"mp3")
        || extension.eq_ignore_ascii_case(b"m4a")
        || extension.eq_ignore_ascii_case(b"aac")
        || extension.eq_ignore_ascii_case(b"flac")
        || extension.eq_ignore_ascii_case(b"ogg")
        || extension.eq_ignore_ascii_case(b"opus")
        || extension.eq_ignore_ascii_case(b"aiff")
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
    std::fs::metadata(path).is_err() && std::fs::symlink_metadata(path).is_ok()
}

fn broken_symlink_ids(tree: &Tree) -> HashSet<NodeId> {
    let links: Vec<(NodeId, PathBuf)> = tree
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| {
            let id = index as NodeId;
            (node.kind == EntryKind::Symlink
                && !node.dead
                && id != tree.root_id
                && !tree.is_root(id)
                && !node_path_is_protected(tree, id))
            .then(|| (id, tree.path(id)))
        })
        .collect();
    let next = AtomicUsize::new(0);
    let broken = Mutex::new(HashSet::new());
    std::thread::scope(|scope| {
        for _ in 0..similar_workers().min(links.len()) {
            scope.spawn(|| {
                let mut found = Vec::new();
                while let Some((id, path)) = links.get(next.fetch_add(1, AtomicOrdering::Relaxed)) {
                    if is_broken_symlink(path) {
                        found.push(*id);
                    }
                }
                if let Ok(mut guard) = broken.lock() {
                    guard.extend(found);
                }
            });
        }
    });
    broken.into_inner().unwrap_or_default()
}

/// Empty directories and dangling symlinks that are safe to surface. Package
/// and repository internals are never candidates, and neither is a folder the
/// scan could not list in full. A scan that did not run to completion leaves
/// folders unlisted, so its tree cannot tell an empty folder from one it never
/// read: only a complete scan reports empty folders.
pub fn structural_clutter(tree: &Tree, status: ScanStatus) -> StructuralClutter {
    let mut empty_dirs = Vec::new();
    let mut broken_symlinks = Vec::new();
    let mut bytes = 0u64;
    let mut truncated = false;
    let broken = broken_symlink_ids(tree);
    for id in (0..tree.nodes.len() as NodeId).rev() {
        let node = &tree.nodes[id as usize];
        if node.dead || id == tree.root_id || tree.is_root(id) {
            continue;
        }
        match node.kind {
            EntryKind::Directory => {
                if status != ScanStatus::Complete
                    || tree.child_count(id) != 0
                    || node.flags & (FLAG_DENIED | FLAG_PARTIAL | FLAG_EXCLUDED) != 0
                    || node_path_is_protected(tree, id)
                {
                    continue;
                }
            }
            EntryKind::Symlink => {
                if !broken.contains(&id) {
                    continue;
                }
            }
            _ => continue,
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

    #[test]
    fn sample_reads_stay_within_the_byte_budget() {
        let root = temp_root("dup-budget");
        fs::create_dir_all(&root).unwrap();
        let size = HEAD_SAMPLE_BYTES * 3;
        let candidates: Vec<DuplicateCandidate> = (0..40)
            .map(|index| {
                let path = root.join(format!("copy-{index}.bin"));
                fs::write(&path, vec![9u8; size]).unwrap();
                DuplicateCandidate {
                    node_id: index,
                    name: format!("copy-{index}.bin"),
                    path,
                    size: size as u64,
                    allocated: size as u64,
                    mtime: 0,
                }
            })
            .collect();
        let options = DuplicateOptions {
            min_bytes: 1,
            max_bytes: 10 * 2 * HEAD_SAMPLE_BYTES as u64,
            ..DuplicateOptions::default()
        };
        let pass = exact_groups(candidates, &options, None, options.max_items, &|_| {});
        assert!(pass.truncated);
        assert!(pass.hashed_bytes <= options.max_bytes);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn exact_progress_counts_every_candidate_once() {
        let root = temp_root("dup-progress");
        fs::create_dir_all(&root).unwrap();
        let candidates: Vec<DuplicateCandidate> = (0..6u32)
            .map(|index| {
                let size = 4096 * (1 + index as usize % 3);
                let path = root.join(format!("file-{index}.bin"));
                fs::write(&path, vec![index as u8 % 3; size]).unwrap();
                DuplicateCandidate {
                    node_id: index,
                    name: format!("file-{index}.bin"),
                    path,
                    size: size as u64,
                    allocated: size as u64,
                    mtime: 0,
                }
            })
            .collect();
        let options = DuplicateOptions {
            min_bytes: 1,
            ..DuplicateOptions::default()
        };
        let reports = std::cell::RefCell::new(Vec::new());
        let pass = exact_groups(candidates, &options, None, options.max_items, &|event| {
            reports.borrow_mut().push(event)
        });
        assert_eq!(pass.groups.len(), 3);
        let reports = reports.into_inner();
        assert!(
            reports
                .iter()
                .all(|event| event.phase == DuplicatePhase::Exact)
        );
        assert!(reports.windows(2).all(|pair| pair[0].done <= pair[1].done));
        let last = reports.last().unwrap();
        assert_eq!((last.done, last.total), (6, 6));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn exact_search_finds_every_pair_across_hash_windows() {
        let root = temp_root("dup-windows");
        fs::create_dir_all(&root).unwrap();
        let mut candidates = Vec::new();
        let mut node = 0u32;
        let mut add = |name: String, bytes: Vec<u8>| {
            let path = root.join(&name);
            fs::write(&path, &bytes).unwrap();
            candidates.push(DuplicateCandidate {
                node_id: node,
                name,
                path,
                size: bytes.len() as u64,
                allocated: bytes.len() as u64,
                mtime: 0,
            });
            node += 1;
        };
        let pairs = HASH_WINDOW_FILES;
        for index in 0..pairs {
            let size = if index % 2 == 0 {
                100 + index
            } else {
                HEAD_SAMPLE_BYTES * 3 + index
            };
            let bytes = vec![(index % 251) as u8; size];
            add(format!("pair-{index}-a"), bytes.clone());
            add(format!("pair-{index}-b"), bytes);
        }
        let decoy = HEAD_SAMPLE_BYTES * 5;
        let mut left = vec![1u8; decoy];
        let mut right = left.clone();
        left[decoy / 2] = 7;
        right[decoy / 2] = 8;
        add("decoy-a".to_owned(), left);
        add("decoy-b".to_owned(), right);

        let options = DuplicateOptions {
            min_bytes: 1,
            max_files: 10_000,
            max_items: 10_000,
            ..DuplicateOptions::default()
        };
        let pass = exact_groups(candidates, &options, None, options.max_items, &|_| {});

        assert_eq!(pass.groups.len(), pairs);
        assert!(!pass.truncated);
        assert!(pass.groups.iter().all(|group| group.len() == 2));
        assert!(
            pass.groups
                .iter()
                .all(|group| !group[0].name.starts_with("decoy"))
        );
        let _ = fs::remove_dir_all(root);
    }

    fn temp_root(label: &str) -> PathBuf {
        // The Windows temp dir sits under AppData, which the protected-path
        // rules skip, so fixtures there would never be grouped.
        let base = if cfg!(windows) {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .ancestors()
                .nth(2)
                .unwrap()
                .join("target")
                .join("dustbunny-test-tmp")
        } else {
            std::env::temp_dir()
        };
        base.join(format!(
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
    fn pruning_drops_removed_members_and_reelects_a_lost_keeper() {
        let with_id = |id: NodeId, path: &str, mtime: i64| DuplicateMember {
            node_id: id,
            ..member(path, mtime, 100, None)
        };
        let mut groups = vec![
            group(vec![with_id(1, "/a/old", 1), with_id(2, "/a/new", 2)]),
            group(vec![
                with_id(3, "/b/old", 1),
                with_id(4, "/b/mid", 2),
                with_id(5, "/b/new", 3),
            ]),
            group(vec![with_id(6, "/c/old", 1), with_id(7, "/c/new", 2)]),
        ];
        apply_keep_rule(&mut groups, DuplicateKeepRule::Oldest, None);
        let mut result = DuplicateScanResult {
            scan_id: "scan".to_owned(),
            reclaimed_bytes: groups.iter().map(|group| group.reclaimable_bytes).sum(),
            groups,
            hashed_files: 7,
            truncated: false,
            similar: SimilarScanSummary {
                enabled: false,
                truncated: false,
                canceled: false,
                scanned_images: 0,
                scanned_videos: 0,
                scanned_audios: 0,
                duration_ms: 0,
            },
            duration_ms: 0,
        };
        assert_eq!(result.reclaimed_bytes, 400);

        let gone = [2, 3];
        let changed = prune_removed_members(
            &mut result,
            |id| gone.contains(&id),
            DuplicateKeepRule::Oldest,
        );

        assert!(changed);
        assert_eq!(result.groups.len(), 2, "group a has one copy left");
        assert_eq!(kept_path(&result.groups[0]), "/b/mid");
        assert_eq!(result.groups[0].reclaimable_bytes, 100);
        assert_eq!(result.groups[1].reclaimable_bytes, 100);
        assert_eq!(result.reclaimed_bytes, 200);
        assert!(!prune_removed_members(
            &mut result,
            |_| false,
            DuplicateKeepRule::Oldest
        ));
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

        let clutter = structural_clutter(&tree, ScanStatus::Complete);
        assert_eq!(clutter.empty_dirs, vec![empty]);
        assert!(clutter.broken_symlinks.is_empty());
        assert!(!clutter.truncated);
    }

    #[test]
    fn structural_clutter_skips_folders_the_scan_could_not_list() {
        let root = temp_root("clutter-unlisted");
        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 0);
        let pictures = insert(&mut tree, scan_root, "Pictures", EntryKind::Directory, 0, 0);
        let denied = insert(
            &mut tree,
            pictures,
            "Photos Library.photoslibrary",
            EntryKind::Directory,
            0,
            0,
        );
        tree.set_denied(denied);
        let partial = insert(&mut tree, pictures, "Partial", EntryKind::Directory, 0, 0);
        tree.mark_flag(partial, FLAG_PARTIAL);
        let withheld = insert(
            &mut tree,
            pictures,
            "Only hidden",
            EntryKind::Directory,
            0,
            0,
        );
        tree.mark_flag(withheld, FLAG_EXCLUDED);
        let empty = insert(&mut tree, pictures, "Empty", EntryKind::Directory, 0, 0);

        let clutter = structural_clutter(&tree, ScanStatus::Complete);
        assert_eq!(clutter.empty_dirs, vec![empty]);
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

        let clutter = structural_clutter(&tree, ScanStatus::Complete);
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

    #[test]
    fn zero_loss_deduplication_replaces_identical_copies_and_rejects_modified_files() {
        let root = temp_root("zero-loss-dedup");
        let data_dir = temp_root("zero-loss-data");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&data_dir).unwrap();

        let kept = root.join("kept.bin");
        let dup = root.join("dup.bin");
        let modified = root.join("modified.bin");
        fs::write(&kept, vec![0x5Au8; 16_384]).unwrap();
        fs::write(&dup, vec![0x5Au8; 16_384]).unwrap();
        fs::write(&modified, vec![0x42u8; 16_384]).unwrap();

        let result = deduplicate_group_zero_loss(
            &kept,
            &[dup.clone(), modified.clone()],
            DeduplicateMode::Auto,
            std::slice::from_ref(&root),
            &data_dir,
            &[],
        )
        .unwrap();

        assert_eq!(result.replaced, 1);
        assert_eq!(result.failed, 1);
        assert!(result.bytes_reclaimed > 0);
        assert_eq!(fs::read(&dup).unwrap(), fs::read(&kept).unwrap());
        assert_eq!(fs::read(&modified).unwrap(), vec![0x42u8; 16_384]);

        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(data_dir);
    }

    #[test]
    fn phash_and_extended_image_extensions_and_similar_wav_audio_work() {
        assert!(is_similar_extension(b"IMG_001.HEIC"));
        assert!(is_similar_extension(b"photo.heif"));
        assert!(is_similar_extension(b"scan.tiff"));
        assert!(is_similar_extension(b"shot.avif"));
        assert!(is_similar_extension(b"raw.DNG"));
        assert!(is_similar_extension(b"canon.CR3"));
        assert!(!is_similar_extension(b"notes.txt"));

        let root = temp_root("phash-and-wav");
        fs::create_dir_all(&root).unwrap();
        let photo = image::RgbImage::from_fn(400, 300, |x, y| {
            let fx = x as f64 / 400.0;
            let fy = y as f64 / 300.0;
            let mut v = 40.0 + 110.0 * fx * (1.0 - fy);
            if x > 60 && x < 190 && y > 40 && y < 210 {
                v += 95.0;
            }
            let dx = x as f64 - 290.0;
            let dy = y as f64 - 190.0;
            if dx * dx + dy * dy < 55.0 * 55.0 {
                v = 240.0;
            }
            if y > 240 && x < 240 {
                v = 20.0;
            }
            let b = v.clamp(0.0, 255.0) as u8;
            image::Rgb([b, b, b])
        });
        photo.save(root.join("p1.png")).unwrap();
        let resized =
            image::imageops::resize(&photo, 240, 180, image::imageops::FilterType::Triangle);
        resized.save(root.join("p2.jpg")).unwrap();
        let other = image::RgbImage::from_fn(400, 300, |x, y| {
            let mut v = 220.0 - 180.0 * (y as f64 / 300.0);
            if x > 220 && y < 130 {
                v = 15.0;
            }
            if ((x / 45) + (y / 45)) % 2 == 0 {
                v = (v * 0.6).clamp(0.0, 255.0);
            }
            let b = v.clamp(0.0, 255.0) as u8;
            image::Rgb([b, b, b])
        });
        other.save(root.join("p3.png")).unwrap();
        let (h1, _) = phash(&root.join("p1.png")).unwrap();
        let (h2, _) = phash(&root.join("p2.jpg")).unwrap();
        let (h3, _) = phash(&root.join("p3.png")).unwrap();
        assert!((h1 ^ h2).count_ones() <= 4);
        assert!((h1 ^ h3).count_ones() > 10);

        fn write_wav(path: &Path, amp_scale: f32) {
            let num_samples = 24_000usize;
            let data_size = (num_samples * 2) as u32;
            let mut bytes = Vec::with_capacity(44 + data_size as usize);
            bytes.extend_from_slice(b"RIFF");
            bytes.extend_from_slice(&(36 + data_size).to_le_bytes());
            bytes.extend_from_slice(b"WAVE");
            bytes.extend_from_slice(b"fmt ");
            bytes.extend_from_slice(&16u32.to_le_bytes());
            bytes.extend_from_slice(&1u16.to_le_bytes());
            bytes.extend_from_slice(&1u16.to_le_bytes());
            bytes.extend_from_slice(&8000u32.to_le_bytes());
            bytes.extend_from_slice(&16000u32.to_le_bytes());
            bytes.extend_from_slice(&2u16.to_le_bytes());
            bytes.extend_from_slice(&16u16.to_le_bytes());
            bytes.extend_from_slice(b"data");
            bytes.extend_from_slice(&data_size.to_le_bytes());
            for i in 0..num_samples {
                let t = i as f32 / 8000.0;
                let envelope = 0.2 + 0.8 * ((t * 4.5).sin().abs());
                let sample =
                    (envelope * (t * 440.0 * std::f32::consts::TAU).sin() * amp_scale * 30000.0)
                        as i16;
                bytes.extend_from_slice(&sample.to_le_bytes());
            }
            fs::write(path, bytes).unwrap();
        }

        let wav_a = root.join("track_a.wav");
        let wav_b = root.join("track_b.wav");
        write_wav(&wav_a, 1.0);
        write_wav(&wav_b, 0.82);

        let mut tree = Tree::new();
        let scan_root = tree.add_scan_root(&root, 0, 0, 1_700_000_000);
        insert_file(
            &mut tree,
            scan_root,
            "track_a.wav",
            fs::metadata(&wav_a).unwrap().len(),
            1_700_000_000,
        );
        insert_file(
            &mut tree,
            scan_root,
            "track_b.wav",
            fs::metadata(&wav_b).unwrap().len(),
            1_700_000_000,
        );

        let cancel = AtomicBool::new(false);
        let candidates = collect_candidates(&tree, &DuplicateOptions::default());
        let result = scan_groups_with_options(
            "scan",
            candidates,
            &DuplicateOptions::default(),
            true,
            SimilarMediaOptions {
                threshold_pct: 90,
                algorithm: PerceptualHashAlgorithm::PHash,
                include_video: false,
                include_audio: true,
            },
            DuplicateKeepRule::Oldest,
            None,
            &cancel,
            &|_| {},
        );
        assert_eq!(result.similar.scanned_audios, 2);
        assert!(
            result
                .groups
                .iter()
                .any(|g| matches!(g.match_kind, MatchKind::SimilarAudio { .. }))
        );
        let _ = fs::remove_dir_all(root);
    }
}
