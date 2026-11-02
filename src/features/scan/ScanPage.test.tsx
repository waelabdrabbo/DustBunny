import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type {
  CleanupScan,
  LayoutNode,
  LayoutResponse,
  ScanProgress,
  ScanStatus,
  ScanSummary,
  VolumeInfo,
} from "@/lib/types";
import ScanPage from "./ScanPage";

vi.mock("@/charts/SunburstCanvas", () => ({
  default: ({ onReveal }: { onReveal?: (id: number) => void }) => (
    <div data-testid="sunburst">
      <button type="button" onClick={() => onReveal?.(99)}>
        reveal-chart-file
      </button>
    </div>
  ),
}));
vi.mock("@/charts/TreemapCanvas", () => ({
  default: () => <div data-testid="treemap" />,
}));

const nodeMock = vi.hoisted(() => ({
  scanNode: vi.fn(),
  revealPath: vi.fn(),
}));

const feed = vi.hoisted(() => ({
  summary: null as unknown as ScanSummary,
  layout: null as unknown as LayoutResponse,
  cleanup: null as unknown as CleanupScan,
  volumes: [] as VolumeInfo[],
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: {
      ...actual.api,
      scanGet: async () => feed.summary,
      scanNode: nodeMock.scanNode,
      revealPath: nodeMock.revealPath,
      scanLayout: async () => feed.layout,
      cleanupScan: async () => feed.cleanup,
      volumes: async () => feed.volumes,
      scanChildren: async () => ({
        scan_id: "scan-1",
        node_id: 1,
        total: 0,
        offset: 0,
        limit: 120,
        has_more: false,
        rows: [],
      }),
    },
  };
});

const progress: ScanProgress = {
  status: "scanning",
  dirs_visited: 3,
  dirs_denied: 0,
  dirs_errored: 0,
  files: 4,
  symlinks: 0,
  special: 0,
  hardlinks: 0,
  placeholders: 0,
  excluded_entries: 0,
  skipped_mounts: 0,
  errors: 1,
  current_path: "/fixture/bulk",
  elapsed_ms: 1500,
  files_per_sec: 2.6,
  logical: 4096,
  allocated: 4096,
  total_files: 4,
  total_dirs: 3,
};

function makeSummary(status: ScanStatus): ScanSummary {
  return {
    id: "scan-1",
    status,
    roots: [
      {
        display_path: "/fixture",
        path_b64: "",
        volume_id: null,
        is_volume_root: false,
      },
    ],
    progress: status === "scanning" ? progress : null,
    totals: { logical: 4096, allocated: 4096, files: 4, dirs: 2 },
    meta: null,
    coverage_summary: {
      scope_completeness: 1,
      volume_coverage: null,
      confidence: "high",
      issue_count: 0,
      canceled: false,
    },
    error: null,
    live: {
      enabled: false,
      state: "off",
      added: 0,
      removed: 0,
      modified: 0,
      net_allocated: 0,
      updated_at: null,
    },
    saved: false,
    created_at: "2026-10-31T12:00:00Z",
  };
}

function makeLayout(status: ScanStatus): LayoutResponse {
  const child: LayoutNode = {
    id: 2,
    name: "bulk",
    kind: "dir",
    size: 2048,
    allocated: 2048,
    mtime: 1_700_000_000,
    child_count: 0,
    file_count: 2,
    dir_count: 0,
    flags: 0,
    is_dir: true,
    is_other: false,
    other_count: 0,
    children: [],
  };
  return {
    scan_id: "scan-1",
    revision: 1,
    status,
    focus: {
      id: 1,
      name: "fixture",
      kind: "dir",
      size: 4096,
      allocated: 4096,
      mtime: 1_700_000_000,
      child_count: 1,
      file_count: 4,
      dir_count: 2,
      flags: 0,
      is_dir: true,
      is_other: false,
      other_count: 0,
      children: [child],
    },
    ancestors: [],
    totals: { logical: 4096, allocated: 4096, files: 4, dirs: 2 },
    truncated: false,
    metric: "allocated",
  };
}

