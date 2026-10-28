//! Metadata search over a scan tree.
//!
//! The query language intentionally follows the useful subset of FSearch:
//! fuzzy name terms, quoted phrases, `ext:`, `type:`, `size:`, `mtime:`,
//! `path:`, `in:`, exact case, and negations. Content search lives in the
//! optional content index; this module is deterministic and in-memory.

use crate::platform::EntryKind;
use crate::tree::{NodeId, Tree, query_mask};
use globset::{Glob, GlobMatcher};
use serde::{Deserialize, Serialize};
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
    exact_case: bool,
    path_only: bool,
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
                filters.extensions.extend(
                    value
                        .split(',')
                        .map(|value| value.trim().trim_start_matches('.').to_ascii_lowercase())
                        .filter(|value| !value.is_empty()),
                );
            } else if let Some(value) = body.strip_prefix("type:") {
                filters.types.extend(
                    value
                        .split(',')
                        .map(|value| value.trim().to_ascii_lowercase())
                        .filter(|value| !value.is_empty()),
                );
            } else if let Some(value) = body.strip_prefix("size:") {
                let (min, max) = parse_size_filter(value);
                filters.min_size = min;
                filters.max_size = max;
            } else if let Some(value) = body.strip_prefix("mtime:") {
                let (within, before) = parse_mtime_filter(value);
                filters.modified_within_days = within;
                filters.modified_before_days = before;
            } else if let Some(value) = body.strip_prefix("path:") {
                if let Ok(glob) = Glob::new(value) {
                    filters.path_glob = Some(glob.compile_matcher());
                }
            } else if let Some(value) = body.strip_prefix("in:") {
                filters.in_path = Some(value.trim_end_matches('/').to_owned());
            } else if let Some(value) = body.strip_prefix("name:") {
                let term = Term {
                    text: value.to_owned(),
                    exact_case: false,
                    path_only: false,
                };
                if negative {
                    filters.negative_terms.push(term);
                } else {
                    filters.terms.push(term);
                }
            } else {
                let exact_case = body.starts_with('\'');
                let text = body.trim_start_matches('\'').to_owned();
                let term = Term {
                    text,
                    exact_case,
                    path_only: false,
                };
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
        let extension = extension.to_ascii_lowercase();
        self.types.iter().any(|wanted| match wanted.as_str() {
            "file" => kind == EntryKind::File,
            "dir" | "folder" => kind == EntryKind::Directory,
            "symlink" => kind == EntryKind::Symlink,
            "image" => [
                "jpg", "jpeg", "png", "gif", "webp", "heic", "tiff", "bmp", "svg",
            ]
            .contains(&extension.as_str()),
            "video" => ["mp4", "mov", "mkv", "avi", "webm", "m4v"].contains(&extension.as_str()),
            "audio" => {
                ["mp3", "wav", "flac", "m4a", "aac", "ogg", "opus"].contains(&extension.as_str())
            }
            "archive" => {
                ["zip", "tar", "gz", "7z", "rar", "bz2", "xz", "zst"].contains(&extension.as_str())
            }
            "code" => [
                "rs", "ts", "tsx", "js", "jsx", "py", "go", "java", "c", "cc", "cpp", "h", "hpp",
                "rb", "php", "swift", "kt", "cs", "sh", "toml", "json", "yaml", "yml",
            ]
            .contains(&extension.as_str()),
            "text" => [
                "txt", "md", "log", "csv", "json", "toml", "yaml", "yml", "html", "css",
            ]
            .contains(&extension.as_str()),
            _ => false,
        })
    }

    fn size_matches(&self, size: u64) -> bool {
        self.min_size.is_none_or(|min| size >= min) && self.max_size.is_none_or(|max| size <= max)
    }

    fn mtime_matches(&self, mtime: i64) -> bool {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0);
        let age = (now - mtime).max(0) as u64 / 86_400;
        self.modified_within_days.is_none_or(|days| age <= days)
            && self.modified_before_days.is_none_or(|days| age >= days)
    }
}

