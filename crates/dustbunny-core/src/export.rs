//! Streaming CSV, JSON, and Markdown report exporters.

use crate::cleanup::CleanupScan;
use crate::diff::HistoryComparison;
use crate::error::Result;
use crate::filetypes::classify;
use crate::format_bytes;
use crate::platform::EntryKind;
use crate::store::SnapshotMeta;
use crate::tree::{NodeId, Tree};
use serde::{Deserialize, Serialize};
use std::io::{BufWriter, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Csv,
    Json,
    Markdown,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
            Self::Markdown => "md",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportOptions {
    pub format: ExportFormat,
    #[serde(default)]
    pub focus_id: Option<NodeId>,
    #[serde(default)]
    pub max_depth: Option<u32>,
    #[serde(default)]
    pub max_rows: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportStats {
    pub rows: usize,
    pub bytes_written: u64,
    pub format: ExportFormat,
    pub path: String,
}

/// Escape a single CSV cell per RFC 4180 and neutralize spreadsheet formula
/// prefixes (`=`, `+`, `-`, `@`, tab, CR) so untrusted filenames cannot run
/// formulas when opened in Excel or Sheets.
pub fn csv_escape_safe(cell: &str) -> String {
    let needs_prefix = cell
        .chars()
        .next()
        .is_some_and(|ch| matches!(ch, '=' | '+' | '-' | '@' | '\t' | '\r'));
    let guarded = if needs_prefix {
        format!("'{cell}")
    } else {
        cell.to_owned()
    };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

struct CountingWriter<W: Write> {
    inner: BufWriter<W>,
    written: u64,
}

impl<W: Write> CountingWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner: BufWriter::new(inner),
            written: 0,
        }
    }

    fn finish(mut self) -> std::io::Result<u64> {
        self.inner.flush()?;
        Ok(self.written)
    }
}

