import type { QueryClient } from "@tanstack/react-query";

type StartupRequests = Record<string, Promise<unknown> | undefined>;

declare global {
  interface Window {
    __DUSTBUNNY_STARTUP__?: StartupRequests;
  }
}

const STARTUP_KEYS: Record<string, readonly unknown[]> = {
  app_info: ["appInfo"],
  volumes_list: ["volumes"],
  history_list: ["history"],
  scans_running: ["runningScans"],
  disks_health: ["disksHealth"],
  cleanup_last_summary: ["cleanupSummary"],
  access_status: ["accessStatus"],
};

/**
 * Index.html sends the first screen's commands before the bundle loads; this
 * hands each answer to its query, so Home mounts with its data in place.
 */
export function adoptStartupQueries(queryClient: QueryClient): void {
  const requests = window.__DUSTBUNNY_STARTUP__;
  if (!requests) return;
  delete window.__DUSTBUNNY_STARTUP__;
  for (const [command, request] of Object.entries(requests)) {
    const queryKey = STARTUP_KEYS[command];
    if (!queryKey || !request) continue;
    void queryClient.prefetchQuery({ queryKey, queryFn: () => request });
  }
}
