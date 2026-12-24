export type Theme = "system" | "dark" | "light";
export type ChartKind = "sunburst" | "treemap" | "table" | "columns";
export type ChartMetric = "allocated" | "logical";
export type ChartLens = "structure" | "age" | "type" | "reclaimable";
export type DeleteMode = "trash" | "permanent";
export type ScanStatus = "scanning" | "complete" | "canceled" | "failed";
export type Confidence = "high" | "medium" | "low" | "unknown";

export type HiddenKind =
  | "system_volume"
  | "local_snapshots"
  | "purgeable"
  | "system_reserve"
  | "unreadable";

/** One part of the used space that no scanned file accounts for. */
export interface HiddenSpace {
  kind: HiddenKind;
  name: string;
  mount: string | null;
  bytes: number;
}

/** One local snapshot the volume reports, when the platform can list them. */
export interface LocalSnapshotInfo {
  id: string;
  name: string;
  volume: string;
  created_at: string | null;
  bytes: number | null;
  deletable: boolean;
}

/** The platform's account of the space outside the scanned files. */
export interface VolumeSpaceDetails {
  purgeable_bytes: number | null;
  snapshots_bytes: number | null;
  snapshots: LocalSnapshotInfo[];
}
export type SortKey = "allocated" | "size" | "name" | "mtime";

/** A well-known folder the home screen can scan without a picker. */
export interface CommonDir {
  kind: "downloads" | "desktop" | "documents";
  path: string;
}

export interface AppInfo {
  name: string;
  version: string;
  data_dir: string;
  home_dir: string | null;
  /** Well-known folders that exist on this machine, for one-click scans. */
  common_dirs: CommonDir[];
  snapshot_count: number;
  snapshot_bytes: number;
  platform: string;
  arch: string;
  debug: boolean;
  window_material: string;
}

/** What the command line asked this launch to do, handed out once. */
export interface StartupLaunch {
  scan: string | null;
  path: string | null;
  tab: string | null;
  search: boolean;
  search_query: string | null;
  route: string | null;
}

/** One macOS-protected location the access probe could or could not read. */
export interface AccessProbe {
  path: string;
  label: string;
  exists: boolean;
  readable: boolean;
}

/** Whether macOS privacy settings let DustBunny read protected folders. */
export interface AccessStatus {
  platform: string;
  /** True when granted, false when denied, null when nothing could be probed. */
  full_disk_access: boolean | null;
  checked_at: string;
  probes: AccessProbe[];
}

export interface VolumeInfo {
  id: string;
  name: string;
  mount: string;
  file_system: string;
  total_bytes: number;
  available_bytes: number;
  used_bytes: number;
  removable: boolean;
  network: boolean;
  kind: string;
  is_home: boolean;
  /** Physical disk the volume lives on; empty when the platform cannot tell. */
  disk_id?: string;
  /** The disk's media or model name, when the platform reports one. */
  disk_name?: string;
  /** The platform's disk number, for systems that name disks by number. */
  disk_index?: number | null;
  /** Capacity the OS reports as reclaimable, when the platform can tell. */
  purgeable_bytes?: number | null;
}

/** A volume that appeared on or left the system between two listings. */
export interface VolumeChange {
  id: string;
  name: string;
  mount: string;
}

export interface VolumeChanges {
  added: VolumeChange[];
  removed: VolumeChange[];
}

export interface ScanProgress {
  status: ScanStatus;
  dirs_visited: number;
  dirs_denied: number;
  dirs_errored: number;
  files: number;
  symlinks: number;
  special: number;
  hardlinks: number;
  cow_clones?: number;
  cow_shared_bytes?: number;
  placeholders: number;
  excluded_entries: number;
  skipped_mounts: number;
  errors: number;
  current_path: string;
  elapsed_ms: number;
  files_per_sec: number;
  logical: number;
  allocated: number;
  total_files: number;
  total_dirs: number;
  /** Directories found but not listed yet. */
  dirs_pending?: number;
  /** Bytes the source reports in use; zero when it cannot say. */
  expected_bytes?: number;
}

export type RootSource = "local" | "ssh" | "cloud";
export type SshAuthMethod = "agent" | "key" | "password";

export type ScanOrigin =
  | { kind: "local" }
  | {
      kind: "ssh";
      host: string;
      port: number;
      user: string;
      root: string;
      auth: SshAuthMethod;
      key_path?: string | null;
    }
  | {
      kind: "cloud";
      remote: string;
      path: string;
      provider?: string | null;
    };

export interface RootCoverage {
  display_path: string;
  path_b64: string;
  volume_id: string | null;
  is_volume_root: boolean;
  source?: RootSource;
  read_only?: boolean;
  read_only_mount?: boolean;
}

export interface ScanOptions {
  include_hidden: boolean;
  cross_filesystems: boolean;
  follow_symlinks: boolean;
  exclude_patterns: string[];
  exclude_app_data: boolean;
  workers: number;
  live_updates: boolean;
}

export interface LiveStateMeta {
  enabled: boolean;
  state: string;
  added: number;
  removed: number;
  modified: number;
  net_allocated: number;
  updated_at: string | null;
}

export interface SnapshotTotals {
  logical: number;
  allocated: number;
  files: number;
  dirs: number;
}

export type FileType =
  | "image"
  | "video"
  | "audio"
  | "document"
  | "archive"
  | "code"
  | "binary"
  | "other";

export interface CatalogEntry {
  path: string;
  allocated: number;
}

export interface TypeTotal {
  file_type: FileType;
  bytes: number;
  files: number;
}

/** The largest folders and files a run recorded, plus its bytes per file type. */
export interface ScanCatalog {
  dirs: CatalogEntry[];
  files: CatalogEntry[];
  types: TypeTotal[];
}

export interface CoverageSummary {
  scope_completeness: number;
  volume_coverage: number | null;
  volume_used_bytes: number;
  confidence: Confidence;
  issue_count: number;
  canceled: boolean;
}

