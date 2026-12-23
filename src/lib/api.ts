import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AccessStatus,
  AppInfo,
  ChildrenPage,
  CoverageReport,
  DiskHealth,
  LayoutResponse,
  NodeSummary,
  NotificationStatus,
  ScanSummary,
  Settings,
  SortKey,
  SnapshotMeta,
  StartScanRequest,
  SshDirsResponse,
  SshProbeResponse,
  SshTestRequest,
  VolumeInfo,
  VolumeSpaceDetails,
} from "./types";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function invoke<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<T> {
  if (!isTauri()) {
    throw new Error(
      "The DustBunny backend is not available in this browser preview. Start the desktop app with `pnpm tauri:dev`.",
    );
  }
  return tauriInvoke<T>(command, args);
}

/** Outside the desktop app no backend can emit, so subscribing is a no-op. */
function listenEvent<T>(
  name: string,
  handler: (payload: T) => void,
): Promise<() => void> {
  if (!isTauri()) return Promise.resolve(() => {});
  return listen<T>(name, (event) => handler(event.payload));
}

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  startupConsume: () =>
    invoke<import("./types").StartupLaunch>("startup_consume"),
  accessStatus: () => invoke<AccessStatus>("access_status"),
  openPrivacySettings: () => invoke<void>("open_privacy_settings"),
  relaunch: () => invoke<void>("app_relaunch"),
  volumes: () => invoke<VolumeInfo[]>("volumes_list"),
  spaceForecasts: () =>
    invoke<import("./types").SpaceForecast[]>("space_forecasts"),
  growthReport: (windowDays = 7) =>
    invoke<import("./types").GrowthReport>("growth_report", { windowDays }),
  disksHealth: () => invoke<DiskHealth[]>("disks_health"),
  pickFolder: (title?: string) =>
    invoke<string | null>("pick_folder", { title }),
  pickFile: (title?: string) => invoke<string | null>("pick_file", { title }),
  pickSaveFile: (title?: string, defaultName?: string, extension?: string) =>
    invoke<string | null>("pick_save_file", {
      title,
      defaultName,
      extension,
    }),
  openUrl: (url: string) => invoke<void>("url_open", { url }),
  sshTest: (request: SshTestRequest) =>
    invoke<SshProbeResponse>("remote_ssh_test", { request }),
  sshTrust: (token: string) => invoke<void>("remote_ssh_trust", { token }),
  sshDirs: (request: SshTestRequest, path: string) =>
    invoke<SshDirsResponse>("remote_ssh_dirs", {
      request: { ...request, directory: path },
    }),
  cloudStatus: () =>
    invoke<import("./types").CloudStatus>("remote_cloud_status"),
  cloudBrowse: (remote: string, path: string) =>
    invoke<import("./types").CloudDir[]>("remote_cloud_browse", {
      remote,
      path,
    }),
  cloudConnect: (provider: string) =>
    invoke<{ started: boolean; remote: string }>("remote_cloud_connect", {
      provider,
    }),
  cloudConnectCancel: () => invoke<boolean>("remote_cloud_connect_cancel"),
  startScan: (request: StartScanRequest) =>
    invoke<ScanSummary>("scan_start", { request }),
  scanGet: (scanId: string) => invoke<ScanSummary>("scan_get", { scanId }),
  scansRunning: () => invoke<ScanSummary[]>("scans_running"),
  scanCancel: (scanId: string) => invoke<boolean>("scan_cancel", { scanId }),
  releaseScan: (scanId: string) => invoke<boolean>("scan_release", { scanId }),
  scanSetLive: (scanId: string, enabled: boolean) =>
    invoke<ScanSummary>("scan_set_live", { scanId, enabled }),
  scanLayout: (
    scanId: string,
    focus: number | null,
    depth: number,
    maxChildren: number,
    metric: string,
    extFilter?: string | null,
    groupBy?: "extension" | null,
  ) =>
    invoke<LayoutResponse>("scan_get_layout", {
      scanId,
      focus,
      depth,
      maxChildren,
      metric,
      ...(extFilter !== undefined && extFilter !== null ? { extFilter } : {}),
      ...(groupBy ? { groupBy } : {}),
    }),
  scanExtensions: (
    scanId: string,
    focus: number | null,
    metric: string,
    limit = 200,
  ) =>
    invoke<import("./types").ExtensionBreakdown>("scan_get_extensions", {
      scanId,
      focus,
      metric,
      limit,
    }),
  scanExtensionFiles: (
    scanId: string,
    focus: number | null,
    ext: string,
    sort: "size" | "name" | "mtime",
    metric: string,
    offset = 0,
    limit = 100,
    filter = "",
  ) =>
    invoke<import("./types").ExtensionFilesPage>("scan_get_extension_files", {
      scanId,
      focus,
      ext,
      sort,
      metric,
      offset,
      limit,
      filter,
    }),
  scanChildren: (
    scanId: string,
    node: number,
    sort: SortKey,
    offset: number,
    limit: number,
    filter = "",
  ) =>
    invoke<ChildrenPage>("scan_get_children", {
      scanId,
      node,
      sort,
      offset,
      limit,
      filter,
    }),
  scanChildrenFiltered: (
    scanId: string,
    node: number,
    clauses: import("./types").ScanFilterClause[],
    metric: import("./types").ChartMetric,
    sort: SortKey,
    offset: number,
    limit: number,
  ) =>
    invoke<ChildrenPage>("scan_children_filtered", {
      scanId,
      node,
      clauses,
      metric,
      sort,
      offset,
      limit,
    }),
  scanNode: (scanId: string, node: number) =>
    invoke<NodeSummary>("scan_get_node", { scanId, node }),
  scanExport: (
    scanId: string,
    destPath: string,
    options: import("./types").ExportOptions,
  ) =>
    invoke<import("./types").ExportStats>("scan_export", {
      scanId,
      destPath,
      options,
    }),
  cleanupExport: (
    scanId: string,
    destPath: string,
    format: import("./types").ExportFormat,
  ) =>
    invoke<import("./types").ExportStats>("cleanup_export", {
      scanId,
      destPath,
      format,
    }),
  comparisonExport: (
    baseId: string,
    targetId: string,
    destPath: string,
    format: import("./types").ExportFormat,
  ) =>
    invoke<import("./types").ExportStats>("comparison_export", {
      baseId,
      targetId,
      destPath,
      format,
    }),
  exportChartPng: (destPath: string, pngBase64: string) =>
    invoke<number>("export_chart_png", { destPath, pngBase64 }),
  scanFilter: (
    scanId: string,
    node: number,
    clauses: import("./types").ScanFilterClause[],
    metric: import("./types").ChartMetric,
    limit?: number,
  ) =>
    invoke<import("./types").ScanFilterResponse>("scan_filter", {
      scanId,
      node,
      clauses,
      metric,
      limit,
    }),
  searchScan: (scanId: string, query: string, limit = 100) =>
    invoke<import("./types").SearchResponse>("search_scan", {
      scanId,
      query,
      limit,
    }),
  indexStatus: () => invoke<import("./types").IndexStatus>("index_status"),
  indexBuild: (roots?: string[]) =>
    invoke<import("./types").IndexStatus>("index_build", {
      request: { roots },
    }),
  indexCancel: () => invoke<boolean>("index_cancel"),
  indexClear: () => invoke<import("./types").IndexStatus>("index_clear"),
  indexSearch: (query: string, limit = 100) =>
    invoke<import("./types").SearchResponse>("index_search", { query, limit }),
  cleanupScan: (scanId: string) =>
    invoke<import("./types").CleanupScan>("cleanup_scan", { scanId }),
  cleanupLastSummary: () =>
    invoke<import("./types").CleanupSummaryRecord | null>(
      "cleanup_last_summary",
    ),
  cleanupActivity: (roots?: readonly string[]) =>
    invoke<import("./types").CleanupActivity>("cleanup_activity", {
      ...(roots?.length ? { roots } : {}),
    }),
  cleanupReceipts: (roots?: readonly string[]) =>
    invoke<import("./types").CleanupReceipts>("cleanup_receipts", {
      ...(roots?.length ? { roots } : {}),
    }),
  cleanupJournal: (offset = 0, limit = 30, roots?: readonly string[]) =>
    invoke<import("./types").CleanupJournalPage>("cleanup_journal", {
      offset,
      limit,
      ...(roots?.length ? { roots } : {}),
    }),
  cleanupJournalExport: (
    destPath: string,
    format: import("./types").ExportFormat,
    roots?: readonly string[],
  ) =>
    invoke<import("./types").ExportStats>("cleanup_journal_export", {
      destPath,
      format,
      ...(roots?.length ? { roots } : {}),
    }),
  cleanupIgnoreAdd: (path: string) =>
    invoke<Settings>("cleanup_ignore_add", { path }),
  cleanupIgnoreRemove: (path: string) =>
    invoke<Settings>("cleanup_ignore_remove", { path }),
  cleanupPreview: (
    scanId: string,
    items: Array<{
      node_id: number;
      category: import("./types").CleanupCategory;
      safety: import("./types").SafetyLevel;
    }>,
  ) =>
    invoke<import("./types").CleanupPlan>("cleanup_preview", {
      request: { scan_id: scanId, items },
    }),
  cleanupExecute: (
    token: string,
    mode: "trash" | "permanent",
    confirmed: boolean,
  ) =>
    invoke<import("./types").CleanupResult>("cleanup_execute", {
      request: { token, mode, confirmed },
    }),
  reclaimOffload: (
    scanId: string,
    nodeIds: number[],
    destDir: string,
    trashOriginals: boolean,
  ) =>
    invoke<import("./types").ReclaimResult>("reclaim_offload", {
      scanId,
      nodeIds,
      destDir,
      trashOriginals,
    }),
  reclaimArchive: (
    scanId: string,
    nodeIds: number[],
    destPath: string,
    format: import("./types").ArchiveFormat,
    trashOriginals: boolean,
  ) =>
    invoke<import("./types").ReclaimResult>("reclaim_archive", {
      scanId,
      nodeIds,
      destPath,
      format,
      trashOriginals,
    }),
  reclaimEvictCloud: (scanId: string, nodeIds: number[]) =>
    invoke<import("./types").ReclaimResult>("reclaim_evict_cloud", {
      scanId,
      nodeIds,
    }),
  reclaimCancel: (opId: string) => invoke<boolean>("reclaim_cancel", { opId }),
  duplicatesScan: (
    scanId: string,
    includeSimilar: boolean,
    keepRule: import("./types").DuplicateKeepRule,
    preferFolder: string | null,
    similarOptions?: import("./types").SimilarMediaOptions,
  ) =>
    invoke<import("./types").DuplicateScanResult>("duplicates_scan", {
      scanId,
      includeSimilar,
      keepRule,
      preferFolder,
      ...(similarOptions ? { similarOptions } : {}),
    }),
  duplicatesApplyRule: (
    scanId: string,
    keepRule: import("./types").DuplicateKeepRule,
    preferFolder: string | null,
  ) =>
    invoke<import("./types").DuplicateScanResult>("duplicates_apply_rule", {
      scanId,
      keepRule,
      preferFolder,
    }),
  duplicatesCached: (scanId: string) =>
    invoke<import("./types").DuplicateScanResult | null>("duplicates_cached", {
      scanId,
    }),
  duplicatesCancel: (scanId: string) =>
    invoke<void>("duplicates_cancel", { scanId }),
  duplicatesDeduplicateZeroLoss: (
    scanId: string,
    keptPathB64: string,
    targetPathB64s: string[],
    mode: import("./types").DeduplicateMode = "auto",
  ) =>
    invoke<import("./types").ZeroLossDeduplicateResult>(
      "duplicates_deduplicate_zero_loss",
      {
        scanId,
        keptPathB64,
        targetPathB64s,
        mode,
      },
    ),
  domainCleanersScan: (includeSystemWide = false, force = false) =>
    invoke<import("./types").DomainCleanerScan>("domain_cleaners_scan", {
      includeSystemWide,
      force,
    }),
  domainCleanersExecute: (
    selections: import("./types").DomainCleanSelection[],
    permanent: boolean,
    confirmed: boolean,
  ) =>
    invoke<import("./types").DomainCleanResult>("domain_cleaners_execute", {
      selections,
      permanent,
      confirmed,
    }),
  hygieneRulePreview: (rule: import("./types").HygieneRule) =>
    invoke<import("./types").HygieneRulePreview>("hygiene_rule_preview", {
      rule,
    }),
  hygieneRuleRun: (rule: import("./types").HygieneRule, dryRun: boolean) =>
    invoke<import("./types").HygieneRuleRunResult>("hygiene_rule_run", {
      rule,
      dryRun,
    }),
  scheduledScanRunNow: () =>
    invoke<import("./types").SnapshotMeta>("scheduled_scan_run_now"),
  mediaThumbnail: (pathB64: string, maxPx: number) =>
    invoke<string>("media_thumbnail", { pathB64, maxPx }),
  appsList: (force = false) =>
    invoke<import("./types").InstalledAppRecord[]>("apps_list", { force }),
  appsIcon: (appId: string, sizePx = 64) =>
    invoke<string | null>("apps_icon", { appId, sizePx }),
  appsPlan: (
    appId: string,
    mode: import("./types").AppActionMode,
    selectedPathsB64: string[],
  ) =>
    invoke<import("./types").AppActionPlan>("apps_plan", {
      appId,
      mode,
      selectedPathsB64,
    }),
  appsExecute: (
    planToken: string,
    mode: import("./types").DeleteMode,
    confirmed: boolean,
  ) =>
    invoke<import("./types").CleanupResult>("apps_execute", {
      planToken,
      mode,
      confirmed,
    }),
  appsExecuteBatch: (
    planTokens: string[],
    mode: import("./types").DeleteMode,
    confirmed: boolean,
  ) =>
    invoke<import("./types").CleanupResult>("apps_execute_batch", {
      planTokens,
      mode,
      confirmed,
    }),
  appsQuit: (appId: string) =>
    invoke<import("./types").InstalledAppRecord>("apps_quit", { appId }),
  appsUninstallCask: (appId: string) =>
    invoke<string>("apps_uninstall_cask", { appId }),
  appsOrphanedLeftovers: () =>
    invoke<import("./types").OrphanedLeftoverGroup[]>(
      "apps_orphaned_leftovers",
    ),
  appsCleanOrphanedLeftovers: (
    paths: string[],
    mode: import("./types").DeleteMode,
    confirmed: boolean,
  ) =>
    invoke<import("./types").CleanupResult>("apps_clean_orphaned_leftovers", {
      paths,
      mode,
      confirmed,
    }),
  appsExtensionsList: () =>
    invoke<import("./types").SystemExtensionItem[]>("apps_extensions_list"),
  appsLoginItemsList: () =>
    invoke<import("./types").SystemExtensionItem[]>("apps_login_items_list"),
  appsExtensionToggle: (id: string, enabled: boolean) =>
    invoke<void>("apps_extension_toggle", { id, enabled }),
  appsExtensionRemove: (
    path: string,
    mode: import("./types").DeleteMode,
    confirmed: boolean,
  ) =>
    invoke<import("./types").CleanupResult>("apps_extension_remove", {
      path,
      mode,
      confirmed,
    }),
  appsSpaceToolsInspect: (appId: string) =>
    invoke<import("./types").AppSpaceToolsReport>("apps_space_tools_inspect", {
      appId,
    }),
  appsThinBinaries: (appId: string, keepArch: string, confirmed: boolean) =>
    invoke<import("./types").SpaceToolResult>("apps_thin_binaries", {
      appId,
      keepArch,
      confirmed,
    }),
  appsStripLocalizations: (
    appId: string,
    keepCodes: string[],
    mode: import("./types").DeleteMode,
    confirmed: boolean,
  ) =>
    invoke<import("./types").SpaceToolResult>("apps_strip_localizations", {
      appId,
      keepCodes,
      mode,
      confirmed,
    }),
  systemStatusLive: (session: string) =>
    invoke<import("./types").LiveStatus | null>("system_status_live", {
      session,
    }),
  systemStatusStorage: (session: string) =>
    invoke<import("./types").StorageStatus | null>("system_status_storage", {
      session,
    }),
  systemStatusRelease: (session: string) =>
    invoke<void>("system_status_release", { session }),
  systemStatusAppIcon: (path: string, sizePx = 48) =>
    invoke<string | null>("system_status_app_icon", { path, sizePx }),
  systemStatusTerminate: (pids: number[], force: boolean) =>
    invoke<number>("system_status_terminate", { pids, force }),
  runtimesProbe: (force = false) =>
    invoke<import("./types").RuntimeGroup[]>("runtimes_probe", { force }),
  runtimesPlan: (itemIds: string[]) =>
    invoke<import("./types").RuntimePlan>("runtimes_plan", { itemIds }),
  runtimesExecute: (
    planToken: string,
    mode?: import("./types").DeleteMode,
    confirmed?: boolean,
  ) =>
    invoke<import("./types").RuntimeExecuteResult>("runtimes_execute", {
      planToken,
      ...(mode !== undefined ? { mode } : {}),
      ...(confirmed !== undefined ? { confirmed } : {}),
    }),
  runtimesSweepProjects: (roots?: string[] | null) =>
    invoke<import("./types").ProjectSweepResult>("runtimes_sweep_projects", {
      roots: roots ?? null,
    }),
  runtimesCancelProjectSweep: () =>
    invoke<boolean>("runtimes_cancel_project_sweep"),
  runtimesCleanProjectArtifacts: (
    paths: string[],
    mode: import("./types").DeleteMode,
    confirmed: boolean,
  ) =>
    invoke<import("./types").CleanupResult>(
      "runtimes_clean_project_artifacts",
      {
        paths,
        mode,
        confirmed,
      },
    ),
  coverage: (scanId: string) =>
    invoke<CoverageReport>("coverage_get", { scanId }),
  snapshotsList: (mount: string) =>
    invoke<VolumeSpaceDetails>("snapshots_list", { mount }),
  snapshotDelete: (mount: string, snapshotId: string) =>
    invoke<VolumeSpaceDetails>("snapshot_delete", { mount, snapshotId }),
  snapshotsThin: (mount: string, targetBytes: number) =>
    invoke<VolumeSpaceDetails>("snapshots_thin", { mount, targetBytes }),
  historyList: () => invoke<import("./types").HistoryEntry[]>("history_list"),
  historyDelete: (scanId: string) => invoke<void>("history_delete", { scanId }),
  historyDeleteLocation: (roots: string[]) =>
    invoke<number>("history_delete_location", { roots }),
  historyClear: () => invoke<number>("history_clear"),
  historyPin: (scanId: string, pinned: boolean) =>
    invoke<SnapshotMeta>("history_pin", { scanId, pinned }),
  historyCompare: (baseId: string, targetId: string) =>
    invoke<import("./types").HistoryComparison>("history_compare", {
      baseId,
      targetId,
    }),
  settingsGet: () => invoke<Settings>("settings_get"),
  settingsSet: (settings: Settings) =>
    invoke<Settings>("settings_set", { settings }),
  trayStatus: () => invoke<boolean>("tray_status"),
  notificationsStatus: () => invoke<NotificationStatus>("notifications_status"),
  notificationRequestPermission: () =>
    invoke<NotificationStatus>("notification_request_permission"),
  notificationTest: () => invoke<void>("notification_test"),
  autostartStatus: () => invoke<boolean>("autostart_status"),
  autostartSet: (enabled: boolean) =>
    invoke<boolean>("autostart_set", { enabled }),
  shortcutStatus: () =>
    invoke<import("./types").ShortcutStatus>("shortcut_status"),
  shortcutSet: (chord: string | null) =>
    invoke<import("./types").ShortcutStatus>("shortcut_set", { chord }),
  shellIntegrationStatus: () =>
    invoke<import("./types").ShellIntegrationStatus>(
      "shell_integration_status",
    ),
  shellIntegrationSet: (enabled: boolean) =>
    invoke<import("./types").ShellIntegrationStatus>("shell_integration_set", {
      enabled,
    }),
  updateCheck: () =>
    invoke<import("./types").UpdateInfo | null>("update_check"),
  updateInstall: () => invoke<void>("update_install"),
  updateRestart: () => invoke<void>("update_restart"),
  openPath: (path: string) => invoke<void>("path_open", { path }),
  quickSearchState: () =>
    invoke<import("./types").QuickSearchState>("quick_search_state"),
  quickSearchHide: () => invoke<void>("quick_search_hide"),
  quickSearchFit: (height: number, animate = false) =>
    invoke<void>("quick_search_fit", { height, animate }),
  quickSearchReveal: () => invoke<void>("quick_search_reveal"),
  quickSearchHandoff: (
    handoff: import("@/features/search/searchHost").SearchHandoff,
  ) => invoke<void>("quick_search_handoff", { handoff }),
  revealPath: (path: string) => invoke<void>("path_reveal", { path }),
  quickLook: (paths: string[], index: number) =>
    invoke<void>("quick_look", { paths, index }),
  setBusy: (key: string, busy: boolean) =>
    invoke<void>("set_busy", { key, busy }),
  quitNow: () => invoke<void>("quit_now"),
  openTrash: () => invoke<void>("trash_open"),
  trashInfo: () => invoke<import("./types").TrashInfo>("trash_info"),
  trashOverview: () =>
    invoke<import("./types").TrashOverview>("trash_overview"),
  trashRestore: (pathB64: string, destinationOverride?: string | null) =>
    invoke<import("./types").TrashRestoreResult>("trash_restore", {
      pathB64,
      destinationOverride: destinationOverride ?? null,
    }),
  trashDelete: (pathsB64: string[], confirmed: boolean) =>
    invoke<import("./types").CleanupResult>("trash_delete", {
      pathsB64,
      confirmed,
    }),
  trashEmpty: (confirmed: boolean) =>
    invoke<import("./types").TrashEmptyResult>("trash_empty", { confirmed }),
  trashEmptyVolume: (volumeMount: string | null, confirmed: boolean) =>
    invoke<import("./types").TrashEmptyResult>("trash_empty_volume", {
      volumeMount,
      confirmed,
    }),
  debloatOverview: (refresh?: string[]) =>
    invoke<import("./types").DebloatOverview>(
      "debloat_overview",
      refresh ? { refresh } : {},
    ),
  debloatPlan: (selection: import("./types").DebloatChangeRequest[]) =>
    invoke<import("./types").DebloatPlan>("debloat_plan", {
      request: { selection },
    }),
  debloatApply: (
    token: string,
    consent: boolean,
    dryRun: boolean,
    createRestorePoint?: boolean,
  ) =>
    invoke<import("./types").DebloatHistoryRecord>("debloat_apply", {
      request: {
        token,
        consent,
        dry_run: dryRun,
        ...(createRestorePoint ? { create_restore_point: true } : {}),
      },
    }),
  debloatHistory: () =>
    invoke<import("./types").DebloatHistoryRecord[]>("debloat_history"),
  debloatRestore: (
    historyId: string,
    tweakIds: string[],
    consent: boolean,
    dryRun = false,
  ) =>
    invoke<import("./types").DebloatHistoryRecord>("debloat_restore", {
      request: {
        history_id: historyId,
        tweak_ids: tweakIds,
        consent,
        dry_run: dryRun,
      },
    }),
  debloatRestoreAll: (consent: boolean, dryRun = false) =>
    invoke<import("./types").DebloatHistoryRecord>("debloat_restore_all", {
      request: { consent, dry_run: dryRun },
    }),
  debloatRelaunchShell: () => invoke<boolean>("debloat_relaunch_shell"),
  debloatExportProfile: (
    destPath: string,
    selection: import("./types").DebloatChangeRequest[],
  ) => invoke<number>("debloat_export_profile", { destPath, selection }),
  debloatImportProfile: (contents: string) =>
    invoke<import("./types").DebloatChangeRequest[]>("debloat_import_profile", {
      contents,
    }),
  startupList: () => invoke<import("./types").StartupItem[]>("startup_list"),
  startupPlan: (changes: import("./types").StartupChangeRequest[]) =>
    invoke<import("./types").StartupPlan>("startup_plan", { changes }),
  startupApply: (planToken: string) =>
    invoke<import("./types").DebloatHistoryRecord>("startup_apply", {
      planToken,
    }),
  startupTrashOrphans: (ids: string[]) =>
    invoke<import("./types").StartupOrphanCleanup>("startup_trash_orphans", {
      ids,
    }),
};

