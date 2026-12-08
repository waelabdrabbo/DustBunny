//! Metadata search over a scan tree.
//!
//! The query language supports fuzzy name terms, quoted phrases, `ext:`,
//! `type:`, `size:`, `mtime:`, `path:`, `in:`, exact case, and negations.
//! File contents are not searched; this module is deterministic and
//! in-memory.

use crate::platform::EntryKind;
use crate::tree::{NodeId, Tree, query_mask};
use globset::{Glob, GlobMatcher};
use serde::{Deserialize, Serialize};
use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchHit {
    pub node_id: NodeId,
    pub parent_id: NodeId,
    pub name: String,
    pub path: String,
    pub kind: String,
    pub size: u64,
    pub allocated: u64,
    pub mtime: i64,
    pub is_dir: bool,
    pub score: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SearchResponse {
    pub query: String,
    pub hits: Vec<SearchHit>,
    pub total_matched: usize,
    pub took_ms: u64,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default)]
struct Term {
    text: String,
    lower: String,
    exact_case: bool,
    path_only: bool,
}

impl Term {
    fn new(text: String, exact_case: bool, path_only: bool) -> Self {
        let lower = text.to_lowercase();
        Self {
            text,
            lower,
            exact_case,
            path_only,
        }
    }
}

#[derive(Clone, Debug)]
enum NegatedFilter {
    Extension(Vec<String>),
    Type(Vec<String>),
    Size(Option<u64>, Option<u64>),
    Mtime(Option<u64>, Option<u64>),
    Path(GlobMatcher),
    In(String),
}

/// A negated filter with the query's "now" already applied.
#[derive(Clone, Debug)]
enum NegatedCheck {
    Extension(Vec<String>),
    Type(Vec<String>),
    Size(Option<u64>, Option<u64>),
    Mtime(Option<i64>, Option<i64>),
    Path(GlobMatcher),
    In(String),
}

#[derive(Clone, Debug, Default)]
struct Filters {
    extensions: Vec<String>,
    types: Vec<String>,
    min_size: Option<u64>,
    max_size: Option<u64>,
    modified_within_days: Option<u64>,
    modified_before_days: Option<u64>,
    path_glob: Option<GlobMatcher>,
    in_path: Option<String>,
    negative_terms: Vec<Term>,
    negated: Vec<NegatedFilter>,
    terms: Vec<Term>,
    case_sensitive: bool,
}

impl Filters {
    fn parse(query: &str) -> Self {
        let mut filters = Filters::default();
        for token in tokenize(query) {
            let mut negative = false;
            let mut body = token.as_str();
            if let Some(rest) = body.strip_prefix('!') {
                negative = true;
                body = rest;
            }
            if let Some(rest) = body.strip_prefix("case:") {
                filters.case_sensitive = rest == "exact";
                continue;
            }
            if let Some(value) = body.strip_prefix("ext:") {
                let extensions: Vec<String> = value
                    .split(',')
                    .map(|value| value.trim().trim_start_matches('.').to_ascii_lowercase())
                    .filter(|value| !value.is_empty())
                    .collect();
                if negative {
                    filters.negated.push(NegatedFilter::Extension(extensions));
                } else {
                    filters.extensions.extend(extensions);
                }
            } else if let Some(value) = body.strip_prefix("type:") {
                let types: Vec<String> = value
                    .split(',')
                    .map(|value| value.trim().to_ascii_lowercase())
                    .filter(|value| !value.is_empty())
                    .collect();
                if negative {
                    filters.negated.push(NegatedFilter::Type(types));
                } else {
                    filters.types.extend(types);
                }
            } else if let Some(value) = body.strip_prefix("size:") {
                let (min, max) = parse_size_filter(value);
                if negative {
                    filters.negated.push(NegatedFilter::Size(min, max));
                } else {
                    filters.min_size = min;
                    filters.max_size = max;
                }
            } else if let Some(value) = body.strip_prefix("mtime:") {
                let (within, before) = parse_mtime_filter(value);
                if negative {
                    filters.negated.push(NegatedFilter::Mtime(within, before));
                } else {
                    filters.modified_within_days = within;
                    filters.modified_before_days = before;
                }
            } else if let Some(value) = body.strip_prefix("path:") {
                if let Ok(glob) = Glob::new(value) {
                    if negative {
                        filters
                            .negated
                            .push(NegatedFilter::Path(glob.compile_matcher()));
                    } else {
                        filters.path_glob = Some(glob.compile_matcher());
                    }
                }
            } else if let Some(value) = body.strip_prefix("in:") {
                let dir = value.trim_end_matches('/').to_owned();
                if negative {
                    filters.negated.push(NegatedFilter::In(dir));
                } else {
                    filters.in_path = Some(dir);
                }
            } else if let Some(value) = body.strip_prefix("name:") {
                let term = Term::new(value.to_owned(), false, false);
                if negative {
                    filters.negative_terms.push(term);
                } else {
                    filters.terms.push(term);
                }
            } else {
                let exact_case = body.starts_with('\'');
                let text = body.trim_start_matches('\'').to_owned();
                let term = Term::new(text, exact_case, false);
                if negative {
                    filters.negative_terms.push(term);
                } else {
                    filters.terms.push(term);
                }
            }
        }
        filters
    }