export interface SnapshotMeta {
  format: number;
  tree_format: number;
  id: string;
  app_version: string;
  created_at: string;
  finished_at: string | null;
  updated_at: string | null;
  status: ScanStatus;
  roots: RootCoverage[];
  scope: {
    roots: RootCoverage[];
    exclude_patterns: string[];
    include_hidden: boolean;
    cross_filesystems: boolean;
    follow_symlinks: boolean;
  };
  options: ScanOptions;
  totals: SnapshotTotals;
  coverage: CoverageSummary;
  duration_ms: number;
  pinned: boolean;
  keep_tree?: boolean;
  tree_bytes?: number | null;
  live: LiveStateMeta;
  /** Absent on records written before remote scans existed. */
  origin?: ScanOrigin;
  /** Absent on records written before the catalog existed. */
  catalog?: ScanCatalog | null;
}

export interface ScanSummary {
  id: string;
  status: ScanStatus;
  roots: RootCoverage[];
  progress: ScanProgress | null;
  totals: SnapshotTotals;
  meta: SnapshotMeta | null;
  coverage_summary: CoverageSummary | null;
  error: string | null;
  /** The error's kind code, e.g. `permission_denied`; absent from older builds. */
  error_code?: string | null;
  live: LiveStateMeta;
  saved: boolean;
  created_at: string | null;
  origin?: ScanOrigin;
}

export interface NodeSummary {
  id: number;
  parent_id: number;
  name: string;
  path: string;
  kind: "dir" | "file" | "symlink" | "other";
  size: number;
  allocated: number;
  mtime: number;
  file_count: number;
  dir_count: number;
  flags: number;
  is_dir: boolean;
  is_root: boolean;
}

export interface LayoutNode {
  id: number;
  name: string;
  kind: "dir" | "file" | "symlink" | "other";
  size: number;
  allocated: number;
  mtime: number;
  file_count: number;
  dir_count: number;
  flags: number;
  is_dir: boolean;
  is_other: boolean;
  other_count: number;
  ext_group?: string;
  children: LayoutNode[];
}

export interface ExtensionStat {
  ext: string;
  file_type: FileType;
  allocated: number;
  logical: number;
  files: number;
}

export interface ExtensionBreakdown {
  focus_id: number;
  total_allocated: number;
  total_logical: number;
  total_files: number;
  entries: ExtensionStat[];
  truncated: boolean;
}

export interface ExtensionFileRow {
  id: number;
  parent_id: number;
  name: string;
  path: string;
  size: number;
  allocated: number;
  mtime: number;
  file_type: FileType;
}

export interface ExtensionFilesPage {
  focus_id: number;
  ext: string;
  total: number;
  total_allocated: number;
  total_logical: number;
  offset: number;
  has_more: boolean;
  rows: ExtensionFileRow[];
}

export interface LayoutResponse {
  scan_id: string;
  revision: number;
  status: ScanStatus;
  focus: LayoutNode;
  ancestors: NodeSummary[];
  totals: SnapshotTotals;
  truncated: boolean;
  metric: ChartMetric;
}

export interface NodeRow {
  id: number;
  name: string;
  path: string;
  kind: "dir" | "file" | "symlink" | "other";
  size: number;
  allocated: number;
  mtime: number;
  file_count: number;
  flags: number;
  is_dir: boolean;
}

export interface SearchHit {
  node_id: number;
  parent_id: number;
  name: string;
  path: string;
  kind: "dir" | "file" | "symlink" | "other";
  size: number;
  allocated: number;
  mtime: number;
  is_dir: boolean;
  score: number;
}

export type FilterCompareOp = ">" | ">=" | "<" | "<=";

export type ScanFilterClause =
  | { kind: "glob"; negated: boolean; pattern: string }
  | { kind: "size"; negated: boolean; op: FilterCompareOp; bytes: number }
  | { kind: "age"; negated: boolean; op: FilterCompareOp; seconds: number };

export interface ScanFilterResponse {
  hits: SearchHit[];
  total_matched: number;
  truncated: boolean;
}

export interface SearchResponse {
  query: string;
  hits: SearchHit[];
  total_matched: number;
  took_ms: number;
  truncated: boolean;
}

export type SearchSource = "scan" | "index";

export interface ChildrenPage {
  scan_id: string;
  node_id: number;
  total: number;
  total_bytes: number | null;
  offset: number;
  limit: number;
  has_more: boolean;
  rows: NodeRow[];
}

export type IssueKind =
  | "permission_denied"
  | "io_error"
  | "mount_skipped"
  | "special_file"
  | "placeholder"
  | "excluded"
  | "other";

export interface CoverageIssue {
  path_b64: string;
  display_path: string;
  kind: IssueKind;
  message: string | null;
}

export interface CoverageCounts {
  dirs_visited: number;
  dirs_denied: number;
  dirs_errored: number;
  files: number;
  symlinks: number;
  special: number;
  hardlinks: number;
  cow_clones?: number;
  cow_shared_bytes?: number;
  placeholders: number;
  excluded_entries: number;
  skipped_mounts: number;
  mount_aliases: number;
  errors: number;
}

export interface CoverageReport {
  format: number;
  scope: {
    roots: RootCoverage[];
    exclude_patterns: string[];
    include_hidden: boolean;
    cross_filesystems: boolean;
    follow_symlinks: boolean;
  };
  volumes: Array<{
    volume_id: string;
    name: string;
    mount: string;
    file_system: string;
    total_bytes: number;
    available_bytes: number;
    used_bytes: number;
  }>;
  counts: CoverageCounts;
  bytes: { logical: number; allocated: number };
  scope_completeness: number;
  volume_coverage: number | null;
  volume_used_bytes: number;
  hidden: HiddenSpace[];
  /** Missing on reports stored before the platform probes were added. */
  space?: VolumeSpaceDetails;
  confidence: Confidence;
  issues: CoverageIssue[];
  issue_count: number;
  duration_ms: number;
  finished_at: string;
  canceled: boolean;
  live: {
    enabled: boolean;
    state: string;
    added: number;
    removed: number;
    modified: number;
    net_allocated: number;
    updated_at: string | null;
  };
}

