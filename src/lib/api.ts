import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AppInfo,
  ChildrenPage,
  CoverageReport,
  LayoutResponse,
  NodeSummary,
  ScanSummary,
  Settings,
  SortKey,
  SnapshotMeta,
  StartScanRequest,
  SshDirsResponse,
  SshProbeResponse,
  SshTestRequest,
  VolumeInfo,
} from "./types";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri()) {
    throw new Error(
      "The DustBunny backend is not available in this browser preview. Start the desktop app with `pnpm tauri:dev`.",
    );
  }
  return tauriInvoke<T>(command, args);
}

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  volumes: () => invoke<VolumeInfo[]>("volumes_list"),
  pickFolder: (title?: string) => invoke<string | null>("pick_folder", { title }),
  pickFile: (title?: string) => invoke<string | null>("pick_file", { title }),
  openUrl: (url: string) => invoke<void>("url_open", { url }),
  sshTest: (request: SshTestRequest) =>
    invoke<SshProbeResponse>("remote_ssh_test", { request }),
  sshTrust: (token: string) => invoke<void>("remote_ssh_trust", { token }),
  sshDirs: (request: SshTestRequest, path: string) =>
    invoke<SshDirsResponse>("remote_ssh_dirs", {
      request: { ...request, directory: path },
    }),
  cloudStatus: () => invoke<import("./types").CloudStatus>("remote_cloud_status"),
  cloudBrowse: (remote: string, path: string) =>
    invoke<import("./types").CloudDir[]>("remote_cloud_browse", { remote, path }),
  cloudConnect: (provider: string) =>
    invoke<{ started: boolean; remote: string }>("remote_cloud_connect", { provider }),
  cloudConnectCancel: () => invoke<boolean>("remote_cloud_connect_cancel"),
  startScan: (request: StartScanRequest) =>
    invoke<ScanSummary>("scan_start", { request }),
  scanGet: (scanId: string) => invoke<ScanSummary>("scan_get", { scanId }),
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
  ) =>
    invoke<LayoutResponse>("scan_get_layout", {
      scanId,
      focus,
      depth,
      maxChildren,
      metric,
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
  scanNode: (scanId: string, node: number) =>
    invoke<NodeSummary>("scan_get_node", { scanId, node }),
  searchScan: (scanId: string, query: string, limit = 100) =>
    invoke<import("./types").SearchResponse>("search_scan", { scanId, query, limit }),
  indexStatus: () => invoke<import("./types").IndexStatus>("index_status"),
  indexBuild: (roots?: string[]) =>
    invoke<import("./types").IndexStatus>("index_build", { request: { roots } }),
  indexCancel: () => invoke<boolean>("index_cancel"),
  indexClear: () => invoke<import("./types").IndexStatus>("index_clear"),
  indexSearch: (query: string, limit = 100) =>
    invoke<import("./types").SearchResponse>("index_search", { query, limit }),
  cleanupScan: (scanId: string) =>
    invoke<import("./types").CleanupScan>("cleanup_scan", { scanId }),
  cleanupLastSummary: () =>
    invoke<import("./types").CleanupSummaryRecord | null>("cleanup_last_summary"),
  cleanupActivity: () => invoke<import("./types").CleanupActivity>("cleanup_activity"),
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
  cleanupExecute: (token: string, mode: "trash" | "permanent", confirmed: boolean) =>
    invoke<import("./types").CleanupResult>("cleanup_execute", {
      request: { token, mode, confirmed },
    }),
  coverage: (scanId: string) => invoke<CoverageReport>("coverage_get", { scanId }),
  historyList: () => invoke<import("./types").HistoryEntry[]>("history_list"),
  historyDelete: (scanId: string) => invoke<void>("history_delete", { scanId }),
  historyClear: () => invoke<number>("history_clear"),
  historyPin: (scanId: string, pinned: boolean) =>
    invoke<SnapshotMeta>("history_pin", { scanId, pinned }),
  historyCompare: (baseId: string, targetId: string) =>
    invoke<import("./types").HistoryComparison>("history_compare", { baseId, targetId }),
  settingsGet: () => invoke<Settings>("settings_get"),
  settingsSet: (settings: Settings) =>
    invoke<Settings>("settings_set", { settings }),
  updateCheck: () => invoke<import("./types").UpdateInfo | null>("update_check"),
  updateInstall: () => invoke<void>("update_install"),
  updateRestart: () => invoke<void>("update_restart"),
  openPath: (path: string) => invoke<void>("path_open", { path }),
  revealPath: (path: string) => invoke<void>("path_reveal", { path }),
  debloatOverview: () =>
    invoke<import("./types").DebloatOverview>("debloat_overview"),
  debloatPlan: (selection: import("./types").DebloatChangeRequest[]) =>
    invoke<import("./types").DebloatPlan>("debloat_plan", {
      request: { selection },
    }),
  debloatApply: (token: string, consent: boolean, dryRun: boolean) =>
    invoke<import("./types").DebloatHistoryRecord>("debloat_apply", {
      request: { token, consent, dry_run: dryRun },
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
  return listen<ScanProgressEvent>("scan-progress", (event) => handler(event.payload));
}

export function onScanSaving(
  handler: (event: ScanSavingEvent) => void,
): Promise<() => void> {
  return listen<ScanSavingEvent>("scan-saving", (event) => handler(event.payload));
}

export function onScanFinished(
  handler: (event: ScanFinishedEvent) => void,
): Promise<() => void> {
  return listen<ScanFinishedEvent>("scan-finished", (event) => handler(event.payload));
}

export function onOpenScan(handler: (scanId: string) => void): Promise<() => void> {
  return listen<string>("open-scan", (event) => handler(event.payload));
}

export function onOpenPath(handler: (path: string) => void): Promise<() => void> {
  return listen<string>("open-path", (event) => handler(event.payload));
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
  return listen<UpdateProgressEvent>("update-progress", (event) =>
    handler(event.payload),
  );
}

export function onIndexStatus(
  handler: (status: IndexStatusEvent) => void,
): Promise<() => void> {
  return listen<IndexStatusEvent>("index-status", (event) => handler(event.payload));
}

export function onScanLiveChanged(
  handler: (event: ScanLiveChangedEvent) => void,
): Promise<() => void> {
  return listen<ScanLiveChangedEvent>("scan-live-changed", (event) =>
    handler(event.payload),
  );
}

export function onCloudConnect(
  handler: (event: import("./types").CloudConnectEvent) => void,
): Promise<() => void> {
  return listen<import("./types").CloudConnectEvent>("cloud-connect", (event) =>
    handler(event.payload),
  );
}

export function onDebloatProgress(
  handler: (event: import("./types").DebloatProgressEvent) => void,
): Promise<() => void> {
  return listen<import("./types").DebloatProgressEvent>("debloat-progress", (event) =>
    handler(event.payload),
  );
}

export function onVolumesChanged(
  handler: (changes: import("./types").VolumeChanges) => void,
): Promise<() => void> {
  return listen<import("./types").VolumeChanges>("volumes-changed", (event) =>
    handler(event.payload),
  );
}