    fn type_matches(&self, kind: EntryKind, extension: &str) -> bool {
        if self.types.is_empty() {
            return true;
        }
        self.types
            .iter()
            .any(|wanted| type_matches_one(wanted, kind, extension))
    }

    /// Resolve each negated filter against the query's reference time.
    fn negated_checks(&self, now: i64) -> Vec<NegatedCheck> {
        self.negated
            .iter()
            .map(|filter| match filter {
                NegatedFilter::Extension(values) => NegatedCheck::Extension(values.clone()),
                NegatedFilter::Type(values) => NegatedCheck::Type(values.clone()),
                NegatedFilter::Size(min, max) => NegatedCheck::Size(*min, *max),
                NegatedFilter::Mtime(within, before) => {
                    let (min, max) = mtime_bounds_at(now, *within, *before);
                    NegatedCheck::Mtime(min, max)
                }
                NegatedFilter::Path(glob) => NegatedCheck::Path(glob.clone()),
                NegatedFilter::In(dir) => NegatedCheck::In(dir.clone()),
            })
            .collect()
    }

    fn size_matches(&self, size: u64) -> bool {
        self.min_size.is_none_or(|min| size >= min) && self.max_size.is_none_or(|max| size <= max)
    }

    fn mtime_bounds(&self) -> (Option<i64>, Option<i64>) {
        if self.modified_within_days.is_none() && self.modified_before_days.is_none() {
            return (None, None);
        }
        mtime_bounds_at(
            now_secs(),
            self.modified_within_days,
            self.modified_before_days,
        )
    }

    fn pure_kind_mask(&self) -> Option<u8> {
        if self.types.is_empty() {
            return None;
        }
        let mut mask = 0u8;
        for wanted in &self.types {
            match wanted.as_str() {
                "file" => mask |= 1 << 0,
                "dir" | "folder" => mask |= 1 << 1,
                "symlink" => mask |= 1 << 2,
                _ => return None,
            }
        }
        Some(mask)
    }
}

