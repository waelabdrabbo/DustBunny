//! What a chart's colours say: structure, age, file type or reclaimable space.

use super::colors::{Rgb, family_fill, hex, hidden_fill, other_fill};
use super::is_synthetic;
use crate::services::scan::LayoutNode;
use dustbunny_core::tree::NodeId;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lens {
    #[default]
    Structure,
    Age,
    Type,
    Reclaimable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileType {
    Video,
    Image,
    Audio,
    Code,
    Document,
    Archive,
    Binary,
    Other,
    Dir,
}

const FILE_TYPES: [FileType; 8] = [
    FileType::Video,
    FileType::Image,
    FileType::Audio,
    FileType::Code,
    FileType::Document,
    FileType::Archive,
    FileType::Binary,
    FileType::Other,
];

/// The colour a recorded file type carries everywhere it is drawn.
pub fn type_color(kind: dustbunny_core::filetypes::FileType, light: bool) -> gpui::Hsla {
    use dustbunny_core::filetypes::FileType as Kind;
    let kind = match kind {
        Kind::Image => FileType::Image,
        Kind::Video => FileType::Video,
        Kind::Audio => FileType::Audio,
        Kind::Document => FileType::Document,
        Kind::Archive => FileType::Archive,
        Kind::Code => FileType::Code,
        Kind::Binary => FileType::Binary,
        Kind::Other => FileType::Other,
    };
    let [r, g, b] = kind.color(light);
    gpui::rgb(u32::from_be_bytes([0, r, g, b])).into()
}

impl FileType {
    fn color(self, light: bool) -> Rgb {
        let (dark_hex, light_hex) = match self {
            Self::Video => (0xbf5af2, 0x8944ab),
            Self::Image => (0x0a84ff, 0x007aff),
            Self::Audio => (0x30d158, 0x1a7f37),
            Self::Code => (0x5ac8fa, 0x0071a4),
            Self::Document => (0x40c8b0, 0x007a6c),
            Self::Archive => (0xff9f0a, 0xb25000),
            Self::Binary => (0xff6961, 0xd1242f),
            Self::Other => (0x8e96a4, 0x626a78),
            Self::Dir => (0x5e9eff, 0x2b6cb0),
        };
        hex(if light { light_hex } else { dark_hex })
    }

    fn label_key(self) -> &'static str {
        match self {
            Self::Video => "types.video",
            Self::Image => "types.image",
            Self::Audio => "types.audio",
            Self::Code => "types.code",
            Self::Document => "types.document",
            Self::Archive => "types.archive",
            Self::Binary => "types.binary",
            Self::Other | Self::Dir => "types.other",
        }
    }
}

pub fn file_type(name: &str) -> FileType {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return FileType::Other;
    };
    if stem.is_empty() {
        return FileType::Other;
    }
    match ext.to_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "tiff" | "heic" | "heif" | "webp"
        | "avif" | "svg" | "ico" | "raw" | "dng" | "cr2" | "cr3" | "nef" | "arw" | "raf"
        | "orf" | "rw2" | "srw" | "pef" | "psd" | "ai" | "sketch" => FileType::Image,
        "mp4" | "m4v" | "mov" | "avi" | "mkv" | "webm" | "wmv" | "flv" | "mpg" | "mpeg"
        | "m2ts" | "mts" | "3gp" | "ogv" => FileType::Video,
        "mp3" | "wav" | "m4a" | "m4b" | "aac" | "flac" | "ogg" | "opus" | "aiff" | "aif"
        | "wma" | "alac" | "mid" | "midi" => FileType::Audio,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "rtf" | "csv"
        | "tsv" | "pages" | "numbers" | "key" | "epub" | "mobi" | "odt" | "ods" | "odp" => {
            FileType::Document
        }
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" | "tbz" | "txz"
        | "dmg" | "iso" | "pkg" | "deb" | "rpm" | "cab" => FileType::Archive,
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "py" | "pyc" | "rs" | "go" | "java"
        | "kt" | "kts" | "c" | "cc" | "cpp" | "cxx" | "h" | "hpp" | "rb" | "php" | "cs" | "csx"
        | "swift" | "sql" | "json" | "json5" | "yaml" | "yml" | "toml" | "xml" | "html" | "htm"
        | "css" | "scss" | "sass" | "less" | "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat"
        | "lua" | "pl" | "jl" | "dart" | "vue" | "svelte" | "ipynb" | "lock" | "gradle" => {
            FileType::Code
        }
        "exe" | "dll" | "so" | "dylib" | "a" | "lib" | "o" | "obj" | "bin" | "wasm" | "jar"
        | "class" | "appx" | "msi" | "apk" | "app" | "rlib" | "node" => FileType::Binary,
        _ => FileType::Other,
    }
}

