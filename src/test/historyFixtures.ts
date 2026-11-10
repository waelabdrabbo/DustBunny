import type {
  CatalogChange,
  CatalogEntry,
  HistoryComparison,
  HistoryEntry,
  RootCoverage,
  ScanCatalog,
  TypeChange,
  TypeTotal,
} from "@/lib/types";

export const GB = 1000 ** 3;

export function root(
  display_path: string,
  readOnlyMount = false,
): RootCoverage {
  return {
    display_path,
    path_b64: "",
    volume_id: null,
    is_volume_root: false,
    read_only_mount: readOnlyMount,
  };
}

/** A saved history record carrying the fields the history surfaces read. */
export function historyEntry({
  id,
  created_at,
  roots,
  allocated = GB,
  available = true,
  catalog = null,
  volumeUsed = 0,
  readOnlyMount = false,
}: {
  id: string;
  created_at: string;
  roots: string[];
  allocated?: number;
  available?: boolean;
  /** Records written by older builds carry no catalog. */
  catalog?: ScanCatalog | null;
  /** Used bytes of the volume a whole-volume run covered. */
  volumeUsed?: number;
  /** Every root sits on a filesystem mounted read-only. */
  readOnlyMount?: boolean;
}): HistoryEntry {
  const coverage = roots.map((path) => root(path, readOnlyMount));
  return {
    format: 1,
    tree_format: 1,
    id,
    app_version: "test",
    created_at,
    finished_at: created_at,
    updated_at: created_at,
    status: "complete",
    roots: coverage,
    scope: {
      roots: coverage,
      exclude_patterns: [],
      include_hidden: false,
      cross_filesystems: false,
      follow_symlinks: false,
    },
    options: {
      include_hidden: false,
      cross_filesystems: false,
      follow_symlinks: false,
      exclude_patterns: [],
      exclude_app_data: false,
      workers: 1,
      live_updates: false,
    },
    totals: { logical: allocated, allocated, files: 1, dirs: 0 },
    coverage: {
      scope_completeness: 1,
      volume_coverage: null,
      volume_used_bytes: volumeUsed,
      confidence: "high",
      issue_count: 0,
      canceled: false,
    },
    duration_ms: 1000,
    pinned: false,
    live: {
      enabled: false,
      state: "off",
      added: 0,
      removed: 0,
      modified: 0,
      net_allocated: 0,
      updated_at: null,
    },
    catalog,
    available,
  };
}

/** The comparison a pair of recorded runs produces, ordered as given. */
export function historyComparison(
  base: HistoryEntry,
  target: HistoryEntry,
): HistoryComparison {
  const baseCatalog = base.catalog ?? null;
  const targetCatalog = target.catalog ?? null;
  const detailRecorded = baseCatalog !== null && targetCatalog !== null;
  return {
    base_id: base.id,
    target_id: target.id,
    base_created_at: base.created_at,
    target_created_at: target.created_at,
    base_roots: base.roots.map((entry) => entry.display_path),
    target_roots: target.roots.map((entry) => entry.display_path),
    base_totals: base.totals,
    target_totals: target.totals,
    net_allocated: target.totals.allocated - base.totals.allocated,
    net_logical: target.totals.logical - base.totals.logical,
    file_delta: target.totals.files - base.totals.files,
    dir_delta: target.totals.dirs - base.totals.dirs,
    base_duration_ms: base.duration_ms,
    target_duration_ms: target.duration_ms,
    scope_mismatch: false,
    options_mismatch: false,
    coverage_mismatch: false,
    base_coverage: base.coverage,
    target_coverage: target.coverage,
    base_available: base.available,
    target_available: target.available,
    detail_recorded: detailRecorded,
    folder_changes:
      baseCatalog && targetCatalog
        ? compareEntries(baseCatalog.dirs, targetCatalog.dirs)
        : [],
    file_changes:
      baseCatalog && targetCatalog
        ? compareEntries(baseCatalog.files, targetCatalog.files)
        : [],
    type_changes:
      baseCatalog && targetCatalog
        ? compareTypes(baseCatalog.types, targetCatalog.types)
        : [],
  };
}

function compareEntries(
  base: CatalogEntry[],
  target: CatalogEntry[],
): CatalogChange[] {
  const rows = new Map<string, CatalogChange>();
  for (const entry of base) {
    rows.set(entry.path, {
      path: entry.path,
      base_allocated: entry.allocated,
      target_allocated: 0,
      delta: -entry.allocated,
    });
  }
  for (const entry of target) {
    const row = rows.get(entry.path);
    if (row) {
      row.target_allocated = entry.allocated;
      row.delta = entry.allocated - row.base_allocated;
    } else {
      rows.set(entry.path, {
        path: entry.path,
        base_allocated: 0,
        target_allocated: entry.allocated,
        delta: entry.allocated,
      });
    }
  }
  return [...rows.values()]
    .filter((row) => row.delta !== 0)
    .sort(
      (a, b) =>
        Math.abs(b.delta) - Math.abs(a.delta) || a.path.localeCompare(b.path),
    );
}

function compareTypes(base: TypeTotal[], target: TypeTotal[]): TypeChange[] {
  const rows = new Map<string, TypeChange>();
  for (const entry of base) {
    rows.set(entry.file_type, {
      file_type: entry.file_type,
      base_bytes: entry.bytes,
      target_bytes: 0,
      delta: -entry.bytes,
      base_files: entry.files,
      target_files: 0,
    });
  }
  for (const entry of target) {
    const row = rows.get(entry.file_type);
    if (row) {
      row.target_bytes = entry.bytes;
      row.target_files = entry.files;
      row.delta = entry.bytes - row.base_bytes;
    } else {
      rows.set(entry.file_type, {
        file_type: entry.file_type,
        base_bytes: 0,
        target_bytes: entry.bytes,
        delta: entry.bytes,
        base_files: 0,
        target_files: entry.files,
      });
    }
  }
  return [...rows.values()]
    .filter((row) => row.delta !== 0)
    .sort((a, b) => Math.abs(b.delta) - Math.abs(a.delta));
}