impl<W: Write> Write for CountingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.written = self.written.saturating_add(n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[derive(Serialize)]
struct ExportTreeRow {
    path: String,
    name: String,
    kind: &'static str,
    depth: u32,
    allocated_bytes: u64,
    logical_bytes: u64,
    files: u32,
    dirs: u32,
    mtime: i64,
    file_type: &'static str,
}

fn collect_export_rows(tree: &Tree, posix: bool, options: &ExportOptions) -> Vec<ExportTreeRow> {
    let focus = tree.fit_to_root(options.focus_id);
    let max_depth = options.max_depth.unwrap_or(4).clamp(1, 64);
    let max_rows = options.max_rows.unwrap_or(50_000).clamp(1, 500_000);
    let mut rows = Vec::new();
    let mut stack: Vec<(NodeId, u32)> = vec![(focus, 0)];

    while let Some((id, depth)) = stack.pop() {
        if rows.len() >= max_rows {
            break;
        }
        let Some(node) = tree.nodes.get(id as usize) else {
            continue;
        };
        if node.dead {
            continue;
        }
        if id != tree.root_id {
            let path = tree.display_path_for(id, posix);
            let kind = match node.kind {
                EntryKind::Directory => "dir",
                EntryKind::File => "file",
                EntryKind::Symlink => "symlink",
                EntryKind::Other => "other",
            };
            let file_type = if node.kind == EntryKind::Directory {
                "dir"
            } else {
                classify(tree.name_bytes(id)).as_str()
            };
            rows.push(ExportTreeRow {
                path,
                name: tree.name(id),
                kind,
                depth,
                allocated_bytes: node.allocated,
                logical_bytes: node.size,
                files: node.file_count,
                dirs: node.dir_count,
                mtime: node.mtime,
                file_type,
            });
        }
        if node.kind == EntryKind::Directory && depth < max_depth {
            let mut children: Vec<NodeId> = tree
                .children(id)
                .iter()
                .copied()
                .filter(|&child| !tree.nodes[child as usize].dead)
                .collect();
            children.sort_by(|left, right| {
                tree.nodes[*left as usize]
                    .allocated
                    .cmp(&tree.nodes[*right as usize].allocated)
            });
            let next_depth = if id == tree.root_id { 0 } else { depth + 1 };
            for child in children {
                stack.push((child, next_depth));
            }
        }
    }
    rows
}

/// What a tree export writes, read out of the tree so the file can be written
/// after its lock is released.
pub struct ScanExport {
    rows: Vec<ExportTreeRow>,
    allocated: u64,
    logical: u64,
    files: u32,
    dirs: u32,
}

pub fn collect_scan_export(tree: &Tree, posix: bool, options: &ExportOptions) -> ScanExport {
    ScanExport {
        rows: collect_export_rows(tree, posix, options),
        allocated: tree.total_allocated,
        logical: tree.total_logical,
        files: tree.total_files,
        dirs: tree.total_dirs,
    }
}

pub fn export_scan_tree<W: Write>(
    tree: &Tree,
    meta: Option<&SnapshotMeta>,
    posix: bool,
    options: &ExportOptions,
    writer: W,
    dest_path: &str,
) -> Result<ExportStats> {
    let export = collect_scan_export(tree, posix, options);
    write_scan_export(&export, meta, options, writer, dest_path)
}

pub fn write_scan_export<W: Write>(
    export: &ScanExport,
    meta: Option<&SnapshotMeta>,
    options: &ExportOptions,
    writer: W,
    dest_path: &str,
) -> Result<ExportStats> {
    let rows = &export.rows;
    let mut out = CountingWriter::new(writer);

    match options.format {
        ExportFormat::Csv => {
            writeln!(
                out,
                "path,name,kind,depth,allocated_bytes,logical_bytes,files,dirs,mtime,file_type"
            )?;
            for row in rows {
                writeln!(
                    out,
                    "{},{},{},{},{},{},{},{},{},{}",
                    csv_escape_safe(&row.path),
                    csv_escape_safe(&row.name),
                    row.kind,
                    row.depth,
                    row.allocated_bytes,
                    row.logical_bytes,
                    row.files,
                    row.dirs,
                    row.mtime,
                    row.file_type
                )?;
            }
        }
        ExportFormat::Json => {
            let payload = serde_json::json!({
                "scan_id": meta.map(|m| m.id.as_str()).unwrap_or(""),
                "created_at": meta.map(|m| m.created_at.as_str()).unwrap_or(""),
                "roots": meta.map(|m| m.roots.iter().map(|r| r.display_path.as_str()).collect::<Vec<_>>()).unwrap_or_default(),
                "totals": {
                    "allocated": export.allocated,
                    "logical": export.logical,
                    "files": export.files,
                    "dirs": export.dirs,
                },
                "entries": rows,
            });
            serde_json::to_writer_pretty(&mut out, &payload)?;
            writeln!(out)?;
        }
        ExportFormat::Markdown => {
            writeln!(out, "# DustBunny Scan Report")?;
            writeln!(out)?;
            if let Some(meta) = meta {
                writeln!(out, "- **Roots**: `{}`", meta.display_roots())?;
                writeln!(out, "- **Scanned**: {}", meta.created_at)?;
            }
            writeln!(
                out,
                "- **Total allocated**: {} ({} files, {} folders)",
                format_bytes(export.allocated),
                export.files,
                export.dirs
            )?;
            writeln!(out)?;
            writeln!(out, "| Path | Kind | Allocated | Logical | Files |")?;
            writeln!(out, "| --- | --- | ---: | ---: | ---: |")?;
            for row in rows {
                let escaped = row.path.replace('|', "\\|");
                writeln!(
                    out,
                    "| `{}` | {} | {} | {} | {} |",
                    escaped,
                    row.kind,
                    format_bytes(row.allocated_bytes),
                    format_bytes(row.logical_bytes),
                    row.files
                )?;
            }
        }
    }

    let bytes_written = out.finish()?;
    Ok(ExportStats {
        rows: rows.len(),
        bytes_written,
        format: options.format,
        path: dest_path.to_owned(),
    })
}

pub fn export_cleanup_report<W: Write>(
    scan: &CleanupScan,
    format: ExportFormat,
    writer: W,
    dest_path: &str,
) -> Result<ExportStats> {
    let mut out = CountingWriter::new(writer);

    match format {
        ExportFormat::Csv => {
            writeln!(
                out,
                "category,safety,name,path,allocated_bytes,logical_bytes,mtime,reason"
            )?;
            for item in &scan.items {
                writeln!(
                    out,
                    "{},{:?},{},{},{},{},{},{}",
                    item.category.as_str(),
                    item.safety,
                    csv_escape_safe(&item.name),
                    csv_escape_safe(&item.path),
                    item.allocated,
                    item.size,
                    item.mtime,
                    csv_escape_safe(&item.reason)
                )?;
            }
        }
        ExportFormat::Json => {
            serde_json::to_writer_pretty(&mut out, scan)?;
            writeln!(out)?;
        }
        ExportFormat::Markdown => {
            let total: u64 = scan.categories.iter().map(|c| c.bytes).sum();
            writeln!(out, "# DustBunny Cleanup Report")?;
            writeln!(out)?;
            writeln!(
                out,
                "- **Items**: {} · **Reclaimable**: {}",
                scan.items.len(),
                format_bytes(total)
            )?;
            writeln!(out)?;
            writeln!(out, "| Category | Safety | Size | Path |")?;
            writeln!(out, "| --- | --- | ---: | --- |")?;
            for item in &scan.items {
                let escaped = item.path.replace('|', "\\|");
                writeln!(
                    out,
                    "| {} | {:?} | {} | `{}` |",
                    item.category.as_str(),
                    item.safety,
                    format_bytes(item.allocated),
                    escaped
                )?;
            }
        }
    }

    let bytes_written = out.finish()?;
    Ok(ExportStats {
        rows: scan.items.len(),
        bytes_written,
        format,
        path: dest_path.to_owned(),
    })
}

pub fn export_comparison<W: Write>(
    comparison: &HistoryComparison,
    format: ExportFormat,
    writer: W,
    dest_path: &str,
) -> Result<ExportStats> {
    let mut out = CountingWriter::new(writer);
    let total_rows = comparison.folder_changes.len() + comparison.file_changes.len();

    match format {
        ExportFormat::Csv => {
            writeln!(out, "kind,path,base_bytes,target_bytes,delta_bytes")?;
            for row in &comparison.folder_changes {
                writeln!(
                    out,
                    "folder,{},{},{},{}",
                    csv_escape_safe(&row.path),
                    row.base_allocated,
                    row.target_allocated,
                    row.delta
                )?;
            }
            for row in &comparison.file_changes {
                writeln!(
                    out,
                    "file,{},{},{},{}",
                    csv_escape_safe(&row.path),
                    row.base_allocated,
                    row.target_allocated,
                    row.delta
                )?;
            }
        }
        ExportFormat::Json => {
            serde_json::to_writer_pretty(&mut out, comparison)?;
            writeln!(out)?;
        }
        ExportFormat::Markdown => {
            writeln!(out, "# DustBunny Comparison Report")?;
            writeln!(out)?;
            writeln!(
                out,
                "- **Net allocated change**: {} bytes",
                comparison.net_allocated
            )?;
            writeln!(out)?;
            writeln!(out, "| Kind | Path | Base | Target | Delta |")?;
            writeln!(out, "| --- | --- | ---: | ---: | ---: |")?;
            for row in &comparison.folder_changes {
                writeln!(
                    out,
                    "| folder | `{}` | {} | {} | {} |",
                    row.path.replace('|', "\\|"),
                    format_bytes(row.base_allocated),
                    format_bytes(row.target_allocated),
                    row.delta
                )?;
            }
            for row in &comparison.file_changes {
                writeln!(
                    out,
                    "| file | `{}` | {} | {} | {} |",
                    row.path.replace('|', "\\|"),
                    format_bytes(row.base_allocated),
                    format_bytes(row.target_allocated),
                    row.delta
                )?;
            }
        }
    }

    let bytes_written = out.finish()?;
    Ok(ExportStats {
        rows: total_rows,
        bytes_written,
        format,
        path: dest_path.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::NewEntry;
    use std::path::Path;

    #[test]
    fn csv_escape_guards_formula_prefixes_and_quotes() {
        assert_eq!(csv_escape_safe("=CMD()"), "'=CMD()");
        assert_eq!(csv_escape_safe("+1+2"), "'+1+2");
        assert_eq!(csv_escape_safe("-2+3"), "'-2+3");
        assert_eq!(csv_escape_safe("@SUM(A1)"), "'@SUM(A1)");
        assert_eq!(csv_escape_safe("a,b\"c"), "\"a,b\"\"c\"");
        assert_eq!(csv_escape_safe("=a,b"), "\"'=a,b\"");
        assert_eq!(csv_escape_safe("ملف عربي.pdf"), "ملف عربي.pdf");
    }

    #[test]
    fn exports_scan_tree_in_csv_json_and_markdown() {
        let mut tree = Tree::new();
        let root = tree.add_scan_root(Path::new("/tmp/export-test"), 0, 0, 0);
        tree.insert_entry(
            root,
            NewEntry {
                name: b"=evil.csv".to_vec(),
                kind: EntryKind::File,
                size: 123,
                allocated: 4096,
                mtime: 1000,
                flags: 0,
            },
        );

        let mut csv_buf = Vec::new();
        let stats = export_scan_tree(
            &tree,
            None,
            false,
            &ExportOptions {
                format: ExportFormat::Csv,
                focus_id: None,
                max_depth: Some(2),
                max_rows: Some(100),
            },
            &mut csv_buf,
            "out.csv",
        )
        .unwrap();
        let csv_text = String::from_utf8(csv_buf).unwrap();
        assert!(stats.rows >= 2);
        assert!(csv_text.contains("'=evil.csv"));

        let mut json_buf = Vec::new();
        export_scan_tree(
            &tree,
            None,
            false,
            &ExportOptions {
                format: ExportFormat::Json,
                focus_id: None,
                max_depth: Some(2),
                max_rows: Some(100),
            },
            &mut json_buf,
            "out.json",
        )
        .unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&json_buf).unwrap();
        assert_eq!(parsed["totals"]["files"], 1);

        let mut md_buf = Vec::new();
        export_scan_tree(
            &tree,
            None,
            false,
            &ExportOptions {
                format: ExportFormat::Markdown,
                focus_id: None,
                max_depth: Some(2),
                max_rows: Some(100),
            },
            &mut md_buf,
            "out.md",
        )
        .unwrap();
        let md_text = String::from_utf8(md_buf).unwrap();
        assert!(md_text.contains("# DustBunny Scan Report"));
    }
}
