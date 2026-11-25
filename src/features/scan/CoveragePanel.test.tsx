import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { useConfirmStore } from "@/lib/confirm";
import { useAppStore } from "@/lib/store";
import type {
  CoverageReport,
  LocalSnapshotInfo,
  RootCoverage,
  VolumeSpaceDetails,
} from "@/lib/types";
import ConfirmDialog from "@/components/ConfirmDialog";
import CoveragePanel from "./CoveragePanel";

const GB = 1000 ** 3;

const feed = vi.hoisted(() => ({
  report: null as unknown as CoverageReport,
  snapshots: vi.fn(),
  snapshotDelete: vi.fn(),
  snapshotsThin: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      coverage: async () => feed.report,
      snapshotsList: feed.snapshots,
      snapshotDelete: feed.snapshotDelete,
      snapshotsThin: feed.snapshotsThin,
    },
  };
});

function report(overrides: Partial<CoverageReport> = {}): CoverageReport {
  return {
    format: 1,
    scope: {
      roots: [],
      exclude_patterns: [],
      include_hidden: true,
      cross_filesystems: false,
      follow_symlinks: false,
    },
    volumes: [],
    counts: {
      dirs_visited: 10,
      dirs_denied: 0,
      dirs_errored: 0,
      files: 10,
      symlinks: 0,
      special: 0,
      hardlinks: 0,
      placeholders: 0,
      excluded_entries: 0,
      skipped_mounts: 0,
      mount_aliases: 1,
      errors: 0,
    },
    bytes: { logical: 338 * GB, allocated: 338 * GB },
    scope_completeness: 1,
    volume_coverage: 338 / 420,
    volume_used_bytes: 420 * GB,
    hidden: [
      {
        kind: "system_volume",
        name: "Preboot",
        mount: "/System/Volumes/Preboot",
        bytes: 20.6 * GB,
      },
      {
        kind: "system_volume",
        name: "VM",
        mount: "/System/Volumes/VM",
        bytes: 5.4 * GB,
      },
      { kind: "unreadable", name: "", mount: null, bytes: 56 * GB },
    ],
    confidence: "high",
    issues: [],
    issue_count: 0,
    duration_ms: 1000,
    finished_at: "2026-11-02T21:15:50Z",
    canceled: false,
    live: {
      enabled: false,
      state: "off",
      added: 0,
      removed: 0,
      modified: 0,
      net_allocated: 0,
      updated_at: null,
    },
    ...overrides,
  };
}

function root(isVolumeRoot: boolean): RootCoverage {
  return {
    display_path: "/Users/me",
    path_b64: "",
    volume_id: "disk-1",
    is_volume_root: isVolumeRoot,
  };
}

function volume(): CoverageReport["volumes"][number] {
  return {
    volume_id: "disk-1",
    name: "Macintosh HD",
    mount: "/",
    file_system: "apfs",
    total_bytes: 500 * GB,
    available_bytes: 80 * GB,
    used_bytes: 420 * GB,
  };
}

function snapshot(
  overrides: Partial<LocalSnapshotInfo> = {},
): LocalSnapshotInfo {
  return {
    id: "2026-11-23-184512",
    name: "com.apple.TimeMachine.2026-11-23-184512.local",
    volume: "/",
    created_at: "2026-11-23T18:45:12Z",
    bytes: 3 * GB,
    deletable: true,
    ...overrides,
  };
}

function spaceDetails(
  snapshots: LocalSnapshotInfo[],
  overrides: Partial<VolumeSpaceDetails> = {},
): VolumeSpaceDetails {
  return {
    purgeable_bytes: 12 * GB,
    snapshots_bytes: snapshots.reduce(
      (total, entry) => total + (entry.bytes ?? 0),
      0,
    ),
    snapshots,
    ...overrides,
  };
}

function renderPanel(remote = false) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <CoveragePanel
        scanId="scan-1"
        locale="en"
        scanning={false}
        remote={remote}
      />
      <ConfirmDialog />
    </QueryClientProvider>,
  );
}

