import { describe, expect, it } from "vitest";
import { useAppStore } from "./store";

describe("hydrateFromSettings", () => {
  it("hydrates the default chart into store state and localStorage", () => {
    useAppStore.getState().setChart("sunburst");
    useAppStore.getState().hydrateFromSettings({
      format: 1,
      theme: "system",
      locale: "en",
      chart: "treemap",
      chart_depth: 4,
      chart_max_children: 12,
      chart_metric: "allocated",
      include_hidden: true,
      cross_filesystems: false,
      exclude_patterns: [],
      live_updates: true,
      auto_update_check: true,
      delete_mode: "trash",
      protect_user_paths: [],
      index_enabled: false,
      index_auto_sync: true,
      index_roots: [],
      index_exclude_patterns: [],
      last_scan_root: null,
      max_snapshots: 25,
      max_snapshot_age_days: 180,
    });

    expect(useAppStore.getState().chart).toBe("treemap");
    expect(localStorage.getItem("dustbunny.chart")).toBe("treemap");
  });
});