fn type_matches_one(wanted: &str, kind: EntryKind, extension: &str) -> bool {
    let classified = crate::filetypes::classify_extension(extension);
    match wanted {
        "file" => kind == EntryKind::File,
        "dir" | "folder" => kind == EntryKind::Directory,
        "symlink" => kind == EntryKind::Symlink,
        "image" => classified == crate::filetypes::FileType::Image,
        "video" => classified == crate::filetypes::FileType::Video,
        "audio" => classified == crate::filetypes::FileType::Audio,
        "document" | "doc" => classified == crate::filetypes::FileType::Document,
        "archive" => classified == crate::filetypes::FileType::Archive,
        "code" => classified == crate::filetypes::FileType::Code,
        "binary" => classified == crate::filetypes::FileType::Binary,
        "other" => classified == crate::filetypes::FileType::Other,
        "text" => extension_in(
            extension,
            &[
                "txt", "md", "log", "csv", "json", "toml", "yaml", "yml", "html", "css",
            ],
        ),
        _ => false,
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn mtime_bounds_at(
    now: i64,
    within_days: Option<u64>,
    before_days: Option<u64>,
) -> (Option<i64>, Option<i64>) {
    let now = now as i128;
    let min_mtime = within_days.map(|days| {
        let span = (days as i128).saturating_mul(86_400).saturating_add(86_399);
        now.saturating_sub(span)
            .clamp(i64::MIN as i128, i64::MAX as i128) as i64
    });
    let max_mtime = before_days.and_then(|days| {
        if days == 0 {
            None
        } else {
            let span = (days as i128).saturating_mul(86_400);
            Some(
                now.saturating_sub(span)
                    .clamp(i64::MIN as i128, i64::MAX as i128) as i64,
            )
        }
    });
    (min_mtime, max_mtime)
}

fn kind_bit(kind: EntryKind) -> u8 {
    match kind {
        EntryKind::File => 1 << 0,
        EntryKind::Directory => 1 << 1,
        EntryKind::Symlink => 1 << 2,
        EntryKind::Other => 0,
    }
}

fn scoped_subtree_root(tree: &Tree, in_path: &str, posix_paths: bool) -> Option<NodeId> {
    if in_path.is_empty() {
        return None;
    }
    let dir_id = tree.find_by_path(std::path::Path::new(in_path))?;
    if tree.nodes[dir_id as usize].kind != EntryKind::Directory {
        return None;
    }
    if tree.display_path_for(dir_id, posix_paths) != in_path {
        return None;
    }
    let parent = tree.nodes[dir_id as usize].parent;
    let target_name = tree.name_bytes(dir_id);
    if parent != crate::tree::NO_NODE && !tree.is_root(dir_id) {
        for &sibling in tree.children(parent) {
            if sibling != dir_id
                && !tree.nodes[sibling as usize].dead
                && tree.name_bytes(sibling).starts_with(target_name)
            {
                return None;
            }
        }
    }
    Some(dir_id)
}

/// Search a scan tree. Returns at most `limit` hits; the fastest path is used
/// for typical fuzzy name searches.
pub fn search_tree(tree: &Tree, query: &str, limit: usize) -> SearchResponse {
    search_tree_with(tree, query, limit, false)
}

/// `posix_paths` renders a remote source with `/` on every platform.
pub fn search_tree_with(
    tree: &Tree,
    query: &str,
    limit: usize,
    posix_paths: bool,
) -> SearchResponse {
    search_tree_until(tree, query, limit, posix_paths, &|| false)
        .expect("a search that is never superseded finishes")
}

/// How many nodes a search visits between checks for a newer search.
const SUPERSEDE_CHECK_INTERVAL: usize = 1 << 16;

/// Like `search_tree_with`, but gives up and returns `None` once `superseded`
/// answers true, so a search the user has already typed past stops reading
/// the tree (and releases its lock) early.
pub fn search_tree_until(
    tree: &Tree,
    query: &str,
    limit: usize,
    posix_paths: bool,
    superseded: &dyn Fn() -> bool,
) -> Option<SearchResponse> {
    let started = std::time::Instant::now();
    let filters = Filters::parse(query);
    if filters.terms.is_empty()
        && filters.extensions.is_empty()
        && filters.types.is_empty()
        && filters.min_size.is_none()
        && filters.max_size.is_none()
        && filters.modified_within_days.is_none()
        && filters.modified_before_days.is_none()
        && filters.path_glob.is_none()
        && filters.in_path.is_none()
        && filters.negative_terms.is_empty()
        && filters.negated.is_empty()
    {
        return Some(SearchResponse {
            query: query.to_owned(),
            hits: Vec::new(),
            total_matched: 0,
            took_ms: started.elapsed().as_millis() as u64,
            truncated: false,
        });
    }

    let mask = filters
        .terms
        .iter()
        .filter(|term| !term.text.is_empty())
        .filter_map(|term| query_mask(&term.text))
        .try_fold(0u64, |acc, next| Some(acc | next));
    let (min_mtime, max_mtime) = filters.mtime_bounds();
    let negated = filters.negated_checks(now_secs());
    let negated_needs_path = negated
        .iter()
        .any(|check| matches!(check, NegatedCheck::Path(_) | NegatedCheck::In(_)));
    let negated_needs_extension = negated
        .iter()
        .any(|check| matches!(check, NegatedCheck::Extension(_) | NegatedCheck::Type(_)));
    let pure_kind_mask = filters.pure_kind_mask();
    let scoped_root = filters
        .in_path
        .as_deref()
        .and_then(|in_path| scoped_subtree_root(tree, in_path, posix_paths));
    let needs_in_path_check = filters.in_path.is_some() && scoped_root.is_none();
    let needs_path = filters.path_glob.is_some()
        || negated_needs_path
        || needs_in_path_check
        || filters.terms.iter().any(|term| term.path_only)
        || filters.negative_terms.iter().any(|term| term.path_only);
    let wants_extension =
        (pure_kind_mask.is_none() && !filters.types.is_empty()) || !filters.extensions.is_empty();
    let mut ranked: BinaryHeap<Reverse<Ranked<'_>>> =
        BinaryHeap::with_capacity(limit.saturating_add(1));
    let mut total_matched = 0usize;
    let mut lower = String::new();

    let mut visit = |id: NodeId| {
        let node = &tree.nodes[id as usize];
        if node.dead || id == tree.root_id {
            return;
        }
        if let Some(mask) = mask
            && mask != 0
            && (node.mask & mask) != mask
        {
            return;
        }
        if !filters.size_matches(node.size) {
            return;
        }
        if let Some(min) = min_mtime
            && node.mtime < min
        {
            return;
        }
        if let Some(max) = max_mtime
            && node.mtime > max
        {
            return;
        }
        if let Some(allowed) = pure_kind_mask
            && (kind_bit(node.kind) & allowed) == 0
        {
            return;
        }
        let inside_negated_range = negated.iter().any(|check| match check {
            NegatedCheck::Size(min, max) => {
                min.is_none_or(|bound| node.size >= bound)
                    && max.is_none_or(|bound| node.size <= bound)
            }
            NegatedCheck::Mtime(min, max) => {
                min.is_none_or(|bound| node.mtime >= bound)
                    && max.is_none_or(|bound| node.mtime <= bound)
            }
            _ => false,
        });
        if inside_negated_range {
            return;
        }
        let lossy;
        let name = match std::str::from_utf8(tree.name_bytes(id)) {
            Ok(name) => name,
            Err(_) => {
                lossy = String::from_utf8_lossy(tree.name_bytes(id));
                lossy.as_ref()
            }
        };
        if wants_extension || negated_needs_extension {
            let extension = extension_of(name);
            let negated_kind = negated.iter().any(|check| match check {
                NegatedCheck::Extension(wanted) => wanted
                    .iter()
                    .any(|value| value.eq_ignore_ascii_case(extension)),
                NegatedCheck::Type(wanted) => wanted
                    .iter()
                    .any(|value| type_matches_one(value, node.kind, extension)),
                _ => false,
            });
            if negated_kind {
                return;
            }
            if pure_kind_mask.is_none() && !filters.type_matches(node.kind, extension) {
                return;
            }
            if !filters.extensions.is_empty()
                && !filters
                    .extensions
                    .iter()
                    .any(|wanted| wanted.eq_ignore_ascii_case(extension))
            {
                return;
            }
        }
        let mut score = 0i32;
        let mut has_path_terms = false;
        for term in &filters.terms {
            if term.text.is_empty() {
                continue;
            }
            if term.path_only {
                has_path_terms = true;
                continue;
            }
            let Some(value) = score_term(name, term, filters.case_sensitive, &mut lower) else {
                return;
            };
            score += value;
        }
        let mut has_path_negatives = false;
        for term in &filters.negative_terms {
            if term.path_only {
                has_path_negatives = true;
                continue;
            }
            if score_term(name, term, filters.case_sensitive, &mut lower).is_some() {
                return;
            }
        }
        if needs_path {
            let path = tree.display_path_for(id, posix_paths);
            if let Some(path_glob) = &filters.path_glob
                && !path_glob.is_match(&path)
            {
                return;
            }
            if needs_in_path_check
                && let Some(in_path) = &filters.in_path
                && !path.starts_with(in_path)
            {
                return;
            }
            let negated_path = negated.iter().any(|check| match check {
                NegatedCheck::Path(glob) => glob.is_match(&path),
                NegatedCheck::In(dir) => path.starts_with(dir),
                _ => false,
            });
            if negated_path {
                return;
            }
            if has_path_terms {
                for term in &filters.terms {
                    if term.text.is_empty() || !term.path_only {
                        continue;
                    }
                    let Some(value) =
                        score_term(path.as_str(), term, filters.case_sensitive, &mut lower)
                    else {
                        return;
                    };
                    score += value;
                }
            }
            if has_path_negatives {
                for term in &filters.negative_terms {
                    if !term.path_only {
                        continue;
                    }
                    if score_term(path.as_str(), term, filters.case_sensitive, &mut lower).is_some()
                    {
                        return;
                    }
                }
            }
        }
        if filters.terms.is_empty() {
            score += 10;
        }
        total_matched += 1;
        if limit == 0 {
            return;
        }
        let candidate = Ranked {
            tree,
            node_id: id,
            score,
            allocated: node.allocated,
        };
        if ranked.len() < limit {
            ranked.push(Reverse(candidate));
        } else if let Some(Reverse(worst)) = ranked.peek()
            && candidate > *worst
        {
            ranked.pop();
            ranked.push(Reverse(candidate));
        }
    };

    let mut visited = 0usize;
    if let Some(root) = scoped_root {
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            visited += 1;
            if visited.is_multiple_of(SUPERSEDE_CHECK_INTERVAL) && superseded() {
                return None;
            }
            let node = &tree.nodes[id as usize];
            if node.dead {
                continue;
            }
            visit(id);
            if node.kind == EntryKind::Directory {
                stack.extend_from_slice(tree.children(id));
            }
        }
    } else {
        for index in 0..tree.nodes.len() {
            if (index + 1).is_multiple_of(SUPERSEDE_CHECK_INTERVAL) && superseded() {
                return None;
            }
            visit(index as NodeId);
        }
    }

    let mut hits: Vec<SearchHit> = ranked
        .into_iter()
        .map(|Reverse(ranked)| {
            let node = &tree.nodes[ranked.node_id as usize];
            SearchHit {
                node_id: ranked.node_id,
                parent_id: node.parent,
                name: tree.name(ranked.node_id),
                path: tree.display_path_for(ranked.node_id, posix_paths),
                kind: kind_label(node.kind).to_owned(),
                size: node.size,
                allocated: node.allocated,
                mtime: node.mtime,
                is_dir: node.kind == EntryKind::Directory,
                score: ranked.score,
            }
        })
        .collect();
    hits.sort_unstable_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.allocated.cmp(&a.allocated))
            .then_with(|| a.name.cmp(&b.name))
    });
    let truncated = total_matched > limit;
    Some(SearchResponse {
        query: query.to_owned(),
        hits,
        total_matched,
        took_ms: started.elapsed().as_millis() as u64,
        truncated,
    })
}

