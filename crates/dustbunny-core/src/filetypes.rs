//! File-type classification.
//!
//! A history record keeps no tree, so the only way a comparison can say where
//! the space sits is a per-type total recorded with the run. Classification is
//! by extension: it has to be cheap enough to run over every entry of a whole
//! volume scan.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileType {
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Code,
    Binary,
    Other,
}

impl FileType {
    pub const ALL: [FileType; 8] = [
        FileType::Image,
        FileType::Video,
        FileType::Audio,
        FileType::Document,
        FileType::Archive,
        FileType::Code,
        FileType::Binary,
        FileType::Other,
    ];

    pub fn index(self) -> usize {
        match self {
            FileType::Image => 0,
            FileType::Video => 1,
            FileType::Audio => 2,
            FileType::Document => 3,
            FileType::Archive => 4,
            FileType::Code => 5,
            FileType::Binary => 6,
            FileType::Other => 7,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            FileType::Image => "image",
            FileType::Video => "video",
            FileType::Audio => "audio",
            FileType::Document => "document",
            FileType::Archive => "archive",
            FileType::Code => "code",
            FileType::Binary => "binary",
            FileType::Other => "other",
        }
    }
}

/// Longer than any extension below; anything longer is not classified.
const MAX_EXTENSION: usize = 12;

/// Classify an entry name by its extension, ignoring case.
pub fn classify(name: &[u8]) -> FileType {
    let Some(dot) = name.iter().rposition(|byte| *byte == b'.') else {
        return FileType::Other;
    };
    let extension = &name[dot + 1..];
    if extension.is_empty() || extension.len() > MAX_EXTENSION {
        return FileType::Other;
    }
    let mut lowered = [0u8; MAX_EXTENSION];
    for (slot, byte) in lowered.iter_mut().zip(extension) {
        *slot = byte.to_ascii_lowercase();
    }
    let Ok(extension) = std::str::from_utf8(&lowered[..extension.len()]) else {
        return FileType::Other;
    };
    match extension {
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
        | "class" | "appx" | "msi" | "apk" => FileType::Binary,
        _ => FileType::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_by_extension_ignoring_case() {
        assert_eq!(classify(b"holiday.JPG"), FileType::Image);
        assert_eq!(classify(b"clip.Mp4"), FileType::Video);
        assert_eq!(classify(b"report.tar.gz"), FileType::Archive);
        assert_eq!(classify(b"main.rs"), FileType::Code);
        assert_eq!(classify(b"setup.dmg"), FileType::Archive);
        assert_eq!(classify(b"libsqlite.dylib"), FileType::Binary);
    }

    #[test]
    fn leaves_ambiguous_names_alone() {
        assert_eq!(classify(b"README"), FileType::Other);
        assert_eq!(classify(b".gitignore"), FileType::Other);
        assert_eq!(classify(b"trailing."), FileType::Other);
        assert_eq!(classify(b"weird.\xFF\xFE"), FileType::Other);
        assert_eq!(classify(b"long.abcdefghijklmnop"), FileType::Other);
        // The last dot wins, as file managers show it.
        assert_eq!(classify(b"archive.zip.txt"), FileType::Document);
    }
}
