import type {
  HistoryComparison,
  HistoryEntry,
  RootCoverage,
} from "@/lib/types";

export const GB = 1024 ** 3;

export function root(display_path: string): RootCoverage {
  return { display_path, path_b64: "", volume_id: null, is_volume_root: false };
}

/** A saved history record carrying the fields the history surfaces read. */
export function historyEntry({
  id,
  created_at,
  roots,
  allocated = GB,
  available = true,
}: {
  id: string;
  created_at: string;
  roots: string[];
  allocated?: number;
  available?: boolean;
}): HistoryEntry {
  const coverage = roots.map(root);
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
    available,
  };
}

/** The comparison a pair of recorded runs produces, ordered as given. */
export function historyComparison(
  base: HistoryEntry,
  target: HistoryEntry,
): HistoryComparison {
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
  };
}
