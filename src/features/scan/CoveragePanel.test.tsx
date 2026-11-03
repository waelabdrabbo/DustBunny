import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { CoverageReport } from "@/lib/types";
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

function renderPanel() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <CoveragePanel scanId="scan-1" locale="en" scanning={false} />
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

  it("leaves the volume figures out of a folder scan", async () => {
    feed.report = report({
      volume_coverage: null,
      volume_used_bytes: 0,
      hidden: [],
    });
    renderPanel();

    expect(await screen.findAllByText("Not recorded")).toHaveLength(1);
    expect(
      screen.queryByRole("heading", { name: "Hidden space" }),
    ).not.toBeInTheDocument();
    expect(screen.getByText(/100%/)).toBeInTheDocument();
  });
});