export type ScanProgressEvent = {
  scan_id: string;
  progress: import("./types").ScanProgress;
};

export type ScanSavingEvent = {
  scan_id: string;
  status: import("./types").ScanStatus;
  progress: import("./types").ScanProgress;
};

export type ScanFinishedEvent = {
  scan_id: string;
  saved: boolean;
  summary: ScanSummary;
};

export type ScanLiveChangedEvent = {
  scan_id: string;
  live: import("./types").LiveStateMeta;
  totals?: import("./types").SnapshotTotals;
  revision: number;
  error?: string;
  changes?: { added: number; removed: number; modified: number };
};

export function onScanProgress(
  handler: (event: ScanProgressEvent) => void,
): Promise<() => void> {
  return listenEvent<ScanProgressEvent>("scan-progress", handler);
}

export function onScanSaving(
  handler: (event: ScanSavingEvent) => void,
): Promise<() => void> {
  return listenEvent<ScanSavingEvent>("scan-saving", handler);
}

export function onScanFinished(
  handler: (event: ScanFinishedEvent) => void,
): Promise<() => void> {
  return listenEvent<ScanFinishedEvent>("scan-finished", handler);
}

export function onOpenScan(
  handler: (scanId: string) => void,
): Promise<() => void> {
  return listenEvent<string>("open-scan", handler);
}