export interface Settings {
  format: number;
  theme: Theme;
  locale: string | null;
  chart: ChartKind;
  chart_depth: number;
  chart_max_children: number;
  chart_metric: ChartMetric;
  include_hidden: boolean;
  cross_filesystems: boolean;
  exclude_patterns: string[];
  live_updates: boolean;
  auto_update_check: boolean;
  delete_mode: DeleteMode;
  protect_user_paths: string[];
  cleanup_large_file_mb?: number;
  cleanup_old_file_days?: number;
  cleanup_old_download_days?: number;
  duplicate_keep_rule?: DuplicateKeepRule;
  similar_media_enabled?: boolean;
  index_enabled: boolean;
  index_auto_sync: boolean;
  index_roots: string[];
  index_exclude_patterns: string[];
  last_scan_root: string | null;
  max_snapshots: number;
  max_snapshot_age_days: number;
  global_search_shortcut?: string | null;
  os_context_menu_enabled?: boolean;
  tray_enabled?: boolean;
  launch_at_login?: boolean;
  low_disk_alert_enabled?: boolean;
  /** Percent of free space that triggers a low-disk alert. Defaults to 10. */
  low_disk_threshold_pct?: number;
  /** Free gigabytes that trigger a low-disk alert. Defaults to 15. */
  low_disk_threshold_gb?: number;
  /** Growth alerts fire after a scheduled scan grows a location by this many GB. */
  growth_alert_enabled?: boolean;
  /** Grown gigabytes that trigger a growth alert. Defaults to 5. */
  growth_alert_gb?: number;
  /** 0 turns cleanup reminders off; 7, 14, and 30 are the supported cadence. */
  maintenance_reminder_days?: number;
  disk_health_enabled?: boolean;
  similar_media_options?: SimilarMediaOptions;
  scheduled_scan?: ScheduledScanConfig;
  hygiene_rules?: HygieneRule[];
}

export type HealthStatus = "verified" | "warning" | "failing" | "unavailable";

export type ForecastTrend = "stable" | "filling" | "freeing";
export type ForecastConfidence = "none" | "low" | "medium" | "high";

/** Free-space trend for one volume, fitted over the recent sample window. */
export interface SpaceForecast {
  volume_id: string;
  name: string;
  mount: string;
  total_bytes: number;
  available_bytes: number;
  trend: ForecastTrend;
  /** Estimated growth in used bytes per day; negative when space returns. */
  bytes_per_day: number;
  days_until_full: number | null;
  projected_full_at: number | null;
  confidence: ForecastConfidence;
  sample_count: number;
  span_hours: number;
}

export interface GrowthPoint {
  at: string;
  allocated: number;
}

export interface GrowthChild {
  path: string;
  name: string;
  delta: number;
  allocated: number;
  at_least: boolean;
}

export interface FolderGrowth {
  path: string;
  name: string;
  base_allocated: number;
  target_allocated: number;
  delta: number;
  /** The earlier size was not recorded; `delta` is the smallest proven growth. */
  at_least: boolean;
  points: GrowthPoint[];
  top_child: GrowthChild | null;
}

export interface LocationGrowth {
  location_key: string;
  roots: string[];
  span_days: number;
  base_scan_id: string;
  target_scan_id: string;
  base_at: string;
  target_at: string;
  base_allocated: number;
  target_allocated: number;
  delta: number;
  /** False when either run was recorded without folder sizes. */
  folders_recorded: boolean;
  folders: FolderGrowth[];
}

/** A location whose newest run has no earlier run it can be compared with. */
export interface NewBaseline {
  location_key: string;
  roots: string[];
  at: string;
  reason: "options" | "access";
}

export interface GrowthReport {
  window_days: number;
  locations: LocationGrowth[];
  new_baselines: NewBaseline[];
}

export interface DiskHealth {
  disk_id: string;
  status: HealthStatus;
  temperature_c: number | null;
  wear_used_pct: number | null;
  available_spare_pct?: number | null;
  data_written_bytes?: number | null;
  power_on_hours: number | null;
  critical_warning: boolean;
  source: string;
  checked_at: string;
}

export type NotificationStatus = "granted" | "denied" | "prompt" | "unknown";

export interface ShortcutStatus {
  supported: boolean;
  registered: boolean;
  chord: string | null;
  error: string | null;
  /** The command to bind in the desktop's own shortcut settings instead. */
  launch_command?: string | null;
}

export interface ShellIntegrationStatus {
  supported: boolean;
  enabled: boolean;
  platform_label: string;
  detail: string;
}

export type CleanupCategory =
  | "developer_artifacts"
  | "caches"
  | "logs"
  | "temp"
  | "ai_tools"
  | "app_leftovers"
  | "system_data"
  | "installers"
  | "old_downloads"
  | "old_files"
  | "duplicates"
  | "structural"
  | "cloud_local_copies"
  | "large_files"
  | "trash"
  | "manual";

export type SafetyLevel = "safe" | "review" | "risky";

export interface CleanupItem {
  node_id: number;
  scan_id: string;
  category: CleanupCategory;
  safety: SafetyLevel;
  name: string;
  path: string;
  path_b64: string;
  size: number;
  allocated: number;
  mtime: number;
  is_dir: boolean;
  file_type: FileType;
  reason: string;
  duplicate?: DuplicateInfo;
}

export interface DuplicateInfo {
  kept_name: string;
  kept_path: string;
  kept_node_id: number;
  kept_allocated: number;
  kept_mtime: number;
  kept_file_type: FileType;
  copies: number;
  kept?: boolean;
}

export type DuplicateKeepRule =
  "oldest" | "newest" | "shortest_path" | "deepest_path" | "highest_resolution";

/** Serde's externally tagged enum: the unit variant is a bare string. */
export type MatchKind =
  | "exact_bytes"
  | { exact_bytes: null }
  | { similar_image: { similarity_pct: number } }
  | { similar_video: { similarity_pct: number } }
  | { similar_audio: { similarity_pct: number } };

export type PerceptualHashAlgorithm = "d_hash" | "p_hash";

