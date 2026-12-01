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
  DomainCleanerScan,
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
  domainCleanersScan: vi.fn(),
  appsList: vi.fn(),
  appsIcon: vi.fn(),
  appsQuit: vi.fn(),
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
      domainCleanersScan: feed.domainCleanersScan,
      appsList: feed.appsList,
      appsIcon: feed.appsIcon,
      appsQuit: feed.appsQuit,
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

function domainScan(): DomainCleanerScan {
  return {
    items: [
      {
        id: "chrome-cache",
        domain: "browser",
        group: "Google Chrome (Default)",
        label: "Cache (System Cache)",
        detail: "Cached scripts, images, and compiled shaders.",
        path: "/Users/me/Library/Caches/Google/Chrome/Default/Cache",
        path_b64: "",
        bytes: 2048,
        safety: "safe",
        action: "delete_path",
        requires_elevation: false,
        blocked_by_running_app: "Google Chrome",
        metadata: { browser_name: "Google Chrome", profile_name: "Default" },
      },
    ],
    total_bytes: 2048,
    running_browsers: ["Google Chrome"],
    scanned_at: "2026-11-29T10:00:00Z",
  };
}

function installedApp(
  overrides: Partial<InstalledAppRecord> = {},
): InstalledAppRecord {
  return {
    id: "com.google.Chrome",
    name: "Google Chrome",
    version: "126.0",
    publisher: "Google LLC",
    install_path: "/Applications/Google Chrome.app",
    source: "app_bundle",
    last_used: null,
    bundle_bytes: 0,
    data_bytes: 0,
    review_bytes: 0,
    total_bytes: 0,
    running: true,
    protected: false,
    artifacts: [],
    ...overrides,
  };
}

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
    feed.isTauri = true;
    feed.startScan.mockReset();
    feed.scanGet.mockReset();
    feed.scanCancel.mockReset();
    feed.releaseScan.mockReset();
    feed.cleanupScan.mockReset();
    feed.pickFolder.mockReset();
    feed.historyList.mockReset();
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
    feed.domainCleanersScan.mockReset();
    feed.appsList.mockReset();
    feed.appsIcon.mockReset();
    feed.appsQuit.mockReset();
    feed.appsList.mockResolvedValue([]);
    feed.appsIcon.mockResolvedValue(null);
    feed.appsQuit.mockResolvedValue(installedApp({ running: false }));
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
    const pane = document.querySelector(".cleanup-workspace")!;
    expect(pane.querySelectorAll("li")).toHaveLength(0);
    expect(
      await screen.findByText(i18n.t("cleanup.scopeLabel")),
    ).toBeInTheDocument();
    expect(screen.getByText("/Users/me")).toHaveAttribute("dir", "ltr");
    expect(document.querySelector("footer")).toBeNull();
    expect(feed.historyList).not.toHaveBeenCalled();
    expect(feed.startScan).not.toHaveBeenCalled();
    expect(await startButton()).toBeInTheDocument();
  });

  it("draws the pane as one card until a scan has measured something", async () => {
    renderPage();

    await screen.findByRole("heading", { name: i18n.t("cleanup.startTitle") });
    const pane = document.querySelector(".cleanup-workspace")!;
    expect(pane.querySelector(".cleanup-layout")).toBeNull();
    expect(
      screen.queryByRole("complementary", {
        name: i18n.t("cleanup.categories"),
      }),
    ).toBeNull();

    await userEvent.click(await startButton());

    await screen.findByRole("region", { name: "Scanning Home folder" });
    expect(
      screen.queryByRole("heading", { name: "Scanning Home folder" }),
    ).toBeNull();
    expect(
      document.querySelector(".cleanup-workspace .cleanup-layout"),
    ).toBeNull();
    expect(
      screen.queryByRole("complementary", {
        name: i18n.t("cleanup.categories"),
      }),
    ).toBeNull();
    expect(
      screen.getByRole("button", { name: i18n.t("scan.stop") }),
    ).toBeInTheDocument();
  });

  it("starts a session-only home scan and shows its progress", async () => {
    renderPage();

    const sweep = document.querySelector(".brand-illustration.is-sweep");
    expect(sweep).not.toBeNull();
    expect(sweep).not.toHaveClass("is-animated");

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
      await screen.findByRole("region", { name: "Scanning Home folder" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("heading", { name: "Scanning Home folder" }),
    ).toBeNull();
    expect(document.querySelector(".brand-illustration.is-sweep")).toBe(sweep);
    expect(sweep).toHaveClass("is-animated");
    expect(screen.getByText(/12.*files/)).toBeInTheDocument();
    expect(screen.getByText("/Users/me/Library/Caches")).toBeInTheDocument();
  });

  it("keeps the sweep illustration mounted and animated into analyzing", async () => {
    feed.cleanupScan.mockImplementation(() => new Promise(() => {}));
    const client = renderPage();

    const sweep = document.querySelector(".brand-illustration.is-sweep");
    expect(sweep).not.toBeNull();
    expect(sweep).not.toHaveClass("is-animated");

    await userEvent.click(await startButton());
    await screen.findByRole("region", { name: "Scanning Home folder" });
    expect(document.querySelector(".brand-illustration.is-sweep")).toBe(sweep);
    expect(sweep).toHaveClass("is-animated");

    feed.scanGet.mockResolvedValue(summary("complete"));
    await client.invalidateQueries({ queryKey: ["scan", "smart-1"] });

    expect(
      await screen.findByRole("heading", {
        name: i18n.t("cleanup.analyzingTitle"),
      }),
    ).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent(
      i18n.t("cleanup.analyzingBody"),
    );
    expect(document.querySelector(".brand-illustration.is-sweep")).toBe(sweep);
    expect(sweep).toHaveClass("is-animated");
    expect(document.querySelector(".empty-state")).toBeNull();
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
    const header = document.querySelector(".page-head") as HTMLElement;
    expect(
      within(header).queryByRole("button", { name: "Scan again" }),
    ).toBeNull();
    expect(
      within(header).queryByRole("button", { name: "Choose a folder" }),
    ).toBeNull();
    expect(document.querySelector(".cleanup-result-meta")).toBeNull();

    const rail = screen.getByRole("complementary", {
      name: i18n.t("cleanup.categories"),
    });
    expect(within(rail).getByText(/12.*files/)).toBeInTheDocument();
    expect(within(rail).getByText("Home folder")).toBeInTheDocument();
    expect(within(rail).getByText(/Scanned/)).toBeInTheDocument();
    expect(
      within(rail).getByRole("button", { name: "Scan again" }),
    ).toBeInTheDocument();
    expect(
      within(rail).getByRole("button", { name: "Choose a folder" }),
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

  it("shows the running browser's icon and quit control in its group header", async () => {
    feed.domainCleanersScan.mockResolvedValue(domainScan());
    feed.appsList.mockResolvedValue([installedApp()]);
    feed.appsIcon.mockResolvedValue("data:image/png;base64,AAAA");
    renderPage();

    await userEvent.click(
      await screen.findByRole("button", { name: "App & System Junk" }),
    );

    const quit = await screen.findByRole("button", {
      name: "Quit Google Chrome",
    });
    const head = quit.closest(".pro-cleanup-group-head")!;
    expect(
      within(head as HTMLElement).getByText("Google Chrome (Default)"),
    ).toBeInTheDocument();
    expect(
      within(head as HTMLElement).getByText("Running"),
    ).toBeInTheDocument();
    await waitFor(() =>
      expect(head.querySelector("img.apps-row-icon-img")).not.toBeNull(),
    );
    expect(document.querySelector(".pro-cleanup-panel .notice")).toBeNull();

    await userEvent.click(quit);
    await waitFor(() =>
      expect(feed.appsQuit).toHaveBeenCalledWith("com.google.Chrome"),
    );
  });

  it("keeps a still-running app's report on its group row", async () => {
    feed.domainCleanersScan.mockResolvedValue(domainScan());
    feed.appsList.mockResolvedValue([installedApp()]);
    feed.appsQuit.mockResolvedValue(installedApp({ running: true }));
    renderPage();

    await userEvent.click(
      await screen.findByRole("button", { name: "App & System Junk" }),
    );
    await userEvent.click(
      await screen.findByRole("button", { name: "Quit Google Chrome" }),
    );

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveClass("row-feedback");
    expect(alert).toHaveTextContent("Quit application");
    expect(alert).toHaveTextContent("is still running");
    expect(
      alert
        .closest(".pro-cleanup-group")
        ?.querySelector(".pro-cleanup-group-head"),
    ).not.toBeNull();
  });

  it("renders domain cleaner groups collapsed by default and expands items on click", async () => {
    const user = userEvent.setup();
    feed.domainCleanersScan.mockResolvedValue({
      items: [
        {
          id: "safari:cache",
          domain: "browser",
          group: "Safari",
          label: "Web Cache",
          detail: "Cached web assets.",
          path: "/Users/me/Library/Caches/com.apple.Safari",
          path_b64: "c2FmYXJpLWNhY2hl",
          bytes: 320_000_000,
          safety: "safe",
          action: "delete",
          requires_elevation: false,
          blocked_by_running_app: false,
          metadata: { browser_name: "Safari" },
        },
        {
          id: "safari:cookies",
          domain: "browser",
          group: "Safari",
          label: "Cookies",
          detail: "Site cookies; clearing signs you out.",
          path: "/Users/me/Library/Cookies/Cookies.binarycookies",
          path_b64: "c2FmYXJpLWNvb2tpZXM=",
          bytes: 2_000_000,
          safety: "risky",
          action: "delete",
          requires_elevation: false,
          blocked_by_running_app: false,
          metadata: { browser_name: "Safari" },
        },
      ],
      total_bytes: 322_000_000,
      scanned_domains: ["browser"],
    });
    renderPage();

    await user.click(
      await screen.findByRole("button", { name: "App & System Junk" }),
    );

    const groupToggle = await screen.findByRole("button", { name: /Safari/ });
    expect(groupToggle).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByText("Web Cache")).not.toBeInTheDocument();

    await user.click(screen.getByRole("checkbox", { name: "Safari" }));
    expect(
      screen.getByRole("button", { name: "Review cleanup" }),
    ).toBeEnabled();

    await user.click(groupToggle);
    expect(groupToggle).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("checkbox", { name: "Web Cache" })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: "Cookies" })).not.toBeChecked();
  });

  it("renders App & System Junk as a skeleton band and list inside a fixed frame", async () => {
    feed.domainCleanersScan.mockImplementation(() => new Promise(() => {}));
    renderPage();

    await userEvent.click(
      await screen.findByRole("button", { name: "App & System Junk" }),
    );

    expect(document.querySelector(".cleanup-page")).toHaveClass(
      "page-mode-fill",
    );
    const panel = screen.getByRole("region", { name: "App & System Junk" });
    expect(panel).toHaveAttribute("aria-busy", "true");
    const toolbar = document.querySelector(".pro-cleanup-panel-head")!;
    const scroller = document.querySelector(".pro-cleanup-scroll")!;
    const footer = document.querySelector(".pro-cleanup-footer")!;
    expect(scroller.contains(toolbar)).toBe(false);
    expect(scroller.contains(footer)).toBe(false);
    expect(footer).toHaveClass("is-compact");
    expect(document.querySelectorAll(".skeleton-row")).toHaveLength(6);

    const head = panel.querySelector(".pro-cleanup-skeleton-head")!;
    expect(head).toHaveAttribute("aria-hidden", "true");
    expect(head.querySelectorAll(".skeleton")).toHaveLength(4);
    expect(panel.querySelector(".segmented")).toBeNull();
    expect(panel.querySelector(".pro-cleanup-toolbar-end")).toBeNull();
  });
});