export function onOpenPath(
  handler: (path: string) => void,
): Promise<() => void> {
  return listenEvent<string>("open-path", handler);
}

export function onOpenGlobalSearch(handler: () => void): Promise<() => void> {
  return listenEvent<void>("open-global-search", () => handler());
}

export function onQuickSearchShown(
  handler: (state: import("./types").QuickSearchState) => void,
): Promise<() => void> {
  return listenEvent("quick-search-shown", handler);
}

export function onQuickSearchHidden(handler: () => void): Promise<() => void> {
  return listenEvent<void>("quick-search-hidden", () => handler());
}

export function onSearchHandoff(
  handler: (payload: unknown) => void,
): Promise<() => void> {
  return listenEvent<unknown>("search-handoff", handler);
}

export function onTrayAction(
  handler: (payload: unknown) => void,
): Promise<() => void> {
  return listenEvent<unknown>("tray-action", handler);
}

export type IndexStatusEvent = import("./types").IndexStatus;

export type UpdateProgressEvent = {
  state: "starting" | "downloading" | "installed";
  version?: string;
  downloaded?: number;
  total?: number | null;
};

export function onUpdateProgress(
  handler: (event: UpdateProgressEvent) => void,
): Promise<() => void> {
  return listenEvent<UpdateProgressEvent>("update-progress", handler);
}

