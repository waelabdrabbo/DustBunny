import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { useAppStore } from "@/lib/store";
import type { CoverageReport, RootCoverage } from "@/lib/types";
import CoveragePanel from "./CoveragePanel";

const GB = 1000 ** 3;

const feed = vi.hoisted(() => ({ report: null as unknown as CoverageReport }));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    api: { ...actual.api, coverage: async () => feed.report },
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
    </QueryClientProvider>,
  );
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
