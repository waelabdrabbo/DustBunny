import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { useAppStore } from "@/lib/store";
import type {
  CleanupItem,
  CleanupScan,
  DuplicateGroupDetail,
  DuplicateMember,
  DuplicateScanResult,
  Settings,
} from "@/lib/types";
import DuplicateGroupList, { DuplicateThumbnail } from "./DuplicateGroupRow";
import CleanupPanel from "./CleanupPanel";

const apiMock = vi.hoisted(() => ({
  cleanupScan: vi.fn(),
  cleanupActivity: vi.fn(),
  cleanupPreview: vi.fn(),
  cleanupExecute: vi.fn(),
  revealPath: vi.fn(),
  openPath: vi.fn(),
  openTrash: vi.fn(),
  settingsGet: vi.fn(),
  settingsSet: vi.fn(),
  duplicatesScan: vi.fn(),
  duplicatesApplyRule: vi.fn(),
  duplicatesCancel: vi.fn(),
  duplicatesCached: vi.fn().mockResolvedValue(null),
  mediaThumbnail: vi.fn(),
  pickFolder: vi.fn(),
}));

const quickLookMock = vi.hoisted(() => ({
  canQuickLook: vi.fn(() => true),
  previewPaths: vi.fn(),
}));

vi.mock("@/lib/quickLook", () => quickLookMock);

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    api: { ...actual.api, ...apiMock },
  };
});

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

function member(
  overrides: Partial<DuplicateMember> & Pick<DuplicateMember, "node_id">,
): DuplicateMember {
  return {
    path: "/fixture/dupes/original.jpg",
    path_b64: "b3JpZ2luYWw=",
    name: "original.jpg",
    allocated: 100,
    mtime: 1_700_000_000,
    file_type: "image",
    dimensions: [4032, 3024],
    kept: false,
    ...overrides,
  };
}

function group(
  overrides: Partial<DuplicateGroupDetail> = {},
): DuplicateGroupDetail {
  const members = overrides.members ?? [
    member({ node_id: 1, kept: true }),
    member({
      node_id: 2,
      name: "copy.jpg",
      path: "/fixture/backups/copy.jpg",
      path_b64: "Y29weQ==",
      allocated: 60,
      mtime: 1_700_100_000,
    }),
  ];
  return {
    group_id: 1,
    match_kind: { exact_bytes: null },
    reclaimable_bytes: members
      .filter((entry) => !entry.kept)
      .reduce((sum, entry) => sum + entry.allocated, 0),
    ...overrides,
    members,
  };
}

function result(groups: DuplicateGroupDetail[]): DuplicateScanResult {
  return {
    scan_id: "scan-1",
    groups,
    reclaimed_bytes: groups.reduce(
      (sum, entry) => sum + entry.reclaimable_bytes,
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
  };
}

function cleanupItem(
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
    file_type: "other",
    reason: "",
    ...overrides,
  };
}

const oldFile = cleanupItem({
  node_id: 5,
  name: "old.log",
  path: "/fixture/old.log",
});

function cleanupScan(): CleanupScan {
  return {
    scan_id: "scan-1",
    categories: [
      {
        category: "duplicates",
        label: "Duplicate files",
        count: 1,
        bytes: 60,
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
    items: [oldFile],
    truncated: false,
    duplicates_truncated: false,
  };
}

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <CleanupPanel scanId="scan-1" />
    </QueryClientProvider>,
  );
}