function expandedReport(details: VolumeSpaceDetails): CoverageReport {
  return report({
    volumes: [volume()],
    scope: {
      ...report().scope,
      roots: [root(true)],
    },
    hidden: [
      {
        kind: "local_snapshots",
        name: "",
        mount: "/",
        bytes: details.snapshots_bytes ?? 0,
      },
    ],
    space: details,
  });
}

describe("CoveragePanel accounting", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
  });

  it("names the parts of the used space no file accounts for", async () => {
    feed.report = report();
    renderPanel();

    expect(await screen.findByText(/420 GB/)).toBeInTheDocument();
    expect(
      screen.getByRole("heading", { name: "Hidden space" }),
    ).toBeInTheDocument();
    expect(screen.getByText(/82 GB/)).toBeInTheDocument();
    expect(screen.getByText("Preboot (system volume)")).toBeInTheDocument();
    expect(screen.getByText("VM (system volume)")).toBeInTheDocument();
    expect(
      screen.getByText("Unreadable folders and file system data"),
    ).toBeInTheDocument();
    expect(screen.getByText(/56 GB/)).toBeInTheDocument();
  });

  it("says volume usage does not apply to a folder scan", async () => {
    feed.report = report({
      volume_coverage: null,
      volume_used_bytes: 0,
      hidden: [],
    });
    feed.report.scope.roots = [root(false)];
    renderPanel();

    expect(
      await screen.findByText("Not applicable to a partial folder scan"),
    ).toBeInTheDocument();
    expect(screen.queryByText("Not recorded")).not.toBeInTheDocument();
    expect(
      screen.queryByRole("heading", { name: "Hidden space" }),
    ).not.toBeInTheDocument();
    expect(screen.getByText(/100%/)).toBeInTheDocument();
  });

  it("keeps the volume's used space on a whole-volume scan", async () => {
    feed.report = report();
    feed.report.scope.roots = [root(true)];
    renderPanel();

    expect(await screen.findByText(/420 GB/)).toBeInTheDocument();
    expect(
      screen.queryByText("Not applicable to a partial folder scan"),
    ).not.toBeInTheDocument();
    expect(screen.queryByText("Not recorded")).not.toBeInTheDocument();
  });

  it("keeps Not recorded for a remote scan, where the note explains it", async () => {
    feed.report = report({
      volume_coverage: null,
      volume_used_bytes: 0,
      hidden: [],
    });
    feed.report.scope.roots = [root(false)];
    renderPanel(true);

    expect(await screen.findByText("Not recorded")).toBeInTheDocument();
    expect(
      screen.getByText(/total volume usage is unavailable/),
    ).toBeInTheDocument();
    expect(
      screen.queryByText("Not applicable to a partial folder scan"),
    ).not.toBeInTheDocument();
  });
});

describe("CoveragePanel access advice", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
  });

  afterEach(() => {
    useAppStore.setState({ platform: "other" });
  });

  it("names macOS and offers System Settings when folders are denied", async () => {
    useAppStore.setState({ platform: "macos" });
    feed.report = report({
      counts: { ...report().counts, dirs_denied: 4, errors: 2 },
    });
    renderPanel();

    expect(
      await screen.findByText(/On macOS, grant DustBunny Full Disk Access/),
    ).toBeInTheDocument();
    expect(
      screen.queryByText(/Some folders are protected by the operating system/),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Open System Settings" }),
    ).toBeInTheDocument();
  });

  it("uses the generic permissions advice on other platforms", async () => {
    useAppStore.setState({ platform: "linux" });
    feed.report = report({
      counts: { ...report().counts, dirs_denied: 4 },
    });
    renderPanel();

    expect(
      await screen.findByText(
        /Some folders are protected by the operating system/,
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText(/On macOS/)).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Open System Settings" }),
    ).not.toBeInTheDocument();
  });
});

