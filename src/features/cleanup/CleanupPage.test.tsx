import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { useAppStore } from "@/lib/store";
import type {
  AppInfo,
  CleanupScan,
  InstalledAppRecord,
  ScanProgress,
  ScanStatus,
  ScanSummary,
} from "@/lib/types";
import { root } from "@/test/historyFixtures";
import CleanupPage from "./CleanupPage";

const feed = vi.hoisted(() => ({
  appInfo: {
    name: "DustBunny",
    version: "test",
    data_dir: "/tmp",
    home_dir: "/Users/me",
    startup_scan: null,
    startup_path: null,
    startup_tab: null,
    startup_search: false,
    startup_search_query: null,
    startup_route: null,
    snapshot_count: 0,
    snapshot_bytes: 0,
    platform: "macos",
    arch: "aarch64",
    debug: false,
    window_material: "solid",
  } as AppInfo,
  isTauri: true,
  startScan: vi.fn(),
  scanGet: vi.fn(),
  scanCancel: vi.fn(),
  releaseScan: vi.fn(),
  cleanupScan: vi.fn(),
  cleanupActivity: vi.fn(),
  accessStatus: vi.fn(),
  pickFolder: vi.fn(),
  historyList: vi.fn(),
  appsList: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => feed.isTauri,
    api: {
      ...actual.api,
      appInfo: async () => feed.appInfo,
      startScan: feed.startScan,
      scanGet: feed.scanGet,
      scanCancel: feed.scanCancel,
      releaseScan: feed.releaseScan,
      cleanupScan: feed.cleanupScan,
      cleanupActivity: feed.cleanupActivity,
      accessStatus: feed.accessStatus,
      pickFolder: feed.pickFolder,
      historyList: feed.historyList,
      appsList: feed.appsList,
    },
  };
});

const progress: ScanProgress = {
  status: "scanning",
  dirs_visited: 3,
  dirs_denied: 0,
  dirs_errored: 0,
  files: 12,
  symlinks: 0,
  special: 0,
  hardlinks: 0,
  placeholders: 0,
  excluded_entries: 0,
  skipped_mounts: 0,
  errors: 0,
  current_path: "/Users/me/Library/Caches",
  elapsed_ms: 1200,
  files_per_sec: 10,
  logical: 4096,
  allocated: 4096,
  total_files: 12,
  total_dirs: 3,
};

function summary(
  status: ScanStatus = "complete",
  overrides: Partial<ScanSummary> = {},
): ScanSummary {
  return {
    id: "smart-1",
    status,
    roots: [root("/Users/me")],
    progress: status === "scanning" ? progress : null,
    totals: { logical: 4096, allocated: 4096, files: 12, dirs: 3 },
    meta: null,
    coverage_summary: null,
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
    created_at: "2026-11-04T12:00:00+00:00",
    ...overrides,
  };
}

function cleanupScan(overrides: Partial<CleanupScan> = {}): CleanupScan {
  return {
    scan_id: "smart-1",
    categories: [
      {
        category: "developer_artifacts",
        label: "Developer artifacts",
        count: 1,
        bytes: 2048,
        safe_bytes: 2048,
      },
    ],
    items: [
      {
        node_id: 1,
        scan_id: "smart-1",
        category: "developer_artifacts",
        safety: "safe",
        name: "node_modules",
        path: "/Users/me/project/node_modules",
        path_b64: "",
        size: 2048,
        allocated: 2048,
        mtime: 1_700_000_000,
        is_dir: true,
        file_type: "other",
        reason: "",
      },
    ],
    truncated: false,
    duplicates_truncated: false,
    ...overrides,
  };
}

const installedApp: InstalledAppRecord = {
  id: "com.acme.photo",
  name: "Photo Pro",
  version: "3.2.1",
  publisher: "Acme",
  install_path: "/Applications/Photo Pro.app",
  source: "app_bundle",
  last_used: Math.floor(Date.now() / 1000) - 5 * 86_400,
  bundle_bytes: 2_000_000_000,
  data_bytes: 1_000_000_000,
  total_bytes: 3_000_000_000,
  running: false,
  protected: false,
  artifacts: [],
};

function renderPage() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <CleanupPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  return client;
}

async function startButton() {
  const button = await screen.findByRole("button", {
    name: i18n.t("cleanup.startScan"),
  });
  await waitFor(() => expect(button).toBeEnabled());
  return button as HTMLButtonElement;
}

