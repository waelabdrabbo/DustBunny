import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type {
  CleanupItem,
  NodeRow,
  CleanupPlan,
  CleanupScan,
  DuplicateGroupDetail,
  DuplicateMember,
  DuplicateProgressEvent,
  DuplicateScanResult,
  Settings,
} from "@/lib/types";
import ConfirmDialog from "@/components/ConfirmDialog";
import { FeedbackProvider } from "@/lib/feedback";
import CleanupPanel from "./CleanupPanel";
import { useTrashQueue } from "../scan/trashQueue";

const apiMock = vi.hoisted(() => ({
  cleanupScan: vi.fn(),
  cleanupActivity: vi.fn(),
  cleanupPreview: vi.fn(),
  cleanupExecute: vi.fn(),
  revealPath: vi.fn(),
  openPath: vi.fn(),
  openTrash: vi.fn(),
  appInfo: vi.fn(),
  settingsGet: vi.fn(),
  settingsSet: vi.fn(),
  duplicatesScan: vi.fn(),
  duplicatesApplyRule: vi.fn(),
  duplicatesDeduplicateZeroLoss: vi.fn(),
  duplicatesCancel: vi.fn(),
  duplicatesCached: vi.fn().mockResolvedValue(null),
  cleanupIgnoreAdd: vi.fn(),
  cleanupIgnoreRemove: vi.fn(),
  reclaimEvictCloud: vi.fn(),
  onDuplicatesProgress: vi.fn(),
  trashInfo: vi.fn(),
  trashOverview: vi.fn(),
  trashRestore: vi.fn(),
  trashDelete: vi.fn(),
  mediaThumbnail: vi.fn(),
  pickFolder: vi.fn(),
  setBusy: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    onDuplicatesProgress: apiMock.onDuplicatesProgress,
    api: {
      ...actual.api,
      cleanupScan: apiMock.cleanupScan,
      cleanupActivity: apiMock.cleanupActivity,
      cleanupPreview: apiMock.cleanupPreview,
      cleanupExecute: apiMock.cleanupExecute,
      revealPath: apiMock.revealPath,
      openPath: apiMock.openPath,
      openTrash: apiMock.openTrash,
      appInfo: apiMock.appInfo,
      settingsGet: apiMock.settingsGet,
      settingsSet: apiMock.settingsSet,
      duplicatesScan: apiMock.duplicatesScan,
      duplicatesApplyRule: apiMock.duplicatesApplyRule,
      duplicatesDeduplicateZeroLoss: apiMock.duplicatesDeduplicateZeroLoss,
      duplicatesCancel: apiMock.duplicatesCancel,
      duplicatesCached: apiMock.duplicatesCached,
      cleanupIgnoreAdd: apiMock.cleanupIgnoreAdd,
      cleanupIgnoreRemove: apiMock.cleanupIgnoreRemove,
      reclaimEvictCloud: apiMock.reclaimEvictCloud,
      trashInfo: apiMock.trashInfo,
      trashOverview: apiMock.trashOverview,
      trashRestore: apiMock.trashRestore,
      trashDelete: apiMock.trashDelete,
      mediaThumbnail: apiMock.mediaThumbnail,
      pickFolder: apiMock.pickFolder,
      setBusy: apiMock.setBusy,
    },
  };
});

function item(
  overrides: Partial<CleanupItem> & Pick<CleanupItem, "node_id">,
): CleanupItem {
  return {
    scan_id: "scan-1",
    category: "old_files",
    safety: "review",
    name: "file",
    path: "/fixture/file",
    path_b64: "",
    size: 12,
    allocated: 12,
    mtime: 1_700_000_000,
    is_dir: false,
    file_type: "video",
    reason: "",
    ...overrides,
  };
}

const kept = item({
  node_id: 1,
  category: "old_files",
  name: "archive-a.mov",
  path: "/fixture/dupes/archive-a.mov",
});
const copy = item({
  node_id: 2,
  category: "duplicates",
  name: "archive-b.mov",
  path: "/fixture/dupes/archive-b.mov",
  duplicate: {
    kept_name: "archive-a.mov",
    kept_path: "/fixture/dupes/archive-a.mov",
    kept_node_id: 1,
    kept_allocated: 12,
    kept_mtime: 1_700_000_000,
    kept_file_type: "video",
    copies: 2,
  },
});

function scan(overrides: Partial<CleanupScan> = {}): CleanupScan {
  return {
    scan_id: "scan-1",
    categories: [
      {
        category: "old_files",
        label: "Old files",
        count: 1,
        bytes: 12,
        safe_bytes: 0,
      },
      {
        category: "duplicates",
        label: "Duplicate files",
        count: 1,
        bytes: 12,
        safe_bytes: 0,
      },
    ],
    items: [kept, copy],
    truncated: false,
    duplicates_truncated: false,
    truncated_categories: [],
    ...overrides,
  };
}

const settings: Settings = {
  format: 1,
  theme: "system",
  locale: "en",
  chart: "sunburst",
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
  duplicate_keep_rule: "oldest",
  similar_media_enabled: false,
  index_enabled: false,
  index_auto_sync: true,
  index_roots: [],
  index_exclude_patterns: [],
  last_scan_root: null,
  max_snapshots: 25,
  max_snapshot_age_days: 365,
};

function dMember(
  overrides: Partial<DuplicateMember> & Pick<DuplicateMember, "node_id">,
): DuplicateMember {
  return {
    path: "/fixture/dupes/archive-a.mov",
    path_b64: "YXJjaGl2ZS1h",
    name: "archive-a.mov",
    allocated: 12,
    mtime: 1_700_000_000,
    file_type: "video",
    dimensions: null,
    kept: false,
    ...overrides,
  };
}

function dGroup(
  overrides: Partial<DuplicateGroupDetail> = {},
): DuplicateGroupDetail {
  const members = overrides.members ?? [
    dMember({ node_id: 1, kept: true }),
    dMember({
      node_id: 2,
      name: "archive-b.mov",
      path: "/fixture/dupes/archive-b.mov",
      path_b64: "YXJjaGl2ZS1i",
    }),
  ];
  return {
    group_id: 1,
    match_kind: { exact_bytes: null },
    reclaimable_bytes: members
      .filter((member) => !member.kept)
      .reduce((sum, member) => sum + member.allocated, 0),
    ...overrides,
    members,
  };
}

function dResult(
  groups: DuplicateGroupDetail[],
  overrides: Partial<DuplicateScanResult> = {},
): DuplicateScanResult {
  return {
    scan_id: "scan-1",
    groups,
    reclaimed_bytes: groups.reduce(
      (sum, group) => sum + group.reclaimable_bytes,
      0,
    ),
    hashed_files: 2,
    truncated: false,
    similar: {
      enabled: false,
      truncated: false,
      canceled: false,
      scanned_images: 0,
      duration_ms: 0,
    },
    duration_ms: 8,
    ...overrides,
  };
}

/** A cleanup scan with a duplicate category but no duplicate groups of its own. */
function duplicateOnlyScan(scanId: string): CleanupScan {
  return scan({
    scan_id: scanId,
    categories: [
      {
        category: "duplicates",
        label: "Duplicate files",
        count: 0,
        bytes: 0,
        safe_bytes: 0,
      },
    ],
    items: [{ ...kept, scan_id: scanId }],
  });
}