describe("CoveragePanel issue list", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
  });

  afterEach(() => {
    useAppStore.setState({ platform: "other" });
  });

  it("groups issues by kind as lists and keeps only distinct messages", async () => {
    useAppStore.setState({ platform: "macos" });
    const denied = (
      path: string,
      message = "Permission denied (os error 13)",
    ) => ({
      path_b64: btoa(path),
      display_path: path,
      kind: "permission_denied" as const,
      message,
    });
    feed.report = report({
      counts: { ...report().counts, dirs_denied: 3, skipped_mounts: 1 },
      issues: [
        denied("/private/a"),
        {
          path_b64: btoa("/dev"),
          display_path: "/dev",
          kind: "mount_skipped",
          message: "different filesystem, skipped by scan policy",
        },
        denied("/private/b"),
        denied("/private/c", "Operation not permitted (os error 1)"),
      ],
      issue_count: 4,
    });
    renderPanel();

    const deniedGroup = await screen.findByRole("list", {
      name: /Permission denied/,
    });
    expect(within(deniedGroup).getAllByRole("listitem")).toHaveLength(3);
    expect(
      within(deniedGroup).queryByText("Permission denied (os error 13)"),
    ).not.toBeInTheDocument();
    expect(
      within(deniedGroup).getByText("Operation not permitted (os error 1)"),
    ).toBeInTheDocument();
    const mountGroup = screen.getByRole("list", { name: /Skipped mounts/ });
    expect(within(mountGroup).getByText("/dev")).toBeInTheDocument();
    expect(screen.queryByText("mount skipped")).not.toBeInTheDocument();
    expect(screen.getByText("Showing 4 of 4 issues")).toBeInTheDocument();

    const fda = screen
      .getByText(/On macOS, grant DustBunny Full Disk Access/)
      .closest("li") as HTMLElement;
    expect(
      within(fda).getByRole("button", { name: "Open System Settings" }),
    ).toBeInTheDocument();
  });
});

