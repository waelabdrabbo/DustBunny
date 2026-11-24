import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { CleanupItem, CleanupPlan, CleanupScan } from "@/lib/types";
import ConfirmDialog from "@/components/ConfirmDialog";
import CleanupPanel from "./CleanupPanel";

const apiMock = vi.hoisted(() => ({
  cleanupScan: vi.fn(),
  cleanupActivity: vi.fn(),
  cleanupPreview: vi.fn(),
  cleanupExecute: vi.fn(),
  revealPath: vi.fn(),
  openPath: vi.fn(),
  openTrash: vi.fn(),
  appInfo: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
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
    ...overrides,
  };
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

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <CleanupPanel scanId="scan-1" />
      <ConfirmDialog />
    </QueryClientProvider>,
  );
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
  });

  afterEach(() => {
    vi.restoreAllMocks();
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
      screen.getByRole("button", { name: "Review cleanup" }),
    ).toBeDisabled();
  });

  it("groups the copies, leaves them unselected, and expands on click", async () => {
    renderPanel();
    fireEvent.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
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

    fireEvent.click(
      screen.getByRole("button", { name: "Select extra copies" }),
    );
    await waitFor(() => expect(extraCheckbox).toBeChecked());
    expect(keptCheckbox).not.toBeChecked();

    fireEvent.click(keptCheckbox);
    expect(keptCheckbox).toBeChecked();

    fireEvent.click(screen.getByRole("button", { name: "Review cleanup" }));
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
      await screen.findByRole("button", { name: /archive-a\.mov.*2 copies/ }),
    );
    fireEvent.click(
      await screen.findByLabelText("Select for cleanup archive-a.mov (Kept)"),
    );
    fireEvent.click(screen.getByRole("button", { name: "Review cleanup" }));

    const dialog = await screen.findByRole("dialog");
    const badge = within(dialog).getByText("Original copy");
    fireEvent.pointerMove(badge, { pointerType: "mouse" });
    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "This is the copy DustBunny keeps by default. Another identical copy will remain.",
    );
    expect(within(dialog).queryByText("Kept")).not.toBeInTheDocument();
  });

  it("explains the disabled review until something is selected", async () => {
    renderPanel();
    await screen.findByRole("button", { name: /Old files/ });

    expect(
      screen.getByText("Select at least one item to review."),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Review cleanup" }),
    ).toBeDisabled();

    fireEvent.click(screen.getByLabelText(/Select for cleanup archive-a\.mov/));
    await waitFor(() =>
      expect(
        screen.queryByText("Select at least one item to review."),
      ).not.toBeInTheDocument(),
    );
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
      }),
    );
    renderPanel();
    fireEvent.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    expect(
      await screen.findByText(/Duplicate scanning reached its size limit/),
    ).toBeInTheDocument();
    expect(
      screen.getByText("No reclaimable items in this category."),
    ).toBeInTheDocument();
  });
  it("shows the new categories with selected totals and a definition", async () => {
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
      screen.getByText(/Caches and downloaded models from AI tools/),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Select all items" }));
    await waitFor(() =>
      expect(railText(aiButton)).toContain("4.1 KB / 4.1 KB"),
    );

    fireEvent.click(
      screen.getByRole("button", { name: /Uninstalled app leftovers/ }),
    );
    expect(
      screen.getByText(/Data left by apps that are no longer installed/),
    ).toBeInTheDocument();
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
});

describe("CleanupPanel result", () => {
  beforeEach(async () => {
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(450);
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(800);
    await i18n.changeLanguage("en");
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

  it("never calls trashed bytes reclaimed and points at the Trash", async () => {
    await execute("trash");

    expect(screen.getByText("1 item moved to Trash")).toBeInTheDocument();
    expect(
      screen.getByText(i18n.t("cleanup.trashReassurance")),
    ).toBeInTheDocument();
    expect(screen.getByText(/is waiting in the Trash/)).toBeInTheDocument();
    expect(screen.queryByText(/reclaimed/i)).not.toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Show Trash" }));
    expect(apiMock.openTrash).toHaveBeenCalled();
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

    const note = screen.getByText(/permanently deleted in this run/);
    expect((note.textContent ?? "").replace(/[\u2066\u2069]/g, "")).toContain(
      "12 B permanently deleted in this run.",
    );
    expect(
      screen.queryByText(/is waiting in the Trash/),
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
    expect(screen.getByText("1 selected")).toBeInTheDocument();

    await user.click(deselectAll);
    expect(selectAll).toBeEnabled();
    expect(deselectAll).toBeDisabled();
    expect(screen.getByText("0 selected")).toBeInTheDocument();
  });
});