export function onIndexStatus(
  handler: (status: IndexStatusEvent) => void,
): Promise<() => void> {
  return listenEvent<IndexStatusEvent>("index-status", handler);
}

export function onScanLiveChanged(
  handler: (event: ScanLiveChangedEvent) => void,
): Promise<() => void> {
  return listenEvent<ScanLiveChangedEvent>("scan-live-changed", handler);
}

export function onCloudConnect(
  handler: (event: import("./types").CloudConnectEvent) => void,
): Promise<() => void> {
  return listenEvent<import("./types").CloudConnectEvent>(
    "cloud-connect",
    handler,
  );
}

export function onDebloatProgress(
  handler: (event: import("./types").DebloatProgressEvent) => void,
): Promise<() => void> {
  return listenEvent<import("./types").DebloatProgressEvent>(
    "debloat-progress",
    handler,
  );
}

export function onReclaimProgress(
  handler: (event: import("./types").ReclaimProgress) => void,
): Promise<() => void> {
  return listenEvent<import("./types").ReclaimProgress>(
    "reclaim-progress",
    handler,
  );
}

export type CleanupProgressUnit = "items" | "entries";

export type CleanupProgressEvent = {
  token: string;
  done: number;
  total: number;
  unit: CleanupProgressUnit;
};

export function onCleanupProgress(
  handler: (event: CleanupProgressEvent) => void,
): Promise<() => void> {
  return listenEvent<CleanupProgressEvent>("cleanup-progress", handler);
}