describe("CoveragePanel hidden space breakdown", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    useAppStore.setState({ platform: "other", toasts: [] });
    useConfirmStore.setState({ request: null, resolve: null });
    feed.snapshots.mockReset();
    feed.snapshotDelete.mockReset();
    feed.snapshotsThin.mockReset();
  });

  afterEach(() => {
    useAppStore.setState({ platform: "other" });
  });

  it("draws a segment and a localized legend row for every category", async () => {
    feed.report = report({
      hidden: [
        {
          kind: "system_volume",
          name: "Preboot",
          mount: "/System/Volumes/Preboot",
          bytes: 20 * GB,
        },
        {
          kind: "local_snapshots",
          name: "",
          mount: "/",
          bytes: 12 * GB,
        },
        { kind: "purgeable", name: "", mount: "/", bytes: 30 * GB },
        { kind: "system_reserve", name: "", mount: "C:\\", bytes: 8 * GB },
        { kind: "unreadable", name: "", mount: null, bytes: 10 * GB },
      ],
    });
    renderPanel();

    expect(await screen.findByText("Local snapshots")).toBeInTheDocument();
    expect(screen.getByText("Purgeable space")).toBeInTheDocument();
    expect(screen.getByText("System reserve")).toBeInTheDocument();
    expect(screen.getByText("Preboot (system volume)")).toBeInTheDocument();
    expect(
      screen.getByText("Unreadable folders and file system data"),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        "Space the system reclaims automatically when apps need it.",
      ),
    ).toBeInTheDocument();
    expect(document.querySelectorAll(".hidden-bar-segment")).toHaveLength(5);
  });

  it("lists snapshots and offers Delete only for deletable ones", async () => {
    useAppStore.setState({ platform: "macos" });
    const details = spaceDetails([
      snapshot(),
      snapshot({
        id: "2026-11-22-101010",
        name: "com.apple.os.update-2026-11-22-101010",
        bytes: null,
        deletable: false,
      }),
    ]);
    feed.report = expandedReport(details);
    feed.snapshots.mockResolvedValue(details);
    renderPanel();

    await userEvent.click(
      await screen.findByRole("button", { name: /^Local snapshots/ }),
    );

    expect(
      await screen.findByText("com.apple.TimeMachine.2026-11-23-184512.local"),
    ).toBeInTheDocument();
    expect(screen.getByText("Size not reported")).toBeInTheDocument();
    expect(screen.getByText("Kept")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Delete" })).toHaveLength(1);
  });

  it("confirms before deleting a snapshot, then notes the rescan", async () => {
    useAppStore.setState({ platform: "macos" });
    const details = spaceDetails([snapshot()]);
    feed.report = expandedReport(details);
    feed.snapshots.mockResolvedValue(details);
    feed.snapshotDelete.mockResolvedValue(spaceDetails([]));
    renderPanel();

    await userEvent.click(
      await screen.findByRole("button", { name: /^Local snapshots/ }),
    );
    await userEvent.click(
      await screen.findByRole("button", { name: "Delete" }),
    );

    expect(feed.snapshotDelete).not.toHaveBeenCalled();
    expect(await screen.findByRole("alertdialog")).toBeInTheDocument();
    expect(
      screen.getByText(/will be removed from this disk/),
    ).toBeInTheDocument();

    await userEvent.click(
      screen.getByRole("button", { name: "Delete snapshot" }),
    );

    await waitFor(() =>
      expect(feed.snapshotDelete).toHaveBeenCalledWith(
        "/",
        "2026-11-23-184512",
      ),
    );
    await waitFor(() =>
      expect(
        useAppStore.getState().toasts.map((toast) => toast.title),
      ).toContain("Snapshot deleted"),
    );
    expect(
      screen.getByText(
        "Coverage totals come from the finished scan. Rescan this volume to refresh them.",
      ),
    ).toBeInTheDocument();
  });

  it("thins snapshots with the size picked in the dialog", async () => {
    useAppStore.setState({ platform: "macos" });
    const details = spaceDetails([snapshot()]);
    feed.report = expandedReport(details);
    feed.snapshots.mockResolvedValue(details);
    feed.snapshotsThin.mockResolvedValue(spaceDetails([]));
    renderPanel();

    await userEvent.click(
      await screen.findByRole("button", { name: /^Local snapshots/ }),
    );
    await userEvent.click(
      await screen.findByRole("button", { name: "Thin snapshots…" }),
    );

    const combo = await screen.findByRole("combobox", { name: "Free up" });
    expect(combo).toHaveTextContent("2 GB");
    await userEvent.click(combo);
    await userEvent.click(screen.getByRole("option", { name: "5 GB" }));
    await userEvent.click(
      screen.getByRole("button", { name: "Thin snapshots" }),
    );

    await waitFor(() =>
      expect(feed.snapshotsThin).toHaveBeenCalledWith("/", 5 * GB),
    );
    await waitFor(() =>
      expect(
        useAppStore
          .getState()
          .toasts.some(
            (toast) =>
              toast.title.includes("Requested") &&
              toast.title.includes("5 GB") &&
              toast.title.includes("local snapshots"),
          ),
      ).toBe(true),
    );
  });

  it("hides destructive controls for remote scans", async () => {
    useAppStore.setState({ platform: "macos" });
    const details = spaceDetails([snapshot()]);
    feed.report = expandedReport(details);
    feed.snapshots.mockResolvedValue(details);
    renderPanel(true);

    await userEvent.click(
      await screen.findByRole("button", { name: /^Local snapshots/ }),
    );

    expect(
      await screen.findByText("com.apple.TimeMachine.2026-11-23-184512.local"),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Delete" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Thin snapshots…" }),
    ).not.toBeInTheDocument();
    expect(feed.snapshots).not.toHaveBeenCalled();
  });
});