function previousScanGroup(): DuplicateGroupDetail {
  return dGroup({
    members: [
      dMember({
        node_id: 101,
        name: "scan-a-kept.mov",
        path: "/fixture/scan-a/kept.mov",
        kept: true,
      }),
      dMember({
        node_id: 102,
        name: "scan-a-copy.mov",
        path: "/fixture/scan-a/copy.mov",
      }),
    ],
  });
}

/** A cleanup scan whose duplicate groups only exist in the rich result. */
function richScan(): CleanupScan {
  return scan({
    categories: [
      {
        category: "duplicates",
        label: "Duplicate files",
        count: 1,
        bytes: 12,
        safe_bytes: 0,
      },
      {
        category: "old_files",
        label: "Old files",
        count: 1,
        bytes: 12,
        safe_bytes: 0,
      },
    ],
    items: [
      item({
        node_id: 9,
        name: "old.log",
        path: "/fixture/old.log",
        allocated: 12,
        size: 12,
      }),
    ],
  });
}

const plan: CleanupPlan = {
  token: "token",
  scan_id: "scan-1",
  items: [kept, copy].map((entry) => ({
    node_id: entry.node_id,
    path: entry.path,
    path_b64: entry.path_b64,
    category: entry.category,
    safety: entry.safety,
    allocated: entry.allocated,
    is_dir: entry.is_dir,
  })),
  total_allocated: 24,
  warnings: [],
};

let progressHandler: ((event: DuplicateProgressEvent) => void) | null = null;

function panelTree(scanId: string, client: QueryClient) {
  return (
    <QueryClientProvider client={client}>
      <FeedbackProvider>
        <CleanupPanel scanId={scanId} />
        <ConfirmDialog />
      </FeedbackProvider>
    </QueryClientProvider>
  );
}

function renderPanel(scanId = "scan-1") {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const view = render(panelTree(scanId, client));
  return { view, client };
}