/// A candidate held in the bounded top-K heap. Greater is better, so a
/// `BinaryHeap<Reverse<Ranked>>` keeps the worst survivor at its top.
struct Ranked<'a> {
    tree: &'a Tree,
    node_id: NodeId,
    score: i32,
    allocated: u64,
}

impl Ord for Ranked<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.score
            .cmp(&other.score)
            .then_with(|| self.allocated.cmp(&other.allocated))
            .then_with(|| compare_names(self.tree, other.node_id, self.node_id))
    }
}

impl PartialOrd for Ranked<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Ranked<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Ranked<'_> {}

fn compare_names(tree: &Tree, a: NodeId, b: NodeId) -> Ordering {
    let left = tree.name_bytes(a);
    let right = tree.name_bytes(b);
    if left.is_ascii() && right.is_ascii() {
        return left.cmp(right);
    }
    match (std::str::from_utf8(left), std::str::from_utf8(right)) {
        (Ok(left), Ok(right)) => left.cmp(right),
        _ => tree.name(a).cmp(&tree.name(b)),
    }
}

fn tokenize(query: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for ch in query.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '"' => {
                if quoted {
                    quoted = false;
                    if !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                    }
                } else {
                    quoted = true;
                }
            }
            ch if ch.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn parse_size_filter(value: &str) -> (Option<u64>, Option<u64>) {
    let value = value.trim().to_ascii_lowercase();
    if let Some((min, max)) = value.split_once("..") {
        return (parse_size(min), parse_size(max));
    }
    if let Some(rest) = value.strip_prefix(">=") {
        return (parse_size(rest), None);
    }
    if let Some(rest) = value.strip_prefix('>') {
        return (parse_size(rest), None);
    }
    if let Some(rest) = value.strip_prefix("<=") {
        return (None, parse_size(rest));
    }
    if let Some(rest) = value.strip_prefix('<') {
        return (None, parse_size(rest));
    }
    (parse_size(&value), parse_size(&value))
}