export interface SimilarMediaOptions {
  threshold_pct: number;
  algorithm: PerceptualHashAlgorithm;
  include_video: boolean;
  include_audio: boolean;
}

export type DeduplicateMode = "auto" | "clone_or_reflink" | "hardlink";

export interface CleanupFailure {
  path: string;
  message: string;
}

export interface ZeroLossDeduplicateResult {
  replaced: number;
  failed: number;
  bytes_reclaimed: number;
  strategy_used: string;
  errors: CleanupFailure[];
  finished_at: string;
}

export interface DuplicateMember {
  node_id: number;
  path: string;
  path_b64: string;
  name: string;
  allocated: number;
  mtime: number;
  file_type: string;
  dimensions: [number, number] | null;
  kept: boolean;
}

export interface DuplicateGroupDetail {
  group_id: number;
  match_kind: MatchKind;
  members: DuplicateMember[];
  reclaimable_bytes: number;
}

export interface SimilarScanSummary {
  enabled: boolean;
  truncated: boolean;
  canceled: boolean;
  scanned_images: number;
  scanned_videos?: number;
  scanned_audios?: number;
  duration_ms: number;
}

export type DomainKind = "browser" | "messaging" | "ios_backup" | "system_wide";

export type DomainActionKind =
  | "delete_path"
  | "sqlite_vacuum"
  | "elevated_delete"
  | "elevated_journal_vacuum";

export interface DomainItemMetadata {
  browser_name?: string;
  profile_name?: string;
  freelist_bytes?: number;
  device_name?: string;
  product_name?: string;
  ios_version?: string;
  last_backup_date?: string;
  udid?: string;
}

export interface DomainCleanerItem {
  id: string;
  domain: DomainKind;
  group: string;
  label: string;
  detail: string;
  path: string;
  path_b64: string;
  bytes: number;
  safety: SafetyLevel;
  action: DomainActionKind;
  requires_elevation: boolean;
  blocked_by_running_app?: string;
  metadata?: DomainItemMetadata;
  /** `bytes` is the last known size while a background pass measures it. */
  sizes_pending?: boolean;
}

export interface DomainCleanerScan {
  items: DomainCleanerItem[];
  total_bytes: number;
  running_browsers: string[];
  scanned_at: string;
  sizes_pending?: boolean;
}

export interface DomainCleanersUpdated {
  include_system_wide: boolean;
  scan: DomainCleanerScan;
}

export interface DomainCleanSelection {
  path_b64: string;
  action: DomainActionKind;
  domain: DomainKind;
  browser_name?: string | null;
}

export interface DomainCleanResult {
  cleaned: number;
  failed: number;
  bytes_reclaimed: number;
  errors: CleanupFailure[];
  finished_at: string;
}

export interface TrashVolumeSummary {
  volume_id: string;
  volume_name: string;
  mount: string;
  trash_path: string;
  items: number;
  bytes: number;
  restricted: boolean;
  is_external: boolean;
}

export interface TrashEntry {
  name: string;
  path: string;
  path_b64: string;
  original_path?: string;
  volume_mount: string;
  volume_name: string;
  is_dir: boolean;
  bytes: number;
  deleted_at?: number;
  is_external: boolean;
}

export interface TrashOverview {
  supported: boolean;
  total_items: number;
  total_bytes: number;
  restricted: boolean;
  volumes: TrashVolumeSummary[];
  entries: TrashEntry[];
}

export interface TrashRestoreResult {
  restored_path: string;
  bytes: number;
}

export interface ScheduledScanConfig {
  enabled: boolean;
  interval_hours: number;
  roots: string[];
  last_run_at: number | null;
}

export type RuleAction = "trash" | "preview_only";

export interface HygieneRule {
  id: string;
  name: string;
  enabled: boolean;
  folder: string;
  min_age_days: number;
  min_size_mb: number;
  extensions: string[];
  name_pattern: string | null;
  recursive: boolean;
  action: RuleAction;
  last_run_at: number | null;
}

export interface HygieneMatch {
  path: string;
  path_b64: string;
  name: string;
  bytes: number;
  mtime: number;
  age_days: number;
}

export interface HygieneRulePreview {
  rule_id: string;
  rule_name: string;
  folder: string;
  matched_items: HygieneMatch[];
  total_bytes: number;
  truncated: boolean;
}

export interface HygieneRuleRunResult {
  rule_id: string;
  rule_name: string;
  trashed: number;
  skipped: number;
  failed: number;
  bytes: number;
  errors: CleanupFailure[];
  ran_at: string;
}

export interface DuplicateScanResult {
  scan_id: string;
  groups: DuplicateGroupDetail[];
  reclaimed_bytes: number;
  hashed_files: number;
  truncated: boolean;
  similar: SimilarScanSummary;
  duration_ms: number;
}

export type DuplicatePhase = "exact" | "similar";

/** `total` is zero while a phase cannot say how much work remains. */
export interface DuplicateProgressEvent {
  scan_id: string;
  phase: DuplicatePhase;
  done: number;
  total: number;
}

export interface CategorySummary {
  category: CleanupCategory;
  label: string;
  count: number;
  bytes: number;
  safe_bytes: number;
}

export interface CleanupScan {
  scan_id: string;
  categories: CategorySummary[];
  items: CleanupItem[];
  truncated: boolean;
  duplicates_truncated: boolean;
  truncated_categories: CleanupCategory[];
}

/** The last measured reclaimable total, kept between launches. */
export interface CleanupSummaryRecord {
  scan_id: string;
  scope: string[];
  computed_at: string;
  bytes: number;
  items: number;
  categories: CleanupSummaryCategory[];
  duplicates_included: boolean;
}

export interface CleanupSummaryCategory {
  category: CleanupCategory;
  bytes: number;
  items: number;
}