describe("CleanupPanel", () => {
  beforeEach(async () => {
    // jsdom has no layout; give the item list a viewport so its virtualizer
    // renders a window instead of nothing.
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(450);
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(800);
    await i18n.changeLanguage("en");
    apiMock.cleanupScan.mockResolvedValue(scan());
    apiMock.cleanupActivity.mockResolvedValue({
      total_bytes: 0,
      total_removed: 0,
      trashed_bytes: 0,
      trashed_removed: 0,
      deleted_bytes: 0,
      deleted_removed: 0,
      unknown_bytes: 0,
      unknown_removed: 0,
      session_count: 0,
      last_at: null,
    });
    apiMock.cleanupPreview.mockResolvedValue(plan);
    apiMock.revealPath.mockResolvedValue(undefined);
    apiMock.openPath.mockResolvedValue(undefined);
    apiMock.openTrash.mockResolvedValue(undefined);
    apiMock.appInfo.mockResolvedValue({
      name: "DustBunny",
      version: "test",
      data_dir: "/tmp",
      home_dir: "/Users/me",
      common_dirs: [],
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
    });
    apiMock.settingsGet.mockResolvedValue(settings);
    apiMock.settingsSet.mockResolvedValue(settings);
    apiMock.setBusy.mockResolvedValue(undefined);
    apiMock.onDuplicatesProgress.mockResolvedValue(() => {});
    apiMock.duplicatesScan.mockResolvedValue(dResult([dGroup()]));
    apiMock.duplicatesApplyRule.mockResolvedValue(dResult([dGroup()]));
    apiMock.duplicatesCancel.mockResolvedValue(undefined);
    apiMock.duplicatesCached.mockResolvedValue(null);
    apiMock.trashInfo.mockResolvedValue({
      supported: false,
      items: 0,
      bytes: 0,
      restricted: false,
    });
    apiMock.trashOverview.mockResolvedValue(null);
    apiMock.onDuplicatesProgress.mockImplementation(
      async (handler: (event: DuplicateProgressEvent) => void) => {
        progressHandler = handler;
        return () => {
          progressHandler = null;
        };
      },
    );
    apiMock.mediaThumbnail.mockResolvedValue("data:image/png;base64,AAAA");
    apiMock.pickFolder.mockResolvedValue(null);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  function trashFixture() {
    const trashFolder = item({
      node_id: 40,
      category: "trash",
      safety: "risky",
      name: ".Trash",
      path: "/Users/me/.Trash",
      is_dir: true,
      size: 2048,
      allocated: 2048,
    });
    apiMock.cleanupScan.mockResolvedValue(
      scan({
        categories: [
          {
            category: "trash",
            label: "Trash",
            count: 1,
            bytes: 2048,
            safe_bytes: 0,
          },
        ],
        items: [trashFolder],
      }),
    );
    apiMock.trashOverview.mockResolvedValue({
      supported: true,
      total_items: 2,
      total_bytes: 2048,
      restricted: false,
      volumes: [],
      entries: [
        {
          name: "report.pdf",
          path: "/Users/me/.Trash/report.pdf",
          path_b64: "cmVwb3J0",
          original_path: "/Users/me/Documents/report.pdf",
          volume_mount: "/",
          volume_name: "Macintosh HD",
          is_dir: false,
          bytes: 1024,
          deleted_at: 1_700_000_000,
          is_external: false,
        },
        {
          name: "Old project",
          path: "/Users/me/.Trash/Old project",
          path_b64: "b2xk",
          volume_mount: "/",
          volume_name: "Macintosh HD",
          is_dir: true,
          bytes: 1024,
          is_external: false,
        },
      ],
    });
  }

  it("lists the Trash on its own, without the generic cleanup list", async () => {
    trashFixture();
    renderPanel();

    expect(await screen.findByText("report.pdf")).toBeInTheDocument();
    expect(screen.getByText("Old project")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Restore" })).toHaveLength(2);
    const head = document.querySelector(".cleanup-ledger-head");
    expect(head).toHaveTextContent(/2.*items · .*2\.05 KB/);
    expect(
      within(head as HTMLElement).getByRole("button", { name: "Empty Trash" }),
    ).toBeInTheDocument();
    expect(
      within(head as HTMLElement).getByRole("button", { name: "Open Trash" }),
    ).toBeInTheDocument();
    expect(screen.queryByText(/in Trash/)).not.toBeInTheDocument();
    expect(
      screen.queryByLabelText("Select for cleanup .Trash"),
    ).not.toBeInTheDocument();
    expect(
      screen.getByText("Select items to restore or delete."),
    ).toBeInTheDocument();
    expect(apiMock.trashInfo).not.toHaveBeenCalled();
  });

  it("draws a skeleton while the Trash is measured", async () => {
    trashFixture();
    let finish: (value: unknown) => void = () => {};
    apiMock.trashOverview.mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    renderPanel();

    expect(await screen.findByText("Measuring the Trash…")).toBeInTheDocument();
    expect(screen.queryByText("report.pdf")).not.toBeInTheDocument();
    expect(
      screen.queryByPlaceholderText(/Search files/),
    ).not.toBeInTheDocument();

    finish({
      supported: true,
      total_items: 0,
      total_bytes: 0,
      restricted: false,
      volumes: [],
      entries: [],
    });
    expect(await screen.findByText("Trash is empty")).toBeInTheDocument();
    expect(screen.queryByText("Measuring the Trash…")).not.toBeInTheDocument();
  });

  it("filters the Trash by name and original location", async () => {
    trashFixture();
    renderPanel();
    await screen.findByText("report.pdf");

    const search = screen.getByPlaceholderText(/Search files/);
    fireEvent.change(search, { target: { value: "documents" } });
    expect(screen.getByText("report.pdf")).toBeInTheDocument();
    expect(screen.queryByText("Old project")).not.toBeInTheDocument();

    fireEvent.change(search, { target: { value: "nothing here" } });
    expect(screen.getByText("No items match this filter.")).toBeInTheDocument();
  });

  it("restores the selected Trash items", async () => {
    trashFixture();
    apiMock.trashRestore.mockResolvedValue({ restored_path: "", bytes: 1024 });
    renderPanel();
    await screen.findByText("report.pdf");

    fireEvent.click(screen.getByRole("button", { name: "Select all items" }));
    const bar = document.querySelector(".selection-bar") as HTMLElement;
    expect(bar).toHaveTextContent(/2\.05 KB/);
    fireEvent.click(within(bar).getByRole("button", { name: "Restore" }));

    await waitFor(() => expect(apiMock.trashRestore).toHaveBeenCalledTimes(2));
    expect(apiMock.trashRestore).toHaveBeenCalledWith("cmVwb3J0");
    expect(apiMock.trashRestore).toHaveBeenCalledWith("b2xk");
    expect(
      await screen.findByText(/Restored\W*2\W* items\./),
    ).toBeInTheDocument();
  });

  it("deletes only the chosen Trash items after confirmation", async () => {
    trashFixture();
    apiMock.trashDelete.mockResolvedValue({
      token: "",
      removed: 1,
      failed: 0,
      bytes: 1024,
      errors: [],
      finished_at: "2026-12-16T00:00:00Z",
    });
    renderPanel();
    await screen.findByText("report.pdf");

    fireEvent.click(
      screen.getByRole("checkbox", { name: "Select for cleanup Old project" }),
    );
    const bar = document.querySelector(".selection-bar") as HTMLElement;
    fireEvent.click(
      within(bar).getByRole("button", { name: "Delete permanently" }),
    );
    const alert = await screen.findByRole("alertdialog");
    expect(alert).toHaveTextContent(/1\W* item \(/);
    expect(apiMock.trashDelete).not.toHaveBeenCalled();
    fireEvent.click(
      within(alert).getByRole("button", { name: "Delete permanently" }),
    );

    await waitFor(() =>
      expect(apiMock.trashDelete).toHaveBeenCalledWith(["b2xk"], true),
    );
  });

  it("shows no selection bar before duplicates have been searched", async () => {
    renderPanel();
    await screen.findByRole("button", { name: /Old files/ });
    expect(
      screen.getByText("Select at least one item to review."),
    ).toBeInTheDocument();

    fireEvent.click(
      await screen.findByRole("button", {
        name: /Duplicate files.*Not checked yet/,
      }),
    );
    await screen.findByRole("button", { name: "Find duplicates" });
    expect(
      screen.queryByText("Select at least one item to review."),
    ).not.toBeInTheDocument();
  });

  it("waits for the user to start the duplicate search", async () => {
    renderPanel();
    const rail = await screen.findByRole("button", {
      name: /Duplicate files.*Not checked yet/,
    });
    fireEvent.click(rail);

    const start = await screen.findByRole("button", {
      name: "Find duplicates",
    });
    expect(apiMock.duplicatesScan).not.toHaveBeenCalled();

    fireEvent.click(start);
    expect(apiMock.duplicatesScan).toHaveBeenCalledWith(
      "scan-1",
      false,
      "oldest",
      null,
    );
    expect(
      await screen.findByRole("button", { name: /archive-a\.mov.*2 copies/ }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Find duplicates" }),
    ).not.toBeInTheDocument();
  });

  it("shows search progress in the panel and the rail", async () => {
    let finish: ((value: DuplicateScanResult) => void) | undefined;
    apiMock.duplicatesScan.mockImplementationOnce(
      () =>
        new Promise<DuplicateScanResult>((resolve) => {
          finish = resolve;
        }),
    );
    renderPanel();
    fireEvent.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );
    await waitFor(() => expect(progressHandler).not.toBeNull());

    act(() => {
      progressHandler?.({
        scan_id: "scan-1",
        phase: "exact",
        done: 250,
        total: 1000,
      });
    });
    const bars = await screen.findAllByRole("progressbar", {
      name: "Duplicate search progress",
    });
    expect(bars).toHaveLength(2);
    for (const bar of bars) expect(bar).toHaveAttribute("aria-valuenow", "25");
    expect(
      screen.getByText(
        (_, node) =>
          node?.classList.contains("duplicate-progress-count") === true &&
          node.textContent?.replace(/[\u2066-\u2069]/g, "") ===
            "Compared 250 of 1,000 files",
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /Duplicate files.*Comparing… 25%/ }),
    ).toBeInTheDocument();

    act(() => {
      progressHandler?.({
        scan_id: "scan-1",
        phase: "similar",
        done: 30,
        total: 40,
      });
    });
    for (const bar of screen.getAllByRole("progressbar")) {
      expect(bar).toHaveAttribute("aria-valuenow", "75");
    }
    expect(screen.getByText("Looking for similar photos…")).toBeInTheDocument();

    await act(async () => {
      finish?.(dResult([dGroup()]));
    });
    await waitFor(() =>
      expect(screen.queryAllByRole("progressbar")).toHaveLength(0),
    );
  });

  it("restores the last duplicate search without searching again", async () => {
    apiMock.duplicatesCached.mockResolvedValue(dResult([dGroup()]));
    renderPanel();
    fireEvent.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );

    expect(
      await screen.findByRole("button", { name: /archive-a\.mov.*2 copies/ }),
    ).toBeInTheDocument();
    expect(apiMock.duplicatesScan).not.toHaveBeenCalled();
    expect(
      screen.getByRole("button", { name: "Search again" }),
    ).toBeInTheDocument();
  });

  it("selects the first rail category and leaves safe items unchecked by default", async () => {
    const artifact = item({
      node_id: 30,
      category: "developer_artifacts",
      name: "node_modules",
      path: "/fixture/project/node_modules",
      safety: "review",
      allocated: 40_000,
      size: 40_000,
    });
    const cache = item({
      node_id: 31,
      category: "caches",
      name: "app-cache",
      path: "/fixture/Library/Caches/app-cache",
      safety: "safe",
      allocated: 4_000,
      size: 4_000,
    });
    const log = item({
      node_id: 32,
      category: "logs",
      name: "old.log",
      path: "/fixture/Library/Logs/old.log",
      safety: "safe",
      allocated: 1_000,
      size: 1_000,
    });
    apiMock.cleanupScan.mockResolvedValue(
      scan({
        categories: [
          {
            category: "developer_artifacts",
            label: "Developer artifacts",
            count: 1,
            bytes: 40_000,
            safe_bytes: 0,
          },
          {
            category: "caches",
            label: "Application caches",
            count: 1,
            bytes: 4_000,
            safe_bytes: 4_000,
          },
          {
            category: "logs",
            label: "Old logs",
            count: 1,
            bytes: 1_000,
            safe_bytes: 1_000,
          },
        ],
        items: [artifact, cache, log],
      }),
    );

    renderPanel();

    const cachesButton = await screen.findByRole("button", {
      name: /Application caches/,
    });
    const devButton = screen.getByRole("button", {
      name: /Developer artifacts/,
    });
    expect(cachesButton).toHaveAttribute("aria-pressed", "true");
    expect(devButton).toHaveAttribute("aria-pressed", "false");
    expect(
      screen.getByRole("heading", { name: "Application caches" }),
    ).toBeInTheDocument();

    const cacheCheckbox = screen.getByLabelText("Select for cleanup app-cache");
    expect(cacheCheckbox).not.toBeChecked();
    expect(screen.queryByText("Safe to remove")).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Review cleanup" }),
    ).not.toBeInTheDocument();
  });

  it("groups the copies, leaves them unselected, and expands on click", async () => {
    renderPanel();
    fireEvent.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );

    const group = await screen.findByRole("button", {
      name: /archive-a\.mov.*2 copies/,
    });
    expect(group).toHaveAttribute("aria-expanded", "false");
    expect(group).toHaveTextContent("0 selected");
    expect(
      screen.queryByLabelText("Select for cleanup archive-b.mov (Extra copy)"),
    ).not.toBeInTheDocument();

    fireEvent.click(group);
    await waitFor(() => expect(group).toHaveAttribute("aria-expanded", "true"));

    const keptCheckbox = await screen.findByLabelText(
      "Select for cleanup archive-a.mov (Kept)",
    );
    const extraCheckbox = screen.getByLabelText(
      "Select for cleanup archive-b.mov (Extra copy)",
    );
    expect(keptCheckbox).not.toBeChecked();
    expect(extraCheckbox).not.toBeChecked();

    fireEvent.click(screen.getByRole("button", { name: "Select all extras" }));
    await waitFor(() => expect(extraCheckbox).toBeChecked());
    expect(keptCheckbox).not.toBeChecked();

    fireEvent.click(keptCheckbox);
    expect(keptCheckbox).toBeChecked();

    const reviewButton = screen.getByRole("button", {
      name: "Review cleanup",
    });
    expect(reviewButton).toHaveClass("primary", "small");
    fireEvent.click(reviewButton);
    expect(
      await screen.findByText(/Every copy in a duplicate group is selected/),
    ).toBeInTheDocument();
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText("Original copy")).toBeInTheDocument();
    expect(within(dialog).getByText("Extra copy")).toBeInTheDocument();
  });

  it("labels a kept copy selected on its own as the original copy", async () => {
    renderPanel();
    fireEvent.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: /archive-a\.mov.*2 copies/ }),
    );
    fireEvent.click(
      await screen.findByLabelText("Select for cleanup archive-a.mov (Kept)"),
    );
    fireEvent.click(screen.getByRole("button", { name: "Review cleanup" }));

    const dialog = await screen.findByRole("dialog");
    const badge = within(dialog).getByText("Original copy");
    fireEvent.pointerMove(badge, { pointerType: "mouse" });
    expect(
      await screen.findByText(
        "This is the copy DustBunny keeps by default. Another identical copy will remain.",
      ),
    ).toBeInTheDocument();
    expect(within(dialog).queryByText("Kept")).not.toBeInTheDocument();
  });

  it("shows only the idle hint until something is selected", async () => {
    renderPanel();
    await screen.findByRole("button", { name: /Old files/ });

    expect(
      screen.getByText("Select at least one item to review."),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Review cleanup" }),
    ).not.toBeInTheDocument();

    fireEvent.click(screen.getByLabelText(/Select for cleanup archive-a\.mov/));
    await waitFor(() =>
      expect(
        screen.queryByText("Select at least one item to review."),
      ).not.toBeInTheDocument(),
    );
    expect(
      screen.getByRole("button", { name: "Review cleanup" }),
    ).toBeEnabled();
  });

  it("hides safe selection in a review-only category without a message", async () => {
    renderPanel();
    await screen.findByRole("button", { name: /Duplicate files/ });
    expect(
      screen.queryByRole("button", { name: "Select safe items" }),
    ).not.toBeInTheDocument();
    expect(screen.queryByText(/No safe items/)).not.toBeInTheDocument();
    expect(
      screen.queryByText("Only safe items are selected by default."),
    ).not.toBeInTheDocument();
  });

  it("offers only the file types the category holds", async () => {
    const photo = item({
      node_id: 3,
      category: "old_files",
      name: "photo.png",
      path: "/fixture/photo.png",
      file_type: "image",
    });
    apiMock.cleanupScan.mockResolvedValue(scan({ items: [kept, photo] }));
    renderPanel();
    fireEvent.click(await screen.findByRole("button", { name: /Old files/ }));

    expect(await screen.findByText("photo.png")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "All" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Videos" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Images" })).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Other" }),
    ).not.toBeInTheDocument();
  });

  it("hides the type filters when a category holds no items", async () => {
    apiMock.cleanupActivity.mockResolvedValue({
      total_bytes: 0,
      total_removed: 0,
      trashed_bytes: 0,
      trashed_removed: 0,
      deleted_bytes: 0,
      deleted_removed: 0,
      unknown_bytes: 0,
      unknown_removed: 0,
      session_count: 0,
      last_at: null,
    });
    apiMock.cleanupScan.mockResolvedValue(
      scan({
        categories: [
          {
            category: "old_files",
            label: "Old files",
            count: 1,
            bytes: 12,
            safe_bytes: 0,
          },
          {
            category: "ai_tools",
            label: "AI tools",
            count: 0,
            bytes: 0,
            safe_bytes: 0,
          },
        ],
      }),
    );
    renderPanel();
    fireEvent.click(await screen.findByRole("button", { name: /AI tools/ }));

    expect(
      screen.queryByRole("group", { name: "Filter by type" }),
    ).not.toBeInTheDocument();
  });

  it("hides the type filters when every item shares one type", async () => {
    renderPanel();
    fireEvent.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );

    expect(
      await screen.findByRole("button", { name: /archive-a\.mov.*2 copies/ }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("group", { name: "Filter by type" }),
    ).not.toBeInTheDocument();
  });

  it("filters by file type and searches names and paths", async () => {
    const photo = item({
      node_id: 3,
      category: "old_files",
      name: "photo.png",
      path: "/fixture/photo.png",
      file_type: "image",
    });
    apiMock.cleanupScan.mockResolvedValue(scan({ items: [kept, photo] }));
    renderPanel();
    fireEvent.click(await screen.findByRole("button", { name: /Old files/ }));

    expect(
      await screen.findByRole("checkbox", {
        name: "Select for cleanup archive-a.mov",
      }),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Images" }));
    expect(
      screen.queryByRole("checkbox", { name: /archive-a\.mov/ }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("checkbox", { name: /photo\.png/ }),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Videos" }));
    expect(
      await screen.findByRole("checkbox", { name: /archive-a\.mov/ }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("checkbox", { name: /photo\.png/ }),
    ).not.toBeInTheDocument();

    const search = screen.getByLabelText(/Search files/);
    fireEvent.change(search, { target: { value: "nope" } });
    expect(
      screen.queryByRole("checkbox", { name: /archive-a\.mov/ }),
    ).not.toBeInTheDocument();
    expect(screen.getByText("No items match this filter.")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "All" }));
    fireEvent.change(search, { target: { value: "photo.png" } });
    expect(
      await screen.findByRole("checkbox", { name: /photo\.png/ }),
    ).toBeInTheDocument();

    fireEvent.change(search, { target: { value: "" } });
    expect(
      await screen.findByRole("checkbox", { name: /archive-a\.mov/ }),
    ).toBeInTheDocument();
  });

  it("notes when the duplicate pass stopped at its budget", async () => {
    apiMock.cleanupScan.mockResolvedValue(scan({ duplicates_truncated: true }));
    renderPanel();
    fireEvent.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );
    expect(
      await screen.findByText(/Duplicate scanning reached its size limit/),
    ).toBeInTheDocument();
  });

  it("does not warn when only the kept copy is selected", async () => {
    renderPanel();
    fireEvent.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: /archive-a\.mov.*2 copies/ }),
    );

    const extraCheckbox = await screen.findByLabelText(
      "Select for cleanup archive-b.mov (Extra copy)",
    );
    expect(extraCheckbox).not.toBeChecked();

    fireEvent.click(
      await screen.findByLabelText("Select for cleanup archive-a.mov (Kept)"),
    );

    fireEvent.click(screen.getByRole("button", { name: "Review cleanup" }));
    const dialog = await screen.findByRole("dialog");
    expect(
      within(dialog).queryByText(/Every copy in a duplicate group is selected/),
    ).not.toBeInTheDocument();
    expect(within(dialog).getByText("Original copy")).toBeInTheDocument();
  });

  it("keeps the duplicate category visible when a partial pass found nothing", async () => {
    apiMock.duplicatesScan.mockResolvedValue(dResult([]));
    apiMock.cleanupScan.mockResolvedValue(
      scan({
        categories: [
          {
            category: "old_files",
            label: "Old files",
            count: 1,
            bytes: 12,
            safe_bytes: 0,
          },
          {
            category: "duplicates",
            label: "Duplicate files",
            count: 0,
            bytes: 0,
            safe_bytes: 0,
          },
        ],
        items: [kept],
        duplicates_truncated: true,
        truncated_categories: [],
      }),
    );
    renderPanel();
    fireEvent.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );
    expect(
      await screen.findByText(/Duplicate scanning reached its size limit/),
    ).toBeInTheDocument();
    expect(
      screen.getByText("No reclaimable items in this category."),
    ).toBeInTheDocument();
  });

  it("notes a partial list only on the categories that lost items", async () => {
    const large = item({
      node_id: 30,
      category: "large_files",
      name: "disk.vhdx",
      path: "/fixture/disk.vhdx",
    });
    apiMock.cleanupScan.mockResolvedValue(
      scan({
        categories: [
          {
            category: "old_files",
            label: "Old files",
            count: 1,
            bytes: 12,
            safe_bytes: 0,
          },
          {
            category: "large_files",
            label: "Large files",
            count: 1,
            bytes: 12,
            safe_bytes: 0,
          },
        ],
        items: [kept, large],
        truncated: true,
        truncated_categories: ["old_files"],
      }),
    );
    renderPanel();

    fireEvent.click(await screen.findByRole("button", { name: /Large files/ }));
    expect(await screen.findByText("disk.vhdx")).toBeInTheDocument();
    expect(
      screen.queryByText(/Smaller ones aren.t listed/),
    ).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Old files/ }));
    expect(
      await screen.findByText(/Smaller ones aren.t listed/),
    ).toBeInTheDocument();
  });

  it("shows the new categories with selected totals and a definition on hover", async () => {
    const ai = item({
      node_id: 20,
      category: "ai_tools",
      name: "Claude",
      path: "/fixture/Library/Caches/Claude",
      safety: "review",
      allocated: 4096,
      size: 4096,
      is_dir: true,
      file_type: "other",
    });
    const leftover = item({
      node_id: 21,
      category: "app_leftovers",
      name: "GoneApp",
      path: "/fixture/Library/Application Support/GoneApp",
      safety: "review",
      allocated: 2048,
      size: 2048,
      is_dir: true,
      file_type: "other",
    });
    apiMock.cleanupScan.mockResolvedValue(
      scan({
        categories: [
          {
            category: "ai_tools",
            label: "AI tools",
            count: 1,
            bytes: 4096,
            safe_bytes: 0,
          },
          {
            category: "app_leftovers",
            label: "Uninstalled app leftovers",
            count: 1,
            bytes: 2048,
            safe_bytes: 0,
          },
        ],
        items: [ai, leftover],
      }),
    );

    renderPanel();
    const aiButton = await screen.findByRole("button", { name: /AI tools/ });
    const railText = (element: HTMLElement) =>
      element.textContent?.replace(/[\u2066-\u2069]/g, "") ?? "";
    expect(railText(aiButton)).toContain("0 B / 4.1 KB");
    expect(
      screen.queryByText(/Caches and downloaded models from AI tools/),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("heading", { name: "AI tools" }),
    ).toBeInTheDocument();
    fireEvent.focus(
      screen.getByRole("button", { name: "About this category" }),
    );
    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      /Caches and downloaded models from AI tools/,
    );

    fireEvent.click(screen.getByRole("button", { name: "Select all items" }));
    await waitFor(() =>
      expect(railText(aiButton)).toContain("4.1 KB / 4.1 KB"),
    );

    fireEvent.click(
      screen.getByRole("button", { name: /Uninstalled app leftovers/ }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Select all items" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Review cleanup" }));
    expect(
      await screen.findByText(
        /Leftover app data may still contain settings or documents/,
      ),
    ).toBeInTheDocument();
  });

  it("applies a new keep rule in memory and never checks the kept copy", async () => {
    const user = userEvent.setup();
    apiMock.cleanupScan.mockResolvedValue(richScan());
    const defaultGroup = dGroup();
    const swapped = dResult([
      {
        ...defaultGroup,
        members: [
          { ...defaultGroup.members[0]!, kept: false },
          { ...defaultGroup.members[1]!, kept: true },
        ],
      },
    ]);
    apiMock.duplicatesApplyRule.mockResolvedValue(swapped);

    renderPanel();
    await user.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );

    const group = await screen.findByRole("button", {
      name: /archive-a\.mov.*2 copies/,
    });
    await user.click(group);

    const keptBox = await screen.findByLabelText(
      "Select for cleanup archive-a.mov (Kept)",
    );
    const extraBox = screen.getByLabelText(
      "Select for cleanup archive-b.mov (Extra copy)",
    );
    await user.click(screen.getByRole("button", { name: "Select all extras" }));
    expect(extraBox).toBeChecked();
    expect(keptBox).not.toBeChecked();

    await user.click(screen.getByRole("combobox", { name: "Keep rule" }));
    await user.click(screen.getByRole("option", { name: "Newest first" }));

    await waitFor(() =>
      expect(apiMock.duplicatesApplyRule).toHaveBeenCalledWith(
        "scan-1",
        "newest",
        null,
      ),
    );
    await waitFor(() => expect(extraBox).not.toBeChecked());
    expect(keptBox).not.toBeChecked();
    expect(
      screen.getByLabelText("Select for cleanup archive-b.mov (Kept)"),
    ).toBe(extraBox);
    expect(
      screen.getByLabelText("Select for cleanup archive-a.mov (Extra copy)"),
    ).toBe(keptBox);
    const copyRow = extraBox.closest(".duplicate-member");
    expect(copyRow).not.toBeNull();
    expect(
      within(copyRow as HTMLElement).getByText("Kept"),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Select all extras" }));
    expect(keptBox).toBeChecked();
    expect(extraBox).not.toBeChecked();

    await user.click(screen.getByRole("button", { name: "Review cleanup" }));
    await waitFor(() => expect(apiMock.cleanupPreview).toHaveBeenCalled());
    const previewCall = apiMock.cleanupPreview.mock.calls.at(-1);
    expect(previewCall?.[0]).toBe("scan-1");
    expect(
      (previewCall?.[1] as Array<{ node_id: number }>).map(
        (entry) => entry.node_id,
      ),
    ).toEqual([1]);
  });

  it("shows the similar-photo pass progress and cancels it", async () => {
    const user = userEvent.setup();
    apiMock.cleanupScan.mockResolvedValue(richScan());
    apiMock.duplicatesScan.mockResolvedValue(dResult([dGroup()]));

    renderPanel();
    await user.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );
    await screen.findByRole("button", {
      name: /archive-a\.mov.*2 copies/,
    });

    let resolveScan: ((value: DuplicateScanResult) => void) | undefined;
    apiMock.duplicatesScan.mockImplementationOnce(
      () =>
        new Promise<DuplicateScanResult>((resolve) => {
          resolveScan = resolve;
        }),
    );
    const similarResult = dResult([dGroup()], {
      similar: {
        enabled: true,
        truncated: true,
        canceled: true,
        scanned_images: 4,
        duration_ms: 120,
      },
    });

    await user.click(screen.getByRole("button", { name: "Search options" }));
    const options = await screen.findByRole("dialog", {
      name: "Duplicate search options",
    });
    await user.click(
      within(options).getByRole("switch", { name: "Include similar photos" }),
    );
    await user.click(within(options).getByRole("button", { name: "Apply" }));
    expect(apiMock.duplicatesScan).toHaveBeenLastCalledWith(
      "scan-1",
      true,
      "oldest",
      null,
      expect.objectContaining({ algorithm: "d_hash", threshold_pct: 90 }),
    );
    expect(screen.getByText("Similar photos")).toBeInTheDocument();
    expect(
      await screen.findAllByText("Comparing duplicates…"),
    ).not.toHaveLength(0);
    expect(apiMock.settingsSet).toHaveBeenCalledWith(
      expect.objectContaining({ similar_media_enabled: true }),
    );

    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(apiMock.duplicatesCancel).toHaveBeenCalledWith("scan-1");

    await act(async () => {
      resolveScan?.(similarResult);
    });
    await waitFor(() =>
      expect(screen.queryAllByText("Comparing duplicates…")).toHaveLength(0),
    );
    expect(
      screen.getByText(/similar-photo pass reached its budget/),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/similar-photo pass was canceled/),
    ).toBeInTheDocument();
  });

  it("selects and clears only duplicate extras", async () => {
    const user = userEvent.setup();
    apiMock.cleanupScan.mockResolvedValue(richScan());
    const first = dGroup();
    const second = dGroup({
      group_id: 2,
      members: [
        dMember({
          node_id: 3,
          name: "photo-c.jpg",
          path: "/fixture/dupes/photo-c.jpg",
          file_type: "image",
          dimensions: [1920, 1080],
          kept: true,
        }),
        dMember({
          node_id: 4,
          name: "photo-d.jpg",
          path: "/fixture/dupes/photo-d.jpg",
          file_type: "image",
          dimensions: [1280, 720],
        }),
      ],
    });
    apiMock.duplicatesScan.mockResolvedValue(dResult([first, second]));

    renderPanel();
    await user.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );
    const firstGroup = await screen.findByRole("button", {
      name: /archive-a\.mov.*2 copies/,
    });
    const secondGroup = screen.getByRole("button", {
      name: /photo-c\.jpg.*2 copies/,
    });
    await user.click(firstGroup);
    await user.click(secondGroup);

    const boxes = {
      one: await screen.findByLabelText(
        "Select for cleanup archive-a.mov (Kept)",
      ),
      two: screen.getByLabelText(
        "Select for cleanup archive-b.mov (Extra copy)",
      ),
      three: screen.getByLabelText("Select for cleanup photo-c.jpg (Kept)"),
      four: screen.getByLabelText(
        "Select for cleanup photo-d.jpg (Extra copy)",
      ),
    };

    await user.click(screen.getByRole("button", { name: "Select all extras" }));
    expect(boxes.two).toBeChecked();
    expect(boxes.four).toBeChecked();
    expect(boxes.one).not.toBeChecked();
    expect(boxes.three).not.toBeChecked();

    await user.click(screen.getByRole("button", { name: "Clear selection" }));
    expect(boxes.two).not.toBeChecked();
    expect(boxes.four).not.toBeChecked();

    await user.click(screen.getByRole("button", { name: /Old files/ }));
    const oldFile = await screen.findByLabelText("Select for cleanup old.log");
    await user.click(oldFile);
    expect(oldFile).toBeChecked();

    await user.click(screen.getByRole("button", { name: /Duplicate files/ }));
    await user.click(
      await screen.findByRole("button", { name: "Select all extras" }),
    );
    await user.click(screen.getByRole("button", { name: "Clear selection" }));
    await user.click(screen.getByRole("button", { name: /Old files/ }));
    expect(
      await screen.findByLabelText("Select for cleanup old.log"),
    ).toBeChecked();
  });

  it("reports an ignored path in the ledger line with an undo", async () => {
    const user = userEvent.setup();
    apiMock.cleanupIgnoreAdd.mockResolvedValue(settings);
    apiMock.cleanupIgnoreRemove.mockResolvedValue(settings);
    renderPanel();

    const checkbox = await screen.findByLabelText(
      "Select for cleanup archive-a.mov",
    );
    const row = checkbox.closest('[role="listitem"]')!;
    fireEvent.contextMenu(row.firstElementChild!);
    await user.click(
      await screen.findByRole("menuitem", { name: "Ignore this path" }),
    );

    const notice = await waitFor(() => {
      const node = document.querySelector(".floating-callout");
      expect(node).not.toBeNull();
      return node as HTMLElement;
    });
    expect(notice).toHaveTextContent("Path added to protected list");
    expect(notice).toHaveTextContent("/fixture/dupes/archive-a.mov");
    expect(apiMock.cleanupIgnoreAdd).toHaveBeenCalledWith(
      "/fixture/dupes/archive-a.mov",
    );

    fireEvent.click(within(notice).getByText("Undo"));
    await waitFor(() =>
      expect(apiMock.cleanupIgnoreRemove).toHaveBeenCalledWith(
        "/fixture/dupes/archive-a.mov",
      ),
    );
    await waitFor(() =>
      expect(document.querySelector(".floating-callout")).toBeNull(),
    );
  });

  it("puts an ignored path back when the undo fails", async () => {
    const user = userEvent.setup();
    apiMock.cleanupIgnoreAdd.mockResolvedValue(settings);
    apiMock.cleanupIgnoreRemove.mockRejectedValue(
      new Error("the protected list is read-only"),
    );
    renderPanel();

    const checkbox = await screen.findByLabelText(
      "Select for cleanup archive-a.mov",
    );
    expect(checkbox).toBeInTheDocument();
    const row = checkbox.closest('[role="listitem"]')!;
    fireEvent.contextMenu(row.firstElementChild!);
    await user.click(
      await screen.findByRole("menuitem", { name: "Ignore this path" }),
    );
    const notice = await waitFor(() => {
      const node = document.querySelector(".floating-callout");
      expect(node).not.toBeNull();
      return node as HTMLElement;
    });

    fireEvent.click(within(notice).getByText("Undo"));

    expect(
      await screen.findByText(/the protected list is read-only/),
    ).toBeInTheDocument();
    expect(
      screen.queryByLabelText("Select for cleanup archive-a.mov"),
      "the path is still ignored on disk, so it stays out of the list",
    ).toBeNull();
  });

  it("reports a failed cloud eviction in the ledger", async () => {
    const user = userEvent.setup();
    apiMock.cleanupScan.mockResolvedValue(
      scan({
        categories: [
          {
            category: "cloud_local_copies",
            label: "Downloaded cloud copies",
            count: 1,
            bytes: 12,
            safe_bytes: 0,
          },
        ],
        items: [
          item({
            node_id: 11,
            category: "cloud_local_copies",
            name: "cloud.mov",
            path: "/fixture/cloud.mov",
          }),
        ],
      }),
    );
    apiMock.reclaimEvictCloud.mockRejectedValue(new Error("eviction failed"));
    renderPanel();

    await user.click(
      await screen.findByLabelText("Select for cleanup cloud.mov"),
    );
    await user.click(
      screen.getByRole("button", { name: "Evict local copies" }),
    );

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveClass("inline-feedback");
    expect(alert).toHaveTextContent("Could not evict cloud copies");
    expect(alert).toHaveTextContent("eviction failed");
  });

  it("drops the previous scan's duplicate groups when another scan opens", async () => {
    apiMock.cleanupScan.mockImplementation((id: string) =>
      Promise.resolve(
        id === "scan-a"
          ? scan({ scan_id: "scan-a" })
          : duplicateOnlyScan("scan-b"),
      ),
    );
    apiMock.duplicatesScan.mockResolvedValue(
      dResult([previousScanGroup()], { scan_id: "scan-a" }),
    );

    const { view, client } = renderPanel("scan-a");
    fireEvent.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );
    expect(
      await screen.findByRole("button", {
        name: /scan-a-kept\.mov.*2 copies/,
      }),
    ).toBeInTheDocument();

    view.rerender(panelTree("scan-b", client));
    await screen.findByRole("button", { name: /Duplicate files/ });

    expect(
      screen.queryByRole("button", {
        name: /scan-a-kept\.mov.*2 copies/,
      }),
    ).not.toBeInTheDocument();
  });

  it("ignores a duplicate result from the previous scan that resolves after the switch", async () => {
    apiMock.cleanupScan.mockImplementation((id: string) =>
      Promise.resolve(
        id === "scan-a"
          ? scan({ scan_id: "scan-a" })
          : duplicateOnlyScan("scan-b"),
      ),
    );
    let finish: ((value: DuplicateScanResult) => void) | undefined;
    apiMock.duplicatesScan.mockImplementationOnce(
      () =>
        new Promise<DuplicateScanResult>((resolve) => {
          finish = resolve;
        }),
    );

    const { view, client } = renderPanel("scan-a");
    fireEvent.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    fireEvent.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );
    await waitFor(() =>
      expect(apiMock.duplicatesScan).toHaveBeenCalledWith(
        "scan-a",
        false,
        "oldest",
        null,
      ),
    );

    view.rerender(panelTree("scan-b", client));
    await waitFor(() =>
      expect(apiMock.cleanupScan).toHaveBeenCalledWith("scan-b"),
    );
    await screen.findByRole("button", { name: /Duplicate files/ });

    await act(async () => {
      finish?.(dResult([previousScanGroup()], { scan_id: "scan-a" }));
    });

    expect(
      screen.queryByRole("button", {
        name: /scan-a-kept\.mov.*2 copies/,
      }),
    ).not.toBeInTheDocument();
  });
});