fn parse_size(value: &str) -> Option<u64> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let split = value
        .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
        .unwrap_or(value.len());
    let number = value[..split].parse::<f64>().ok()?;
    let unit = value[split..].trim();
    let multiplier = match unit {
        "" | "b" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    Some((number * multiplier) as u64)
}

fn parse_mtime_filter(value: &str) -> (Option<u64>, Option<u64>) {
    let value = value.trim().to_ascii_lowercase();
    let parse_days = |text: &str| {
        text.trim_end_matches('d')
            .trim_end_matches("day")
            .trim_end_matches("days")
            .parse::<u64>()
            .ok()
    };
    if let Some(rest) = value.strip_prefix('<') {
        (parse_days(rest), None)
    } else if let Some(rest) = value.strip_prefix('>') {
        (None, parse_days(rest))
    } else if let Some(days) = parse_days(&value) {
        (Some(days), None)
    } else {
        (None, None)
    }
}

fn score_term(
    haystack: &str,
    term: &Term,
    case_sensitive: bool,
    lower: &mut String,
) -> Option<i32> {
    if term.text.is_empty() {
        return Some(0);
    }
    if term.exact_case || case_sensitive {
        return if haystack == term.text {
            Some(1000)
        } else if haystack.starts_with(term.text.as_str()) {
            Some(800)
        } else if haystack.contains(term.text.as_str()) {
            Some(600)
        } else {
            None
        };
    }
    lower.clear();
    if haystack.is_ascii() {
        lower.push_str(haystack);
        lower.make_ascii_lowercase();
    } else {
        lower.extend(haystack.chars().flat_map(char::to_lowercase));
    }
    let needle = term.lower.as_str();
    if needle.is_empty() {
        return Some(0);
    }
    if lower == needle {
        Some(1000)
    } else if lower.starts_with(needle) {
        Some(800)
    } else if lower.contains(needle) {
        Some(600)
    } else if fuzzy_subsequence(lower.as_str(), needle) {
        Some(300)
    } else {
        None
    }
}