/// Dark then light, from fresh to ancient.
const AGES: [(&str, u32, u32); 5] = [
    ("chart.ageFresh", 0x0a84ff, 0x007aff),
    ("chart.ageRecent", 0x38b6ff, 0x0066cc),
    ("chart.ageAging", 0x8e96a4, 0x626a78),
    ("chart.ageDusty", 0xffaa33, 0xcc6b00),
    ("chart.ageAncient", 0xff6961, 0xd1242f),
];

const RECLAIMABLE: [(&str, u32, u32); 3] = [
    ("chart.reclaimableMatch", 0xff9500, 0xcc5d00),
    ("chart.reclaimableFolder", 0x0a84ff, 0x007aff),
    ("chart.reclaimableKeep", 0x2d3036, 0xc7c7cc),
];

fn tone((_, dark, light_hex): (&str, u32, u32), light: bool) -> Rgb {
    hex(if light { light_hex } else { dark })
}

/// Which of `AGES` a modification time falls in; an unknown one is the middle.
fn age(mtime: i64, now: i64) -> usize {
    if mtime <= 0 {
        return 2;
    }
    match (now - mtime).max(0) / 86_400 {
        ..30 => 0,
        30..180 => 1,
        180..365 => 2,
        365..730 => 3,
        _ => 4,
    }
}

/// Everything a lens needs to colour the nodes under one folder.
pub struct LensIndex {
    lens: Lens,
    light: bool,
    now: i64,
    direct: HashSet<NodeId>,
    contains: HashSet<NodeId>,
    dominant: HashMap<NodeId, FileType>,
}

impl LensIndex {
    pub fn new(
        lens: Lens,
        focus: &LayoutNode,
        reclaimable: &HashSet<NodeId>,
        light: bool,
        now: i64,
    ) -> Self {
        let mut index = Self {
            lens,
            light,
            now,
            direct: HashSet::new(),
            contains: HashSet::new(),
            dominant: HashMap::new(),
        };
        match lens {
            Lens::Reclaimable => {
                index.mark_reclaimable(focus, reclaimable);
            }
            Lens::Type => {
                index.weigh(focus);
            }
            Lens::Structure | Lens::Age => {}
        }
        index
    }

    fn mark_reclaimable(&mut self, node: &LayoutNode, ids: &HashSet<NodeId>) -> bool {
        let direct = ids.contains(&node.id);
        if direct {
            self.direct.insert(node.id);
        }
        let mut below = false;
        for child in &node.children {
            below |= self.mark_reclaimable(child, ids);
        }
        if below && !direct {
            self.contains.insert(node.id);
        }
        direct || below
    }

    fn weigh(&mut self, node: &LayoutNode) -> [u64; FILE_TYPES.len()] {
        let mut weights = [0; FILE_TYPES.len()];
        if !node.is_dir {
            weights[file_type(&node.name) as usize] = node.allocated.max(1);
            return weights;
        }
        for child in &node.children {
            if child.is_other || is_synthetic(child.id) {
                continue;
            }
            for (sum, bytes) in weights.iter_mut().zip(self.weigh(child)) {
                *sum += bytes;
            }
        }
        let mut best = (FileType::Dir, 0);
        for (kind, bytes) in FILE_TYPES.into_iter().zip(weights) {
            if bytes > best.1 {
                best = (kind, bytes);
            }
        }
        self.dominant.insert(node.id, best.0);
        weights
    }