describe("CleanupPanel result", () => {
  beforeEach(async () => {
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(450);
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(800);
    await i18n.changeLanguage("en");
    apiMock.setBusy.mockResolvedValue(undefined);
    apiMock.onDuplicatesProgress.mockResolvedValue(() => {});
    apiMock.duplicatesScan.mockResolvedValue(dResult([dGroup()]));
    apiMock.duplicatesCached.mockResolvedValue(null);
    apiMock.cleanupScan.mockResolvedValue(
      scan({
        categories: [
          {
            category: "old_files",
            label: "Old files",
            count: 1,
            bytes: 12,
            safe_bytes: 12,
          },
        ],
        items: [{ ...kept, safety: "safe" }],
      }),
    );
    apiMock.cleanupPreview.mockResolvedValue({
      ...plan,
      items: [
        {
          node_id: kept.node_id,
          path: kept.path,
          path_b64: kept.path_b64,
          category: "old_files",
          safety: "safe",
          allocated: 12,
          is_dir: false,
        },
      ],
      total_allocated: 12,
    });
    apiMock.cleanupExecute.mockResolvedValue({
      token: "token",
      removed: 1,
      failed: 0,
      bytes: 12,
      errors: [],
      finished_at: "2026-11-05T00:00:00Z",
    });
    apiMock.cleanupActivity.mockResolvedValue({
      total_bytes: 34 * 1000 ** 3,
      total_removed: 120,
      trashed_bytes: 30 * 1000 ** 3,
      trashed_removed: 100,
      deleted_bytes: 4 * 1000 ** 3,
      deleted_removed: 20,
      unknown_bytes: 0,
      unknown_removed: 0,
      session_count: 7,
      last_at: "2026-11-01T00:00:00Z",
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("states what the review will re-check before it runs", async () => {
    renderPanel();

    await userEvent.click(
      await screen.findByRole("button", { name: "Select safe items" }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Review cleanup" }),
    );

    const ledger = await screen.findByText(/re-checked/);
    expect(ledger.textContent).toContain("12 B");
    expect(ledger.textContent).toContain("Move to Trash");
  });

  async function execute(mode: "trash" | "permanent") {
    renderPanel();
    await userEvent.click(
      await screen.findByRole("button", { name: "Select safe items" }),
    );
    await userEvent.click(
      screen.getByRole("button", { name: "Review cleanup" }),
    );
    if (mode === "permanent") {
      await userEvent.click(
        screen.getByRole("button", { name: "Delete permanently" }),
      );
      await userEvent.click(
        await screen.findByRole("button", { name: /Delete .* permanently/ }),
      );
      const alert = await screen.findByRole("alertdialog");
      await userEvent.click(
        within(alert).getByRole("button", { name: "Delete permanently" }),
      );
    } else {
      await userEvent.click(
        screen.getByRole("button", { name: /Move .* to Trash/ }),
      );
    }
    await screen.findByText("Cleanup finished");
  }

  it("drops the executed rows from the trash tray", async () => {
    apiMock.setBusy.mockResolvedValue(undefined);
    const queued = (id: number, path: string): NodeRow => ({
      id,
      name: path.split("/").pop() ?? path,
      path,
      kind: "file",
      size: 12,
      allocated: 12,
      mtime: 1_700_000_000,
      file_count: 0,
      flags: 0,
      is_dir: false,
    });
    useTrashQueue.setState({
      scanId: "scan-1",
      rows: [queued(kept.node_id, kept.path), queued(99, "/fixture/other.mov")],
    });

    await execute("trash");

    expect(useTrashQueue.getState().rows.map((row) => row.id)).toEqual([99]);
  });

  it("never calls trashed bytes reclaimed and points at the Trash", async () => {
    await execute("trash");

    expect(screen.getByText("1 item moved to Trash")).toBeInTheDocument();
    expect(
      screen.getByText(i18n.t("cleanup.resultTrashNote")),
    ).toBeInTheDocument();
    expect(screen.queryByText(/reclaimed/i)).not.toBeInTheDocument();

    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByRole("button", { name: "Close" })).toHaveClass(
      "dialog-close-corner",
    );
    const showTrashButton = within(dialog).getByRole("button", {
      name: "Show Trash",
    });
    const doneButton = within(dialog).getByRole("button", { name: "Done" });
    expect(showTrashButton.closest(".dialog-actions")).toBe(
      doneButton.closest(".dialog-actions"),
    );

    await userEvent.click(showTrashButton);
    expect(apiMock.openTrash).toHaveBeenCalled();
  });

  it("reloads the duplicate search after a failed zero-loss run", async () => {
    const user = userEvent.setup();
    apiMock.duplicatesDeduplicateZeroLoss.mockRejectedValue(
      new Error("the clone could not be made"),
    );
    renderPanel();

    await user.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Select all extras" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Deduplicate (zero-loss)" }),
    );
    const confirm = await screen.findByRole("alertdialog");
    await user.click(
      within(confirm).getByRole("button", { name: "Deduplicate (zero-loss)" }),
    );

    expect(
      await screen.findByText(/the clone could not be made/),
    ).toBeInTheDocument();
    await waitFor(() =>
      expect(
        apiMock.duplicatesScan.mock.calls.length,
        "a partial run must reload the duplicate data it changed",
      ).toBeGreaterThan(1),
    );
  });

  it("takes the pruned duplicate search after a cleanup instead of searching again", async () => {
    apiMock.duplicatesCached.mockClear();
    await execute("trash");

    await waitFor(() =>
      expect(apiMock.duplicatesCached.mock.calls.length).toBeGreaterThan(1),
    );
    expect(apiMock.duplicatesScan).not.toHaveBeenCalled();
  });

  it("splits permanently deleted bytes from bytes waiting in the Trash", async () => {
    await execute("trash");

    const total = screen.getByText(/All time:/);
    const text = (total.textContent ?? "").replace(/[\u2066\u2069]/g, "");
    expect(text).toContain("4 GB deleted permanently");
    expect(text).toContain("30 GB in the Trash");
    expect(text).not.toContain("earlier cleanups");
  });

  it("accounts for journal lines written before the mode was recorded", async () => {
    apiMock.cleanupActivity.mockResolvedValue({
      total_bytes: 36 * 1000 ** 3,
      total_removed: 121,
      trashed_bytes: 30 * 1000 ** 3,
      trashed_removed: 100,
      deleted_bytes: 4 * 1000 ** 3,
      deleted_removed: 20,
      unknown_bytes: 2 * 1000 ** 3,
      unknown_removed: 1,
      session_count: 8,
      last_at: "2026-11-02T00:00:00Z",
    });
    await execute("trash");

    const total = screen.getByText(/All time:/);
    const text = (total.textContent ?? "").replace(/[\u2066\u2069]/g, "");
    expect(text).toContain("2 GB from earlier cleanups");
  });

  it("names the permanent deletion for this run", async () => {
    apiMock.cleanupExecute.mockResolvedValue({
      token: "token",
      removed: 1,
      failed: 0,
      bytes: 12,
      errors: [],
      finished_at: "2026-11-05T00:00:00Z",
    });
    await execute("permanent");

    expect(screen.getByText("1 item deleted permanently")).toBeInTheDocument();
    expect(
      screen.queryByText(i18n.t("cleanup.resultTrashNote")),
    ).not.toBeInTheDocument();
  });

  it("selects and deselects all visible items from the ledger actions", async () => {
    const user = userEvent.setup();
    apiMock.cleanupScan.mockResolvedValue(scan());
    renderPanel();

    const selectAll = await screen.findByRole("button", {
      name: "Select all items",
    });
    const deselectAll = screen.getByRole("button", { name: "Deselect all" });

    expect(selectAll).toBeEnabled();
    expect(deselectAll).toBeDisabled();

    await user.click(selectAll);
    expect(selectAll).toBeDisabled();
    expect(deselectAll).toBeEnabled();
    const bar = document.querySelector(".selection-bar") as HTMLElement;
    expect(within(bar).getByText("archive-a.mov")).toBeInTheDocument();
    expect(within(bar).queryByText("1 selected")).not.toBeInTheDocument();

    await user.click(deselectAll);
    expect(selectAll).toBeEnabled();
    expect(deselectAll).toBeDisabled();
    expect(within(bar).queryByText("archive-a.mov")).not.toBeInTheDocument();
    expect(
      screen.getByText("Select at least one item to review."),
    ).toBeInTheDocument();
  });

  it("releases only its own quit guard hold when it unmounts", async () => {
    const holders = new Set<string>(["debloat"]);
    apiMock.setBusy.mockClear();
    apiMock.setBusy.mockImplementation(async (key: string, busy: boolean) => {
      if (busy) holders.add(key);
      else holders.delete(key);
    });

    const { view } = renderPanel();
    await waitFor(() =>
      expect(apiMock.setBusy).toHaveBeenCalledWith("cleanup", false),
    );
    view.unmount();

    expect(apiMock.setBusy).toHaveBeenCalledWith("cleanup", false);
    expect(
      holders.has("debloat"),
      "unmounting Cleanup must leave another page's hold alone",
    ).toBe(true);
    expect(holders.has("cleanup")).toBe(false);
  });

  it("lets the user deselect protected items and remove planned rows inside Review Cleanup", async () => {
    const user = userEvent.setup();
    apiMock.cleanupScan.mockResolvedValue(
      scan({
        categories: [
          {
            category: "large_files",
            label: "Large files",
            count: 2,
            bytes: 300,
            safe_bytes: 0,
          },
        ],
        items: [
          item({
            node_id: 21,
            category: "large_files",
            name: "keep.bin",
            path: "/fixture/keep.bin",
            size: 100,
            allocated: 100,
          }),
          item({
            node_id: 22,
            category: "large_files",
            name: "protected.bin",
            path: "/fixture/protected.bin",
            size: 200,
            allocated: 200,
          }),
        ],
      }),
    );
    apiMock.cleanupPreview.mockResolvedValue({
      token: "plan-1",
      scan_id: "scan-1",
      items: [
        {
          node_id: 21,
          path: "/fixture/keep.bin",
          path_b64: "",
          category: "large_files",
          safety: "review",
          allocated: 100,
          is_dir: false,
        },
      ],
      total_allocated: 100,
      warnings: [],
      blocked: [
        {
          node_id: 22,
          path: "/fixture/protected.bin",
          reason: "/fixture/protected.bin is protected by your ignore list",
        },
      ],
    });
    renderPanel();

    await user.click(
      await screen.findByLabelText("Select for cleanup keep.bin"),
    );
    await user.click(screen.getByLabelText("Select for cleanup protected.bin"));
    await user.click(screen.getByRole("button", { name: "Review cleanup" }));

    const dialog = await screen.findByRole("dialog", {
      name: "Review cleanup",
    });
    expect(dialog).toHaveTextContent(
      /1.* protected item cannot be removed and was excluded\./,
    );
    expect(dialog).toHaveTextContent("/fixture/protected.bin");

    await user.click(
      within(dialog).getByRole("button", { name: "Deselect protected" }),
    );
    expect(dialog).not.toHaveTextContent("/fixture/protected.bin");

    await user.click(
      within(dialog).getByRole("button", { name: "Remove from cleanup" }),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Review cleanup" }),
      ).toBeNull(),
    );
  });
});