fn fuzzy_subsequence(haystack: &str, needle: &str) -> bool {
    let mut chars = haystack.chars();
    for needle_char in needle.chars() {
        loop {
            match chars.next() {
                Some(hay_char) if hay_char == needle_char => break,
                Some(_) => continue,
                None => return false,
            }
        }
    }
    true
}

fn extension_of(name: &str) -> &str {
    name.rsplit_once('.')
        .map(|(_, extension)| extension)
        .unwrap_or_default()
}

fn extension_in(extension: &str, wanted: &[&str]) -> bool {
    wanted
        .iter()
        .any(|candidate| extension.eq_ignore_ascii_case(candidate))
}

fn kind_label(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Directory => "dir",
        EntryKind::File => "file",
        EntryKind::Symlink => "symlink",
        EntryKind::Other => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::EntryKind;
    use crate::tree::NewEntry;
    use std::path::Path;

    fn sample() -> Tree {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/project"), 0, 0, 1_700_000_000);
        let docs = tree
            .insert_entry(
                root,
                NewEntry {
                    name: b"docs".to_vec(),
                    kind: EntryKind::Directory,
                    flags: 0,
                    size: 0,
                    allocated: 0,
                    mtime: 1_700_000_000,
                },
            )
            .unwrap();
        for (name, size) in [
            ("Report-Final.pdf", 10_000_000u64),
            ("notes.md", 200),
            ("cover.png", 3_000),
        ] {
            tree.insert_entry(
                docs,
                NewEntry {
                    name: name.as_bytes().to_vec(),
                    kind: EntryKind::File,
                    flags: 0,
                    size,
                    allocated: size,
                    mtime: 1_700_000_000,
                },
            );
        }
        tree.insert_entry(
            root,
            NewEntry {
                name: b"node_modules".to_vec(),
                kind: EntryKind::Directory,
                flags: 0,
                size: 0,
                allocated: 0,
                mtime: 1_700_000_000,
            },
        )
        .unwrap();
        tree
    }

    #[test]
    fn negated_filters_exclude_instead_of_selecting() {
        let tree = sample();
        let names = |query: &str| {
            let mut names: Vec<String> = search_tree(&tree, query, 50)
                .hits
                .into_iter()
                .map(|hit| hit.name)
                .filter(|name| name != "/tmp/project")
                .collect();
            names.sort();
            names
        };

        assert_eq!(
            names("!ext:pdf"),
            vec![
                "cover.png".to_owned(),
                "docs".to_owned(),
                "node_modules".to_owned(),
                "notes.md".to_owned()
            ],
            "a negated extension must remove its matches, not narrow the result to them"
        );
        assert_eq!(
            names("!type:image"),
            vec![
                "Report-Final.pdf".to_owned(),
                "docs".to_owned(),
                "node_modules".to_owned(),
                "notes.md".to_owned()
            ]
        );
        assert_eq!(
            names("!size:>1m"),
            vec![
                "cover.png".to_owned(),
                "node_modules".to_owned(),
                "notes.md".to_owned()
            ],
            "a folder's size is its contents, so the folder is excluded too"
        );
        assert_eq!(
            names("!path:**/docs/**"),
            vec!["docs".to_owned(), "node_modules".to_owned()],
            "a leading ** matches the parent components too"
        );
        let docs = std::path::Path::new("/tmp/project").join("docs");
        assert_eq!(
            names(&format!(
                "!in:{}",
                docs.display().to_string().replace('\\', "\\\\")
            )),
            vec!["node_modules".to_owned()]
        );
        assert!(
            names("report !ext:pdf").is_empty(),
            "negating the extension must not turn a name term into its opposite"
        );
    }

    #[test]
    fn finds_by_name_and_extension() {
        let tree = sample();
        let response = search_tree(&tree, "report ext:pdf", 10);
        assert_eq!(response.hits.len(), 1);
        assert_eq!(response.hits[0].name, "Report-Final.pdf");
        assert_eq!(response.hits[0].kind, "file");
    }

    #[test]
    fn filters_size_type_and_negation() {
        let tree = sample();
        let response = search_tree(&tree, "type:file size:>1mb !node_modules", 10);
        assert_eq!(response.hits.len(), 1);
        assert_eq!(response.hits[0].name, "Report-Final.pdf");
        let response = search_tree(&tree, "type:dir", 10);
        assert_eq!(response.hits.len(), 3);
    }

    #[test]
    fn fuzzy_tolerates_gaps() {
        let tree = sample();
        let response = search_tree(&tree, "rprt", 10);
        assert!(
            response
                .hits
                .iter()
                .any(|hit| hit.name == "Report-Final.pdf")
        );
    }

    #[test]
    fn empty_query_returns_nothing() {
        let tree = sample();
        assert!(search_tree(&tree, "", 10).hits.is_empty());
        assert!(search_tree(&tree, "   ", 10).hits.is_empty());
    }
}