    /// Whether the node itself can be cleaned up, which the chart hatches.
    pub fn is_match(&self, id: NodeId) -> bool {
        self.direct.contains(&id)
    }

    /// `branch` is the palette slot of the top folder the node belongs to.
    pub fn fill(
        &self,
        node: &LayoutNode,
        branch: Option<usize>,
        level: usize,
        palette: &[Rgb],
    ) -> Rgb {
        if node.is_other {
            return other_fill(self.light);
        }
        if is_synthetic(node.id) {
            return hidden_fill(self.light);
        }
        let Some(branch) = branch else {
            return other_fill(self.light);
        };
        match self.lens {
            Lens::Structure => {
                let base = palette[branch.min(palette.len() - 1)];
                family_fill(base, level as f64, self.light)
            }
            Lens::Age => tone(AGES[age(node.mtime, self.now)], self.light),
            Lens::Type => self
                .dominant
                .get(&node.id)
                .copied()
                .unwrap_or_else(|| file_type(&node.name))
                .color(self.light),
            Lens::Reclaimable => tone(
                RECLAIMABLE[if self.direct.contains(&node.id) {
                    0
                } else if self.contains.contains(&node.id) {
                    1
                } else {
                    2
                }],
                self.light,
            ),
        }
    }
}

pub struct LegendItem {
    pub label_key: &'static str,
    pub color: Rgb,
    pub hatched: bool,
}

pub fn legend(lens: Lens, light: bool) -> Vec<LegendItem> {
    let item = |label_key, color| LegendItem {
        label_key,
        color,
        hatched: label_key == RECLAIMABLE[0].0,
    };
    match lens {
        Lens::Structure => Vec::new(),
        Lens::Age => AGES.map(|entry| item(entry.0, tone(entry, light))).into(),
        Lens::Type => FILE_TYPES
            .map(|kind| item(kind.label_key(), kind.color(light)))
            .into(),
        Lens::Reclaimable => RECLAIMABLE
            .map(|entry| item(entry.0, tone(entry, light)))
            .into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charts::fixture::node;

    fn file(id: NodeId, name: &str, bytes: u64) -> LayoutNode {
        LayoutNode {
            name: name.into(),
            is_dir: false,
            ..node(id, bytes, Vec::new())
        }
    }

    #[test]
    fn names_and_times_fall_in_the_right_class() {
        assert_eq!(file_type("Clip.MOV"), FileType::Video);
        assert_eq!(file_type(".zshrc"), FileType::Other);
        assert_eq!(file_type("notes."), FileType::Other);
        let day = 86_400;
        let ages =
            [0, 29, 30, 364, 365, 729, 730].map(|days| age(1_000 * day - days * day, 1_000 * day));
        assert_eq!(ages, [0, 0, 1, 2, 3, 3, 4]);
        assert_eq!(age(0, day), 2);
    }

    #[test]
    fn a_folder_takes_its_heaviest_type_and_its_reclaimable_children() {
        let inner = node(2, 30, vec![file(3, "a.mp4", 20), file(4, "b.png", 10)]);
        let root = node(1, 35, vec![inner, file(5, "c.zip", 5)]);
        let none = HashSet::new();
        let types = LensIndex::new(Lens::Type, &root, &none, false, 0);
        let palette = [[1, 2, 3]];
        let fill = types.fill(&root.children[0], Some(0), 0, &palette);
        assert_eq!(fill, FileType::Video.color(false));

        let index = LensIndex::new(Lens::Reclaimable, &root, &HashSet::from([4]), false, 0);
        assert!(index.is_match(4) && !index.is_match(2));
        assert!(index.contains.contains(&1) && index.contains.contains(&2));
        assert!(!index.contains.contains(&5));
    }
}