/** What every executed cleanup on this machine adds up to, split by outcome. */
export interface CleanupActivity {
  total_bytes: number;
  total_removed: number;
  /** Bytes moved to the Trash; still on disk until the Trash is emptied. */
  trashed_bytes: number;
  trashed_removed: number;
  deleted_bytes: number;
  deleted_removed: number;
  /** Journal lines written before the mode was recorded. */
  unknown_bytes: number;
  unknown_removed: number;
  session_count: number;
  last_at: string | null;
}

export interface ReceiptCategory {
  category: string;
  bytes: number;
  freed_bytes: number;
  trashed_bytes: number;
  cleaned: number;
  last_at: string | null;
}

export interface RefillCandidate {
  path: string;
  cleaned: number;
  total_bytes: number;
  /** Bytes removed by the second and later cleanups of this path. */
  repeat_bytes: number;
  first_at: string;
  last_at: string;
  /** Median days between cleanups. */
  interval_days: number;
  present_now: boolean;
}

export interface CleanupReceipts {
  entry_count: number;
  first_at: string | null;
  last_at: string | null;
  /** Direct frees plus bytes freed when the Trash was emptied. */
  confirmed_freed_bytes: number;
  direct_freed_bytes: number;
  trash_empty_bytes: number;
  trashed_bytes: number;
  unknown_bytes: number;
  categories: ReceiptCategory[];
  refills: RefillCandidate[];
  refill_bytes: number;
  refill_count: number;
}

export interface CleanupJournalItem {
  path: string;
  category: CleanupCategory | null;
  allocated: number;
}

export interface CleanupJournalEntry {
  at: string;
  scan_id: string;
  mode: "trash" | "permanent" | "trash_empty" | "unknown" | string;
  category?: string | null;
  bytes: number;
  removed: number;
  failed: number;
  items: CleanupJournalItem[];
}

export interface CleanupJournalPage {
  entries: CleanupJournalEntry[];
  total: number;
  has_more: boolean;
}

export interface TrashInfo {
  supported: boolean;
  items: number;
  bytes: number;
  restricted: boolean;
}

export interface TrashEmptyResult {
  removed: number;
  bytes: number;
  finished_at: string;
}

export interface CleanupPlanItem {
  node_id: number;
  path: string;
  path_b64: string;
  resolved_b64?: string;
  category: CleanupCategory;
  safety: SafetyLevel;
  allocated: number;
  is_dir: boolean;
}

export interface CleanupBlockedItem {
  node_id: number;
  path: string;
  reason: string;
}

export interface CleanupPlan {
  token: string;
  scan_id: string;
  items: CleanupPlanItem[];
  total_allocated: number;
  warnings: string[];
  blocked?: CleanupBlockedItem[];
}

export interface CleanupResult {
  token: string;
  removed: number;
  failed: number;
  bytes: number;
  errors: Array<{ path: string; message: string }>;
  finished_at: string;
}

export interface StartupOrphanCleanup extends CleanupResult {
  /** Files moved to the Trash; other removed entries were registry values. */
  trashed: number;
  /** The `.reg` file that restores the removed registry values. */
  backup_path: string | null;
}

export type ArchiveFormat = "zip" | "tar_zst";

export interface ReclaimProgress {
  op_id: string;
  kind: "offload" | "archive" | "evict";
  current_path: string;
  files_done: number;
  files_total: number;
  bytes_done: number;
  bytes_total: number;
  finished: boolean;
  canceled: boolean;
}

export interface ReclaimResult {
  op_id: string;
  bytes_reclaimed: number;
  destination_path: string | null;
  trashed_originals: boolean;
  warnings: string[];
}

export type AppArtifactKind =
  | "bundle"
  | "support"
  | "cache"
  | "container"
  | "preferences"
  | "logs"
  | "saved_state"
  | "launch_agent"
  | "user_data"
  | "other";

export type AppActionMode = "uninstall" | "reset";

export interface AppArtifact {
  path: string;
  path_b64: string;
  kind: AppArtifactKind;
  allocated: number;
  safety: SafetyLevel;
  default_selected: boolean;
  /** Other applications that also keep data in this path. */
  shared_with: string[];
  /** Base64 paths a grouped row stands for; `path` is then a pattern. */
  members?: string[];
  /** The folder could not be read, so `allocated` is not its size. */
  unmeasured?: boolean;
}

export interface InstalledAppRecord {
  /** Bundle identifier, desktop id, or the platform's uninstall key. */
  id: string;
  name: string;
  version: string | null;
  publisher: string | null;
  install_path: string;
  source: string;
  cask_name?: string | null;
  /** Unix seconds, when the platform records it. */
  last_used: number | null;
  bundle_bytes: number;
  data_bytes: number;
  /** Matches left unselected for review; outside the total. */
  review_bytes: number;
  total_bytes: number;
  running: boolean;
  protected: boolean;
  sizes_pending?: boolean;
  artifacts: AppArtifact[];
}

export interface AppPlanItem {
  path: string;
  path_b64: string;
  kind: AppArtifactKind;
  safety: SafetyLevel;
  allocated: number;
  members?: string[];
  /** The folder could not be read, so `allocated` is not its size. */
  unmeasured?: boolean;
}

export interface AppActionPlan {
  token: string;
  app_id: string;
  mode: AppActionMode;
  items: AppPlanItem[];
  total_allocated: number;
  warnings: string[];
}

export interface OrphanedLeftoverItem {
  path: string;
  path_b64: string;
  location: string;
  allocated: number;
}

export interface OrphanedLeftoverGroup {
  id: string;
  name: string;
  total_bytes: number;
  items: OrphanedLeftoverItem[];
}

export type SystemExtensionKind =
  | "login_item"
  | "launch_agent"
  | "launch_daemon"
  | "safari_extension"
  | "quick_look_extension"
  | "finder_extension"
  | "spotlight_extension"
  | "audio_plugin"
  | "preference_pane"
  | "app_extension";

export interface SystemExtensionItem {
  id: string;
  name: string;
  kind: SystemExtensionKind;
  scope: string;
  enabled: boolean;
  toggleable: boolean;
  removable: boolean;
  path?: string | null;
  detail?: string | null;
  bundle_id?: string | null;
}

export interface AppLocalizationItem {
  code: string;
  path: string;
  bytes: number;
  protected: boolean;
}