describe("DuplicateGroupRow", () => {
  beforeEach(async () => {
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(450);
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(900);
    await i18n.changeLanguage("en");
    useAppStore.setState({ platform: "macos" });
    apiMock.mediaThumbnail.mockResolvedValue("data:image/png;base64,AAAA");
    apiMock.revealPath.mockResolvedValue(undefined);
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
    apiMock.cleanupScan.mockResolvedValue(cleanupScan());
    apiMock.settingsGet.mockResolvedValue(settings);
    apiMock.settingsSet.mockResolvedValue(settings);
    apiMock.duplicatesScan.mockResolvedValue(result([group()]));
    apiMock.duplicatesApplyRule.mockResolvedValue(result([group()]));
    apiMock.duplicatesCancel.mockResolvedValue(undefined);
    apiMock.pickFolder.mockResolvedValue(null);
    quickLookMock.canQuickLook.mockReturnValue(true);
    quickLookMock.previewPaths.mockReset();
    quickLookMock.previewPaths.mockRejectedValue(new Error("preview failed"));
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("shows the exact-match pill, kept badge, and member metadata", async () => {
    const onToggleMember = vi.fn();
    render(
      <DuplicateGroupList
        groups={[group()]}
        expandedGroups={new Set([1])}
        selected={new Set()}
        locale="en"
        truncated={false}
        onToggleGroup={() => {}}
        onToggleMember={onToggleMember}
        onKeep={() => {}}
        onReveal={() => {}}
        revealLabel="Reveal in Finder"
      />,
    );

    expect(screen.getByText("Exact match")).toBeInTheDocument();
    expect(screen.getByText("Kept")).toBeInTheDocument();
    expect(screen.getAllByText("4032×3024")).toHaveLength(2);
    const keptBox = screen.getByLabelText(
      "Select for cleanup original.jpg (Kept)",
    );
    const extraBox = screen.getByLabelText(
      "Select for cleanup copy.jpg (Extra copy)",
    );
    expect(
      within(keptBox.closest(".duplicate-member") as HTMLElement).getByText(
        /100 B/,
      ),
    ).toBeInTheDocument();
    expect(keptBox).not.toBeChecked();
    expect(extraBox).not.toBeChecked();
    expect(
      screen.queryByText(/Visual match — review before removing/),
    ).not.toBeInTheDocument();

    await waitFor(() =>
      expect(apiMock.mediaThumbnail).toHaveBeenCalledWith("b3JpZ2luYWw=", 160),
    );

    await userEvent.click(extraBox);
    expect(onToggleMember).toHaveBeenCalledWith(2);
  });

  it("opens a group's copies in the animated region and drops them from key order when closed", () => {
    const props = {
      groups: [group()],
      selected: new Set<number>(),
      locale: "en",
      truncated: false,
      onToggleGroup: () => {},
      onToggleMember: () => {},
      onKeep: () => {},
      onReveal: () => {},
      revealLabel: "Reveal in Finder",
    };
    const { rerender } = render(
      <DuplicateGroupList {...props} expandedGroups={new Set([1])} />,
    );

    const region = document.querySelector(".motion-collapse");
    expect(region).not.toBeNull();
    const memberButtons = region!.querySelectorAll(".cleanup-row-button");
    expect(memberButtons).toHaveLength(2);
    expect(
      Array.from(memberButtons, (button) => button.getAttribute("data-index")),
    ).toEqual(["1", "2"]);

    rerender(<DuplicateGroupList {...props} expandedGroups={new Set()} />);

    expect(region).toHaveAttribute("inert");
    expect(region!.querySelector(".cleanup-row-button[data-index]")).toBeNull();
    expect(screen.getByRole("button", { expanded: false })).toHaveAttribute(
      "data-index",
      "0",
    );
  });

  it("loads a closed group's thumbnails so its first opening draws them at once", async () => {
    render(
      <DuplicateGroupList
        groups={[
          group({
            members: [
              member({ node_id: 7, kept: true, path_b64: "cHJlZmV0Y2g=" }),
              member({ node_id: 8, path_b64: "cHJlZmV0Y2gy" }),
            ],
          }),
        ]}
        expandedGroups={new Set()}
        selected={new Set()}
        locale="en"
        truncated={false}
        onToggleGroup={() => {}}
        onToggleMember={() => {}}
        onKeep={() => {}}
        onReveal={() => {}}
        revealLabel="Reveal in Finder"
      />,
    );

    expect(document.querySelector(".duplicate-member")).toBeNull();
    await waitFor(() =>
      expect(apiMock.mediaThumbnail).toHaveBeenCalledWith("cHJlZmV0Y2g=", 160),
    );
  });

  it("drops the previous thumbnail when the row shows another file", async () => {
    const first = member({
      node_id: 31,
      path: "/fixture/dupes/first.jpg",
      path_b64: "Zmlyc3QtdGh1bWI=",
    });
    const second = member({
      node_id: 32,
      path: "/fixture/dupes/second.jpg",
      path_b64: "c2Vjb25kLXRodW1i",
    });
    apiMock.mediaThumbnail.mockImplementation((pathB64: string) =>
      pathB64 === first.path_b64
        ? Promise.resolve("data:image/png;base64,FIRST")
        : new Promise(() => {}),
    );

    const { container, rerender } = render(
      <DuplicateThumbnail member={first} />,
    );
    await waitFor(() =>
      expect(container.querySelector("img")?.src ?? "").toContain("FIRST"),
    );

    rerender(<DuplicateThumbnail member={second} />);
    await waitFor(() =>
      expect(
        container.querySelector("img"),
        "the first file's image must not stand in for the second",
      ).toBeNull(),
    );
  });

  it("labels a similar group with its similarity and review caution", () => {
    render(
      <DuplicateGroupList
        groups={[
          group({
            match_kind: {
              similar_image: { similarity_pct: 94 },
            },
          }),
        ]}
        expandedGroups={new Set([1])}
        selected={new Set()}
        locale="en"
        truncated={false}
        onToggleGroup={() => {}}
        onToggleMember={() => {}}
        onKeep={() => {}}
        onReveal={() => {}}
        revealLabel="Reveal in Finder"
      />,
    );

    const similarityPill = screen.getByText(/94%/);
    expect(
      (similarityPill.textContent ?? "").replace(/[\u2066-\u2069]/g, ""),
    ).toBe("94% similar");
    expect(
      screen.getByText(/Visual match — review before removing/),
    ).toBeInTheDocument();
    expect(screen.queryByText("Exact match")).not.toBeInTheDocument();
    expect(
      screen.getByLabelText("Select for cleanup copy.jpg (Extra copy)"),
    ).not.toBeChecked();
  });

  it("opens the side-by-side comparison and returns focus on Escape", async () => {
    const user = userEvent.setup();
    const onReveal = vi.fn();
    render(
      <DuplicateGroupList
        groups={[group()]}
        expandedGroups={new Set([1])}
        selected={new Set()}
        locale="en"
        truncated={false}
        onToggleGroup={() => {}}
        onToggleMember={() => {}}
        onKeep={() => {}}
        onReveal={onReveal}
        revealLabel="Reveal in Finder"
      />,
    );

    const compare = screen.getByRole("button", { name: "Compare" });
    await user.click(compare);

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Kept copy")).toBeInTheDocument();
    expect(within(dialog).getByText("Candidate copy")).toBeInTheDocument();
    expect(within(dialog).getByText("original.jpg")).toBeInTheDocument();
    expect(within(dialog).getByText("copy.jpg")).toBeInTheDocument();
    expect(within(dialog).getAllByText("Dimensions")).toHaveLength(2);
    expect(within(dialog).getAllByText("4032×3024")).toHaveLength(2);
    expect(within(dialog).getByText("Size difference")).toBeInTheDocument();
    expect(
      within(dialog).getByText("/fixture/backups/copy.jpg"),
    ).toBeInTheDocument();

    const reveal = within(dialog).getAllByRole("button", {
      name: "Reveal in Finder",
    })[1];
    await user.click(reveal!);
    expect(onReveal).toHaveBeenCalledWith("/fixture/backups/copy.jpg");

    await user.keyboard("{Escape}");
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
    expect(compare).toHaveFocus();
  });

  it("keeps a failed quick look on the member row it belongs to", async () => {
    const user = userEvent.setup();
    render(
      <DuplicateGroupList
        groups={[group()]}
        expandedGroups={new Set([1])}
        selected={new Set()}
        locale="en"
        truncated={false}
        onToggleGroup={() => {}}
        onToggleMember={() => {}}
        onKeep={() => {}}
        onReveal={() => {}}
        revealLabel="Reveal in Finder"
      />,
    );

    await user.click(screen.getByRole("button", { name: "Compare" }));
    const dialog = await screen.findByRole("dialog");
    const previewButtons = within(dialog).getAllByRole("button", {
      name: "Quick Look",
    });
    await user.click(previewButtons[1]!);

    const alert = await within(dialog).findByRole("alert");
    expect(alert).toHaveClass("row-feedback");
    expect(alert).toHaveTextContent("preview failed");
    expect(within(dialog).getAllByRole("alert")).toHaveLength(1);
    expect(
      alert.closest(".duplicate-compare-side.is-candidate"),
    ).not.toBeNull();
  });

  it("re-elects a kept copy, unchecks it, and moves the selected total", async () => {
    const user = userEvent.setup();
    const { container } = renderPanel();
    apiMock.duplicatesScan.mockResolvedValue(result([group()]));

    await user.click(
      await screen.findByRole("button", { name: /Duplicate files/ }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Find duplicates" }),
    );

    const heading = await screen.findByRole("button", {
      name: /original\.jpg.*2 copies/,
    });
    await user.click(heading);
    expect(await screen.findAllByText("4032×3024")).toHaveLength(2);

    const keptBox = await screen.findByLabelText(
      "Select for cleanup original.jpg (Kept)",
    );
    const extraBox = screen.getByLabelText(
      "Select for cleanup copy.jpg (Extra copy)",
    );

    await user.click(screen.getByRole("button", { name: "Select all extras" }));
    expect(extraBox).toBeChecked();
    expect(keptBox).not.toBeChecked();

    const selectedTotal = () =>
      container.querySelector(".selection-bar-figure strong")?.textContent ??
      "";
    await waitFor(() => expect(selectedTotal()).toContain("60 B"));

    await user.click(screen.getByRole("button", { name: "Keep this copy" }));

    await waitFor(() => expect(extraBox).not.toBeChecked());
    expect(keptBox).not.toBeChecked();
    expect(selectedTotal()).toBe("");

    const copyRow = extraBox.closest(".duplicate-member");
    const originalRow = keptBox.closest(".duplicate-member");
    expect(copyRow).not.toBeNull();
    expect(originalRow).not.toBeNull();
    expect(
      within(copyRow as HTMLElement).getByText("Kept"),
    ).toBeInTheDocument();
    expect(
      within(originalRow as HTMLElement).getByRole("button", {
        name: "Keep this copy",
      }),
    ).toBeInTheDocument();

    await user.click(keptBox);
    await waitFor(() => expect(selectedTotal()).toContain("100 B"));
    expect(extraBox).not.toBeChecked();

    await user.click(screen.getByRole("button", { name: "Select all extras" }));
    expect(keptBox).toBeChecked();
    expect(extraBox).not.toBeChecked();
    expect(selectedTotal()).toContain("100 B");
  });
});