function renderScanPage() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/scan/scan-1"]}>
        <Routes>
          <Route path="/scan/:scanId" element={<ScanPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("ScanPage header", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    nodeMock.scanNode.mockReset().mockResolvedValue({
      id: 99,
      path: "/fixture/file.bin",
    });
    nodeMock.revealPath.mockReset().mockResolvedValue(undefined);
    feed.cleanup = {
      scan_id: "scan-1",
      categories: [],
      items: [],
      truncated: false,
      duplicates_truncated: false,
    };
    feed.volumes = [];
    window.matchMedia = ((query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addEventListener: () => {},
      removeEventListener: () => {},
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => false,
    })) as unknown as typeof window.matchMedia;
  });

  it("floats the scan progress over the chart instead of the header", async () => {
    feed.summary = makeSummary("scanning");
    feed.layout = makeLayout("scanning");
    renderScanPage();

    const label = await screen.findByText("Scanning /fixture/bulk");

    expect(label.closest(".chart-stage")).not.toBeNull();
    expect(label.closest(".scan-head")).toBeNull();
    expect(document.querySelector(".scan-head .chart-scan-overlay")).toBeNull();
  });

  it("keeps the scan actions on the status row, above the root path", async () => {
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    renderScanPage();

    const actions = await screen.findByRole("button", {
      name: "Open scan root",
    });

    expect(actions.closest(".scan-head-top")).not.toBeNull();
    expect(actions.closest(".scan-title-row")).toBeNull();
    expect(
      document.querySelector(".scan-head-controls .scan-actions"),
    ).not.toBeNull();
  });

  it("reveals a file clicked in the chart instead of focusing it", async () => {
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    renderScanPage();

    const file = await screen.findByRole("button", {
      name: "reveal-chart-file",
    });
    fireEvent.click(file);

    await waitFor(() =>
      expect(nodeMock.scanNode).toHaveBeenCalledWith("scan-1", 99),
    );
    await waitFor(() =>
      expect(nodeMock.revealPath).toHaveBeenCalledWith("/fixture/file.bin"),
    );
    expect(
      screen.getByRole("heading", { level: 1, name: "fixture" }),
    ).toBeInTheDocument();
  });

  it("shows the reclaimable total as soon as the scan completes", async () => {
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    feed.cleanup = {
      scan_id: "scan-1",
      categories: [
        {
          category: "caches",
          label: "Application caches",
          count: 2,
          bytes: 982 * 1024 ** 2,
          safe_bytes: 982 * 1024 ** 2,
        },
      ],
      items: [],
      truncated: false,
      duplicates_truncated: false,
    };
    renderScanPage();

    const chip = await screen.findByRole("button", {
      name: /reclaimable/,
    });

    expect(chip.closest(".scan-rail")).not.toBeNull();
  });

  it("keeps the status, live updates and scan actions in one control rail", async () => {
    feed.summary = {
      ...makeSummary("complete"),
      live: {
        enabled: true,
        state: "watching",
        added: 0,
        removed: 0,
        modified: 0,
        net_allocated: 0,
        updated_at: null,
      },
    };
    feed.layout = makeLayout("complete");
    renderScanPage();

    const status = await screen.findByText("Scan complete");
    const openRoot = screen.getByRole("button", { name: "Open scan root" });
    const rescan = screen.getByRole("button", { name: "Scan again" });
    const live = screen.getByRole("switch", { name: "Live updates" });

    const controlRail = document.querySelector(".scan-rail");
    expect(document.querySelectorAll(".scan-rail")).toHaveLength(1);
    expect(controlRail).toContainElement(status);
    expect(controlRail).toContainElement(openRoot);
    expect(controlRail).toContainElement(rescan);
    expect(controlRail).toContainElement(live);
  });

  it("leaves no progress card once the scan completes", async () => {
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    renderScanPage();

    await screen.findByText("Scan complete");

    expect(document.querySelector(".chart-scan-overlay")).toBeNull();
  });

  it("names a volume root after its volume instead of the mount path", async () => {
    feed.volumes = [
      {
        id: "disk",
        name: "Macintosh HD",
        mount: "/",
        file_system: "apfs",
        total_bytes: 460 * 1024 ** 3,
        available_bytes: 80 * 1024 ** 3,
        used_bytes: 380 * 1024 ** 3,
        removable: false,
        network: false,
        kind: "ssd",
        is_home: true,
      },
    ];
    feed.summary = {
      ...makeSummary("complete"),
      roots: [
        {
          display_path: "/",
          path_b64: "",
          volume_id: "disk",
          is_volume_root: true,
        },
      ],
    };
    feed.layout = makeLayout("complete");
    renderScanPage();

    expect(
      await screen.findByRole("heading", { level: 1, name: "Macintosh HD" }),
    ).toBeInTheDocument();
  });
});