/// Search a scan tree. Returns at most `limit` hits; the fastest path is used
/// for typical fuzzy name searches.
pub fn search_tree(tree: &Tree, query: &str, limit: usize) -> SearchResponse {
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
    {
        return SearchResponse {
            query: query.to_owned(),
            hits: Vec::new(),
            total_matched: 0,
            took_ms: started.elapsed().as_millis() as u64,
            truncated: false,
        };
    }

    let mask = filters
        .terms
        .iter()
        .filter(|term| !term.text.is_empty())
        .filter_map(|term| query_mask(&term.text))
        .try_fold(0u64, |acc, next| Some(acc | next));
    let needs_path = filters.path_glob.is_some() || filters.in_path.is_some();
    let mut hits: Vec<SearchHit> = Vec::new();
    let mut total_matched = 0usize;

    for (index, node) in tree.nodes.iter().enumerate() {
        if node.dead || index == tree.root_id as usize {
            continue;
        }
        if let Some(mask) = mask
            && mask != 0
            && (node.mask & mask) != mask
        {
            continue;
        }
        let id = index as NodeId;
        let name = tree.name(id);
        let extension = extension_of(&name);
        if !filters.type_matches(node.kind, &extension) {
            continue;
        }
        if !filters.extensions.is_empty()
            && !filters
                .extensions
                .iter()
                .any(|wanted| wanted.eq_ignore_ascii_case(&extension))
        {
            continue;
        }
        if !filters.size_matches(node.size) || !filters.mtime_matches(node.mtime) {
            continue;
        }
        let path = if needs_path {
            tree.display_path(id)
        } else {
            String::new()
        };
        if let Some(path_glob) = &filters.path_glob
            && !path_glob.is_match(&path)
        {
            continue;
        }
        if let Some(in_path) = &filters.in_path
            && !path.starts_with(in_path)
        {
            continue;
        }
        let mut score = 0i32;
        let mut matched_all = true;
        for term in &filters.terms {
            if term.text.is_empty() {
                continue;
            }
            let haystack = if term.path_only { &path } else { &name };
            let Some(value) = score_term(
                haystack,
                &term.text,
                term.exact_case || filters.case_sensitive,
            ) else {
                matched_all = false;
                break;
            };
            score += value;
        }
        if !matched_all {
            continue;
        }
        let mut excluded = false;
        for term in &filters.negative_terms {
            let haystack = if term.path_only { &path } else { &name };
            if score_term(
                haystack,
                &term.text,
                term.exact_case || filters.case_sensitive,
            )
            .is_some()
            {
                excluded = true;
                break;
            }
        }
        if excluded {
            continue;
        }
        if filters.terms.is_empty() {
            score += 10;
        }
        total_matched += 1;
        hits.push(SearchHit {
            node_id: id,
            parent_id: node.parent,
            name,
            path: if path.is_empty() {
                tree.display_path(id)
            } else {
                path
            },
            kind: kind_label(node.kind).to_owned(),
            size: node.size,
            allocated: node.allocated,
            mtime: node.mtime,
            is_dir: node.kind == EntryKind::Directory,
            score,
        });
    }

    hits.sort_unstable_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.allocated.cmp(&a.allocated))
            .then_with(|| a.name.cmp(&b.name))
    });
    let truncated = hits.len() > limit;
    hits.truncate(limit);
    SearchResponse {
        query: query.to_owned(),
        hits,
        total_matched,
        took_ms: started.elapsed().as_millis() as u64,
        truncated,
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

fn score_term(haystack: &str, needle: &str, exact_case: bool) -> Option<i32> {
    if needle.is_empty() {
        return Some(0);
    }
    if exact_case {
        if haystack == needle {
            return Some(1000);
        }
        if haystack.starts_with(needle) {
            return Some(800);
        }
        if haystack.contains(needle) {
            return Some(600);
        }
        return None;
    }
    let haystack = haystack.to_lowercase();
    let needle = needle.to_lowercase();
    if haystack == needle {
        Some(1000)
    } else if haystack.starts_with(&needle) {
        Some(800)
    } else if haystack.contains(&needle) {
        Some(600)
    } else {
        fuzzy_subsequence(&haystack, &needle).then_some(300)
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

fn extension_of(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default()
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