export interface AppSpaceToolsReport {
  app_id: string;
  app_name: string;
  host_arch: string;
  universal_binaries: number;
  universal_reclaimable_bytes: number;
  code_signature_warning: string;
  localizations: AppLocalizationItem[];
  localizations_reclaimable_bytes: number;
}

export interface SpaceToolResult {
  processed: number;
  failed: number;
  bytes_reclaimed: number;
  errors: string[];
}

export interface SmartDeleteEvent {
  app_id: string;
  app_name: string;
  trashed_path: string;
  artifact_count: number;
  total_bytes: number;
}

export interface HistoryEntry extends SnapshotMeta {
  /** True while this run is loaded in memory and can be opened directly. */
  available: boolean;
}

/** One recorded path whose size differs between two runs. */
export interface CatalogChange {
  path: string;
  base_allocated: number;
  target_allocated: number;
  delta: number;
}

export interface TypeChange {
  file_type: FileType;
  base_bytes: number;
  target_bytes: number;
  delta: number;
  base_files: number;
  target_files: number;
}

export interface HistoryComparison {
  base_id: string;
  target_id: string;
  base_created_at: string;
  target_created_at: string;
  base_roots: string[];
  target_roots: string[];
  base_totals: SnapshotTotals;
  target_totals: SnapshotTotals;
  net_allocated: number;
  net_logical: number;
  file_delta: number;
  dir_delta: number;
  base_duration_ms: number;
  target_duration_ms: number;
  scope_mismatch: boolean;
  options_mismatch: boolean;
  coverage_mismatch: boolean;
  base_coverage: CoverageSummary;
  target_coverage: CoverageSummary;
  base_available: boolean;
  target_available: boolean;
  /** False when a run was recorded without a catalog, so the rows are empty. */
  detail_recorded: boolean;
  exact_tree_diff?: boolean;
  folder_changes: CatalogChange[];
  file_changes: CatalogChange[];
  type_changes: TypeChange[];
}

export type ExportFormat = "csv" | "json" | "markdown";

export interface ExportOptions {
  format: ExportFormat;
  focus_id?: number | null;
  max_depth?: number;
  max_rows?: number;
}

export interface ExportStats {
  rows: number;
  bytes_written: number;
  format: ExportFormat;
  path: string;
}

export type IndexLiveState = "off" | "watching" | "syncing" | "out_of_sync";

export interface IndexStatus {
  state: "empty" | "building" | "ready" | "error" | "canceled" | string;
  enabled: boolean;
  built_at: string | null;
  updated_at?: string | null;
  live_state?: IndexLiveState;
  roots: RootCoverage[];
  totals: SnapshotTotals | null;
  progress: ScanProgress | null;
  error: string | null;
}

export interface UpdateInfo {
  current_version: string;
  version: string;
  date: string | null;
  body: string | null;
}

export interface SshStartSource {
  kind: "ssh";
  host: string;
  port: number;
  user: string;
  root: string;
  method: SshAuthMethod;
  path?: string;
  passphrase?: string;
  password?: string;
}

export interface CloudStartSource {
  kind: "cloud";
  remote: string;
  path: string;
  provider?: string | null;
}

export type StartSource = SshStartSource | CloudStartSource;

export interface StartScanRequest {
  roots: string[];
  include_hidden?: boolean;
  cross_filesystems?: boolean;
  exclude_patterns?: string[];
  live_updates?: boolean;
  privileged?: boolean;
  save?: boolean;
  source?: StartSource;
}

export interface SshTestRequest {
  host: string;
  port: number;
  user: string;
  root: string;
  method: SshAuthMethod;
  path?: string;
  passphrase?: string;
  password?: string;
}

export type SshProbeResponse =
  | {
      status: "ok";
      home_dir: string;
      resolved_root: string;
      banner: string | null;
    }
  | {
      status: "host_key_unknown";
      token: string;
      host: string;
      port: number;
      algorithm: string;
      fingerprint: string;
      public_key: string;
    }
  | {
      status: "host_key_mismatch";
      host: string;
      port: number;
      presented: string;
      presented_fingerprint: string;
      expected: string[];
    }
  | { status: "passphrase_required" }
  | { status: "auth_failed"; message: string }
  | { status: "unreachable"; message: string }
  | { status: "no_sftp"; message: string };

export interface SshDir {
  name: string;
  path: string;
}

export interface SshDirsResponse {
  path: string;
  dirs: SshDir[];
}

export interface CloudRemote {
  name: string;
  provider: string;
  description: string | null;
}

export interface CloudDir {
  name: string;
  path: string;
  is_bucket: boolean;
}

export interface LocalSync {
  name: string;
  provider: string;
  path: string;
}

export interface CloudStatus {
  installed: boolean;
  version: string | null;
  path: string | null;
  config_path: string | null;
  remotes: CloudRemote[];
  local_sync: LocalSync[];
  error: string | null;
}

export interface CloudConnectEvent {
  provider: string;
  state: "starting" | "authorizing" | "finished" | "failed" | "canceled";
  remote: string;
  url: string | null;
  message: string | null;
}

export type DebloatRisk = "low" | "medium" | "high";
export type DebloatPresetTier = "essential" | "balanced" | "aggressive";
export type DebloatRestart = "none" | "explorer" | "log_out" | "restart";
export type DebloatRecordStatus =
  "completed" | "partial" | "failed" | "preview";
export type DebloatItemStatus =
  "changed" | "already" | "failed" | "skipped" | "preview";
export type DebloatHistoryKind = "apply" | "restore" | "restore_all";

export interface DebloatCapability {
  id: string;
  label: string;
  available: boolean;
  detail: string;
  protected: boolean;
}

export interface DebloatOsInfo {
  platform: "macos" | "windows" | "linux" | "unsupported";
  supported: boolean;
  name: string;
  version: string;
  build: string;
  arch: string;
  note: string | null;
  capabilities: DebloatCapability[];
}