export function onDuplicatesProgress(
  handler: (event: import("./types").DuplicateProgressEvent) => void,
): Promise<() => void> {
  return listenEvent<import("./types").DuplicateProgressEvent>(
    "duplicates-progress",
    handler,
  );
}

export function onVolumesChanged(
  handler: (changes: import("./types").VolumeChanges) => void,
): Promise<() => void> {
  return listenEvent<import("./types").VolumeChanges>(
    "volumes-changed",
    handler,
  );
}

export function onAutomationRuleRan(
  handler: (event: import("./types").HygieneRuleRunResult) => void,
): Promise<() => void> {
  return listenEvent<import("./types").HygieneRuleRunResult>(
    "automation-rule-ran",
    handler,
  );
}

export function onScheduledScanFinished(
  handler: (event: import("./types").SnapshotMeta) => void,
): Promise<() => void> {
  return listenEvent<import("./types").SnapshotMeta>(
    "scheduled-scan-finished",
    handler,
  );
}

export function onAppsUpdated(
  handler: (apps: import("./types").InstalledAppRecord[]) => void,
): Promise<() => void> {
  return listenEvent<import("./types").InstalledAppRecord[]>(
    "apps-updated",
    handler,
  );
}

export function onDomainCleanersUpdated(
  handler: (update: import("./types").DomainCleanersUpdated) => void,
): Promise<() => void> {
  return listenEvent<import("./types").DomainCleanersUpdated>(
    "domain-cleaners-updated",
    handler,
  );
}

export function onSmartDeleteApp(
  handler: (event: import("./types").SmartDeleteEvent) => void,
): Promise<() => void> {
  return listenEvent<import("./types").SmartDeleteEvent>(
    "smart-delete-app",
    handler,
  );
}

export function onQuitBlocked(handler: () => void): Promise<() => void> {
  return listenEvent<null>("quit-blocked", () => handler());
}

export function onRuntimesUpdated(
  handler: (groups: import("./types").RuntimeGroup[]) => void,
): Promise<() => void> {
  return listenEvent<import("./types").RuntimeGroup[]>(
    "runtimes-updated",
    handler,
  );
}

export function onRuntimesProgress(
  handler: (event: import("./types").RuntimeProgress) => void,
): Promise<() => void> {
  return listenEvent<import("./types").RuntimeProgress>(
    "runtimes-progress",
    handler,
  );
}

export function onProjectArtifactsProgress(
  handler: (event: import("./types").ProjectSweepProgress) => void,
): Promise<() => void> {
  return listenEvent<import("./types").ProjectSweepProgress>(
    "project-artifacts-progress",
    handler,
  );
}