describe("CleanupPage", () => {
  beforeEach(async () => {
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(450);
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(800);
    await i18n.changeLanguage("en");
    useAppStore.getState().setCleanupScanId(null);
    useAppStore.setState({ toasts: [] });
    feed.isTauri = true;
    feed.startScan.mockReset();
    feed.scanGet.mockReset();
    feed.scanCancel.mockReset();
    feed.releaseScan.mockReset();
    feed.cleanupScan.mockReset();
    feed.pickFolder.mockReset();
    feed.historyList.mockReset();
    feed.appsList.mockReset();
    feed.startScan.mockResolvedValue(summary("scanning"));
    feed.scanGet.mockResolvedValue(summary("scanning"));
    feed.cleanupScan.mockResolvedValue(cleanupScan());
    feed.cleanupActivity.mockResolvedValue(null);
    feed.accessStatus.mockResolvedValue({
      platform: "macos",
      full_disk_access: false,
      checked_at: "2026-11-11T10:00:00Z",
      probes: [],
    });
    feed.scanCancel.mockResolvedValue(true);
    feed.releaseScan.mockResolvedValue(true);
    feed.pickFolder.mockResolvedValue(null);
    feed.historyList.mockResolvedValue([]);
    feed.appsList.mockResolvedValue([installedApp]);
  });

  afterEach(() => {
    useAppStore.setState({ platform: "other" });
    vi.restoreAllMocks();
  });

  it("starts from its own smart scan card instead of the latest history run", async () => {
    renderPage();

    expect(
      await screen.findByRole("heading", {
        name: i18n.t("cleanup.startTitle"),
      }),
    ).toBeInTheDocument();
    const definitions = screen.getByRole("list");
    expect(within(definitions).getAllByRole("listitem")).toHaveLength(8);
    expect(
      screen.getByText(/Every smart scan ends with a review step/),
    ).toBeInTheDocument();
    expect(feed.historyList).not.toHaveBeenCalled();
    expect(feed.startScan).not.toHaveBeenCalled();
    expect(await startButton()).toBeInTheDocument();
  });

  it("starts a session-only home scan and shows its progress", async () => {
    renderPage();

    await userEvent.click(await startButton());

    await waitFor(() =>
      expect(feed.startScan).toHaveBeenCalledWith(
        expect.objectContaining({
          roots: ["/Users/me"],
          save: false,
          include_hidden: true,
          live_updates: false,
        }),
      ),
    );
    expect(
      await screen.findByRole("heading", { name: "Scanning Home folder" }),
    ).toBeInTheDocument();
    expect(screen.getByText(/12.*files/)).toBeInTheDocument();
    expect(screen.getByText("/Users/me/Library/Caches")).toBeInTheDocument();
  });

  it("stops the scan and explains that a new one can be started", async () => {
    renderPage();

    await userEvent.click(await startButton());
    const stopButton = await screen.findByRole("button", { name: "Stop scan" });
    feed.scanGet.mockResolvedValue(summary("canceled"));
    await userEvent.click(stopButton);

    await waitFor(() =>
      expect(feed.scanCancel).toHaveBeenCalledWith("smart-1"),
    );
    expect(
      await screen.findByRole("heading", { name: "Scan canceled" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Start a new scan" }),
    ).toBeInTheDocument();
  });

  it("switches to the cleanup panel when the scan and analysis finish", async () => {
    useAppStore.getState().setCleanupScanId("smart-1");
    feed.scanGet.mockResolvedValue(summary("complete"));
    renderPage();

    expect(
      await screen.findByRole("button", { name: /Developer artifacts/ }),
    ).toBeInTheDocument();
    expect(screen.getByText("Home folder")).toBeInTheDocument();
    expect(screen.getByText(/Scanned/)).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Scan again" }),
    ).toBeInTheDocument();
    expect(feed.cleanupScan).toHaveBeenCalledWith("smart-1");
  });

  it("says which caches macOS hides before the first cleanup scan", async () => {
    useAppStore.setState({ platform: "macos" });
    renderPage();

    expect(
      await screen.findByText(
        "Some app caches are protected by macOS. Grant Full Disk Access to include them.",
      ),
    ).toBeInTheDocument();
  });

  it("repeats the access note above the cleanup results", async () => {
    useAppStore.setState({ platform: "macos" });
    useAppStore.getState().setCleanupScanId("smart-1");
    feed.scanGet.mockResolvedValue(summary("complete"));
    renderPage();

    const note = await screen.findByText(
      "Some app caches are protected by macOS. Grant Full Disk Access to include them.",
    );
    const ledger = await screen.findByRole("button", {
      name: /Developer artifacts/,
    });
    expect(
      note.compareDocumentPosition(ledger) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it("keeps the access note off other platforms", async () => {
    useAppStore.setState({ platform: "linux" });
    renderPage();

    await startButton();
    expect(
      screen.queryByText(
        "Some app caches are protected by macOS. Grant Full Disk Access to include them.",
      ),
    ).not.toBeInTheDocument();
  });

  it("refuses to clean a folder on a read-only volume", async () => {
    useAppStore.getState().setCleanupScanId("smart-1");
    feed.scanGet.mockResolvedValue(
      summary("complete", { roots: [root("/Volumes/Installer", true)] }),
    );
    renderPage();

    expect(
      await screen.findByRole("heading", {
        name: "This location is read-only",
      }),
    ).toBeInTheDocument();
    expect(feed.cleanupScan).not.toHaveBeenCalled();
  });

  it("offers a filled rescan when the smart scan finds nothing", async () => {
    useAppStore.getState().setCleanupScanId("smart-1");
    feed.scanGet.mockResolvedValue(summary("complete"));
    feed.cleanupScan.mockResolvedValue(
      cleanupScan({ categories: [], items: [] }),
    );
    renderPage();

    expect(
      await screen.findByRole("heading", { name: "Nothing to clean up" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Scan again" })).toHaveClass(
      "primary",
    );
  });

  it("scans a folder chosen from the native picker", async () => {
    feed.pickFolder.mockResolvedValue("/tmp/other");
    feed.startScan.mockResolvedValue(summary("scanning", { id: "picked" }));
    renderPage();

    await userEvent.click(
      await screen.findByRole("button", { name: "Choose a folder" }),
    );

    await waitFor(() =>
      expect(feed.pickFolder).toHaveBeenCalledWith("Choose a folder to clean"),
    );
    await waitFor(() =>
      expect(feed.startScan).toHaveBeenCalledWith(
        expect.objectContaining({ roots: ["/tmp/other"], save: false }),
      ),
    );
  });

  it("retries the cleanup query when the result could not be read", async () => {
    useAppStore.getState().setCleanupScanId("smart-1");
    feed.scanGet.mockResolvedValue(summary("complete"));
    feed.cleanupScan.mockRejectedValueOnce(new Error("cleanup unavailable"));
    renderPage();

    expect(
      await screen.findByRole("heading", {
        name: "Cleanup results could not be read",
      }),
    ).toBeInTheDocument();
    feed.cleanupScan.mockResolvedValue(cleanupScan());
    feed.cleanupActivity.mockResolvedValue(null);
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));

    expect(
      await screen.findByRole("button", { name: /Developer artifacts/ }),
    ).toBeInTheDocument();
  });

  it("explains when a stored smart scan is no longer in memory", async () => {
    useAppStore.getState().setCleanupScanId("gone");
    feed.scanGet.mockRejectedValue(new Error("scan not found"));
    renderPage();

    expect(
      await screen.findByRole("heading", {
        name: "That scan is no longer available",
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Start a new scan" }),
    ).toBeInTheDocument();
  });

  it("puts both cleanup views in one tab strip", async () => {
    renderPage();

    const tabs = await screen.findByRole("tablist", {
      name: "Cleanup sections",
    });
    expect(
      within(tabs).getByRole("tab", { name: "Smart Cleanup" }),
    ).toHaveAttribute("aria-selected", "true");
    expect(
      within(tabs).getByRole("tab", { name: "Applications" }),
    ).toHaveAttribute("aria-selected", "false");
  });

  it("keeps smart cleanup state while the Applications tab is open", async () => {
    useAppStore.getState().setCleanupScanId("smart-1");
    feed.scanGet.mockResolvedValue(summary("complete"));
    renderPage();

    const search = await screen.findByRole("textbox", {
      name: "Search files…",
    });
    await userEvent.type(search, "node");
    expect(screen.getByText("node_modules")).toBeInTheDocument();

    await userEvent.click(screen.getByRole("tab", { name: "Applications" }));
    expect(await screen.findByText("Photo Pro")).toBeInTheDocument();
    expect(feed.appsList).toHaveBeenCalledTimes(1);

    await userEvent.click(screen.getByRole("tab", { name: "Smart Cleanup" }));
    expect(screen.getByRole("textbox", { name: "Search files…" })).toHaveValue(
      "node",
    );
    expect(screen.getByText("node_modules")).toBeInTheDocument();
    expect(feed.cleanupScan).toHaveBeenCalledTimes(1);
  });

  it("releases the previous smart scan when starting another", async () => {
    useAppStore.getState().setCleanupScanId("old");
    feed.scanGet.mockImplementation(async (scanId: string) =>
      scanId === "old"
        ? summary("complete", { id: "old" })
        : summary("scanning", { id: "new" }),
    );
    feed.cleanupScan.mockResolvedValue(cleanupScan({ scan_id: "old" }));
    feed.startScan.mockResolvedValue(summary("scanning", { id: "new" }));
    renderPage();

    await userEvent.click(
      await screen.findByRole("button", { name: "Scan again" }),
    );

    await waitFor(() =>
      expect(feed.startScan).toHaveBeenCalledWith(
        expect.objectContaining({ roots: ["/Users/me"], save: false }),
      ),
    );
    await waitFor(() => expect(feed.releaseScan).toHaveBeenCalledWith("old"));
  });
});