export interface DebloatTweak {
  id: string;
  category: string;
  name: string;
  summary: string;
  description: string;
  benefit: string;
  side_effect: string;
  risk: DebloatRisk;
  preset: DebloatPresetTier | null;
  consent_required: boolean;
  requires_admin: boolean;
  restart: DebloatRestart;
  available: boolean;
  unavailable_reason: string | null;
  enabled: boolean | null;
  partial: boolean;
  state_label: string;
  can_enable: boolean;
  can_disable: boolean;
  enable_blocked_reason: string | null;
  managed: boolean;
  apply_enables?: boolean;
  drifted?: boolean;
  desired_enabled?: boolean | null;
  targets?: string[];
}

export interface DebloatCategory {
  id: string;
  label: string;
  description: string;
  total: number;
  available: number;
  disabled: number;
}

export interface DebloatPreset {
  id: DebloatPresetTier;
  label: string;
  description: string;
  tweak_ids: string[];
  available_count: number;
}

export interface DebloatCounts {
  total: number;
  available: number;
  enabled: number;
  disabled: number;
  disabled_managed: number;
  disabled_preexisting: number;
  recommended: number;
  high_risk: number;
  requires_admin: number;
  restart_required: number;
  managed: number;
  drifted?: number;
}

export interface DebloatBaselineView {
  tweak_id: string;
  name: string;
  captured_at: string;
}

/** The catalog definition stored with a history item, not its live view. */
export interface DebloatCatalogTweak {
  id: string;
  platform: "macos" | "windows" | "linux" | "unsupported";
  category: string;
  name: string;
  summary: string;
  description: string;
  benefit: string;
  side_effect: string;
  risk: DebloatRisk;
  preset: DebloatPresetTier | null;
  consent_required: boolean;
  requires_admin: boolean;
  restart: DebloatRestart;
  min_version: number | null;
  max_version: number | null;
  operation: unknown;
}

export interface DebloatHistoryItem {
  tweak_id: string;
  name: string;
  category: string;
  risk: DebloatRisk;
  before_label: string;
  after_label: string;
  status: DebloatItemStatus;
  message: string;
  tweak: DebloatCatalogTweak;
  before_state: unknown;
  after_state: unknown | null;
}

export interface DebloatHistoryRecord {
  id: string;
  kind: DebloatHistoryKind;
  started_at: string;
  finished_at: string;
  platform: "macos" | "windows" | "linux" | "unsupported";
  os_name: string;
  dry_run: boolean;
  status: DebloatRecordStatus;
  items: DebloatHistoryItem[];
  warnings: string[];
  requires_restart: DebloatRestart;
  requested: number;
}

export interface DebloatOverview {
  os: DebloatOsInfo;
  categories: DebloatCategory[];
  tweaks: DebloatTweak[];
  presets: DebloatPreset[];
  counts: DebloatCounts;
  baseline: DebloatBaselineView[];
  history: DebloatHistoryRecord[];
  generated_at: string;
}

export type StartupKind =
  | "mac_launch_agent"
  | "mac_launch_daemon"
  | "mac_login_item"
  | "windows_run_key"
  | "windows_startup_folder"
  | "windows_scheduled_task"
  | "windows_packaged_app"
  | "linux_autostart"
  | "linux_user_systemd";

export type StartupScope = "user" | "system";

export interface StartupItem {
  id: string;
  label: string;
  app_name: string | null;
  kind: StartupKind;
  scope: StartupScope;
  enabled: boolean;
  orphaned: boolean;
  requires_admin: boolean;
  definition_path: string;
  executable_path: string | null;
  run_at_load: boolean;
  keep_alive: boolean;
}

export interface StartupChangeRequest {
  id: string;
  enabled: boolean;
}

export interface StartupPlanItem {
  id: string;
  label: string;
  app_name: string | null;
  kind: StartupKind;
  scope: StartupScope;
  current_enabled: boolean;
  desired_enabled: boolean;
  requires_admin: boolean;
  definition_path: string;
  action_summary: string;
}

export interface StartupPlan {
  token: string;
  items: StartupPlanItem[];
  requires_admin: boolean;
}

export interface DebloatPlanItem {
  tweak: DebloatTweak;
  from_enabled: boolean;
  to_enabled: boolean;
  before_label: string;
  after_label: string;
  skipped: boolean;
  blocked_reason: string | null;
}

export interface DebloatPlan {
  token: string;
  platform: "macos" | "windows" | "linux" | "unsupported";
  os_name: string;
  changes: DebloatPlanItem[];
  skipped: DebloatPlanItem[];
  requires_admin: boolean;
  requires_consent: boolean;
  restart: DebloatRestart;
  warnings: string[];
  dry_run: boolean;
  generated_at: string;
}

export interface DebloatChangeRequest {
  id: string;
  enabled: boolean;
}

export interface DebloatProgressEvent {
  run_id: string;
  kind: DebloatHistoryKind;
  index: number;
  total: number;
  tweak_id: string;
  name: string;
  status: string;
  message: string;
}

export type RuntimeKind =
  | "ollama"
  | "lm_studio"
  | "hugging_face"
  | "comfy_ui"
  | "local_ai"
  | "docker"
  | "podman"
  | "orb_stack"
  | "colima"
  | "lima"
  | "rancher_desktop"
  | "wsl2"
  | "xcode"
  | "package_manager";

export type RuntimeStatus = "ready" | "daemon_stopped" | "timed_out" | "failed";

export type RuntimeItemKind =
  | "model"
  | "dataset"
  | "ai_engine"
  | "build_cache"
  | "images"
  | "dangling_images"
  | "image_item"
  | "containers"
  | "container_item"
  | "volumes"
  | "volume_item"
  | "vm_disk"
  | "unavailable_simulators"
  | "simulator_runtime"
  | "simulator_device"
  | "simulator_caches"
  | "xcode_previews"
  | "derived_data"
  | "device_support"
  | "archives"
  | "xcode_cache"
  | "package_cache"
  | "orphaned_blobs";

export type ProjectArtifactKind =
  | "node_modules"
  | "rust_target"
  | "python_venv"
  | "next_build"
  | "gradle_build";

export interface ProjectArtifact {
  id: string;
  kind: ProjectArtifactKind;
  project_name: string;
  project_path: string;
  artifact_name: string;
  artifact_path: string;
  path_b64: string;
  bytes: number;
  project_mtime: number;
}

export interface ProjectSweepProgress {
  phase: "walking" | "sizing";
  current_path: string;
  dirs_visited: number;
  artifacts_found: number;
  artifacts_sized: number;
  total_bytes: number;
  roots_done: number;
  roots_total: number;
  elapsed_ms: number;
}

export interface ProjectSweepResult {
  roots: string[];
  artifacts: ProjectArtifact[];
  total_bytes: number;
  truncated: boolean;
  canceled?: boolean;
  scanned_at: string;
}

export interface RuntimeItem {
  id: string;
  runtime: RuntimeKind;
  kind: RuntimeItemKind;
  name: string;
  detail: string | null;
  bytes: number;
  measuring: boolean;
  shared_bytes: number;
  count: number | null;
  mtime: number | null;
  safety: SafetyLevel;
  default_selected: boolean;
  command: string[] | null;
  path: string | null;
  requires_daemon: boolean;
  in_use: boolean;
}

export interface RuntimeGroup {
  runtime: RuntimeKind;
  status: RuntimeStatus;
  location: string | null;
  total_bytes: number;
  items: RuntimeItem[];
}

export interface RuntimePlanStep {
  id: string;
  runtime: RuntimeKind;
  kind: RuntimeItemKind;
  name: string;
  bytes: number;
  safety: SafetyLevel;
  command: string[] | null;
  paths: string[];
}

export interface RuntimePlan {
  token: string;
  steps: RuntimePlanStep[];
  total_bytes: number;
  warnings: string[];
}

export interface RuntimeProgress {
  token: string;
  index: number;
  total: number;
  id: string;
  phase: "started" | "finished";
  ok: boolean | null;
}

export interface RuntimeStepResult {
  id: string;
  ok: boolean;
  bytes: number;
  trashed: boolean;
  message: string | null;
  output?: string | null;
}

export interface RuntimeExecuteResult {
  token: string;
  steps: RuntimeStepResult[];
  bytes: number;
  trashed_bytes: number;
  removed: number;
  failed: number;
  finished_at: string;
}

export interface QuickSearchState {
  visible: boolean;
  /** The tallest the panel may grow on its screen, in CSS pixels. */
  max_height: number;
}

/** One status reading; rates need a second sample before they are ready. */
export type Reading<T> =
  | { state: "measuring" }
  | { state: "ready"; value: T }
  | { state: "unavailable" };

export type MemoryPressure = "normal" | "elevated" | "high";

export interface ProcessorUse {
  /** Share of the whole processor, from 0 to 1. */
  usage: number;
  cores: number;
  physical_cores: number | null;
  per_core: number[];
  frequency_mhz: number | null;
  load_average: [number, number, number] | null;
  name: string;
}

export interface MemoryUse {
  used_bytes: number;
  available_bytes: number;
  free_bytes: number;
  total_bytes: number;
  swap_used_bytes: number;
  swap_total_bytes: number;
  pressure: MemoryPressure;
}

export type ConnectionKind = "wifi" | "ethernet" | "other";

export interface NetworkRate {
  received_per_second: number;
  sent_per_second: number;
  total_received_bytes: number;
  total_sent_bytes: number;
  active_interface: string | null;
  connection_kind: ConnectionKind;
  ipv4: string | null;
  proxy: string | null;
}

export interface FanSpeed {
  /** Zero is a stopped fan, not a missing reading. */
  rpm: number;
  max_rpm: number | null;
}

export interface ProcessChild {
  pid: number;
  name: string;
  usage: number;
  memory_bytes: number;
  exe_path: string | null;
}

export interface ProcessEntry {
  pid: number;
  name: string;
  app_path: string | null;
  exe_path: string | null;
  usage: number;
  memory_bytes: number;
  power_impact: number;
  disk_read_bytes_per_sec: number;
  disk_write_bytes_per_sec: number;
  process_count: number;
  children: ProcessChild[];
}

export interface ProcessList {
  entries: ProcessEntry[];
  by_memory: ProcessEntry[];
  by_power: ProcessEntry[];
  total_apps: number;
  partial: boolean;
}

export type StatusProblem =
  | {
      kind: "low_disk";
      volume_id: string;
      name: string;
      available_bytes: number;
    }
  | { kind: "low_memory"; available_bytes: number }
  | { kind: "busy_processor"; usage: number };

export interface SystemInfo {
  os_version: string | null;
  model_identifier: string | null;
  host_name: string | null;
  gpu_name: string | null;
  gpu_cores: number | null;
}

/** A card is null when this computer has no such sensor. */
export interface LiveStatus {
  processor: Reading<ProcessorUse>;
  memory: Reading<MemoryUse>;
  network: Reading<NetworkRate>;
  uptime_seconds: number | null;
  system_info?: SystemInfo;
  graphics: Reading<number> | null;
  temperature: {
    processor: Reading<number> | null;
    graphics: Reading<number> | null;
  } | null;
  fans: Reading<FanSpeed[]> | null;
  processes: Reading<ProcessList>;
  problems: StatusProblem[];
}

export interface BatteryStatus {
  level: number;
  state: "charging" | "discharging" | "plugged_in";
  cycle_count: number | null;
  health: number | null;
  full_charge_mah: number | null;
  design_capacity_mah: number | null;
  temperature_c: number | null;
  voltage_v: number | null;
  amperage_a: number | null;
  power_watts: number | null;
  adapter_watts: number | null;
  time_remaining_minutes: number | null;
}

export interface StorageStatus {
  disk: Reading<{
    volume_id: string;
    name: string;
    mount: string;
    file_system: string;
    kind: string;
    available_bytes: number;
    total_bytes: number;
    purgeable_bytes: number | null;
  }>;
  battery: Reading<BatteryStatus> | null;
  problems: StatusProblem[];
}
