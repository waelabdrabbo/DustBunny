import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { useAppStore } from "@/lib/store";
import type {
  CleanupScan,
  CoverageReport,
  LayoutNode,
  LayoutResponse,
  NodeRow,
  ScanProgress,
  ScanStatus,
  ScanSummary,
  VolumeInfo,
} from "@/lib/types";
import ScanPage from "./ScanPage";

const chartFrames = vi.hoisted(() => [] as string[]);

vi.mock("@/charts/SunburstCanvas", () => ({
  default: ({
    focus,
    centerCaption,
    onFocus,
    onReveal,
  }: {
    focus: LayoutNode;
    centerCaption?: string;
    onFocus: (id: number) => void;
    onReveal?: (id: number) => void;
  }) => {
    chartFrames.push(
      focus.children
        .map(
          (child) =>
            `${child.is_other ? "more" : child.name}:${child.allocated}`,
        )
        .join("|"),
    );
    return (
      <div data-testid="sunburst">
        <button type="button" onClick={() => onReveal?.(99)}>
          reveal-chart-file
        </button>
        {centerCaption ? (
          <span data-testid="chart-caption">{centerCaption}</span>
        ) : null}
        <span data-testid="chart-children">
          {focus.children
            .map(
              (child) =>
                `${child.is_other ? `more-${child.other_count}` : child.name}:${child.allocated}`,
            )
            .join("|")}
        </span>
        {focus.children.map((child) => (
          <button
            key={child.id}
            type="button"
            onClick={() => onFocus(child.id)}
          >
            drill-{child.name}
          </button>
        ))}
        {focus.children.some((child) => child.id === -1) ? (
          <button type="button" onClick={() => onFocus(-1)}>
            open-hidden
          </button>
        ) : null}
      </div>
    );
  },
}));
vi.mock("@/charts/TreemapCanvas", () => ({
  default: () => <div data-testid="treemap" />,
}));

const nodeMock = vi.hoisted(() => ({
  scanNode: vi.fn(),
  scanSetLive: vi.fn(),
  revealPath: vi.fn(),
}));

const childrenMock = vi.hoisted(() => ({
  rows: [] as NodeRow[],
  total: null as number | null,
  totalBytes: null as number | null,
}));

const layoutGate = vi.hoisted(() => ({
  pending: new Map<number | null, Promise<LayoutResponse>>(),
  summaryPending: null as Promise<ScanSummary> | null,
  layoutCalls: 0,
}));

const feed = vi.hoisted(() => ({
  summary: null as unknown as ScanSummary,
  layout: null as unknown as LayoutResponse,
  cleanup: null as unknown as CleanupScan,
  cleanupError: false,
  cleanupCalls: 0,
  volumes: [] as VolumeInfo[],
  coverage: null as CoverageReport | null,
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: {
      ...actual.api,
      scanGet: async () => layoutGate.summaryPending ?? feed.summary,
      scanNode: nodeMock.scanNode,
      scanSetLive: nodeMock.scanSetLive,
      revealPath: nodeMock.revealPath,
      scanLayout: async (_scanId: string, focusId: number | null) => {
        layoutGate.layoutCalls += 1;
        return layoutGate.pending.get(focusId) ?? feed.layout;
      },
      coverage: async () => feed.coverage,
      cleanupScan: async () => {
        feed.cleanupCalls += 1;
        if (feed.cleanupError) throw new Error("cleanup is not available");
        return feed.cleanup;
      },
      cleanupActivity: async () => null,
      volumes: async () => feed.volumes,
      scanChildren: async () => ({
        scan_id: "scan-1",
        node_id: 1,
        total: childrenMock.total ?? childrenMock.rows.length,
        total_bytes: childrenMock.totalBytes,
        offset: 0,
        limit: 120,
        has_more: false,
        rows: childrenMock.rows,
      }),
      scanChildrenFiltered: async () => ({
        scan_id: "scan-1",
        node_id: 1,
        total: childrenMock.total ?? childrenMock.rows.length,
        total_bytes: childrenMock.totalBytes,
        offset: 0,
        limit: 120,
        has_more: false,
        rows: childrenMock.rows,
      }),
      scanExtensions: async () => ({
        focus_id: 1,
        total_allocated: 2048,
        total_logical: 2048,
        total_files: 1,
        entries: [
          {
            ext: "dmg",
            file_type: "binary",
            allocated: 2048,
            logical: 2048,
            files: 1,
          },
        ],
        truncated: false,
      }),
      scanExtensionFiles: async () => ({
        focus_id: 1,
        ext: "dmg",
        total: 1,
        total_allocated: 2048,
        total_logical: 2048,
        offset: 0,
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
      volume_used_bytes: 0,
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

beforeEach(() => {
  useAppStore.setState({ chart: "sunburst" });
});

describe("ScanPage hidden space", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.volumes = [];
    feed.cleanup = {
      scan_id: "scan-1",
      categories: [],
      items: [],
      truncated: false,
      duplicates_truncated: false,
      truncated_categories: [],
    };
    useAppStore.setState({ chartMetric: "allocated" });
    feed.summary = makeSummary("complete");
    feed.summary.coverage_summary!.volume_used_bytes = 20_000;
    feed.layout = makeLayout("complete");
    feed.coverage = {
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
        dirs_visited: 1,
        dirs_denied: 0,
        dirs_errored: 0,
        files: 1,
        symlinks: 0,
        special: 0,
        hardlinks: 0,
        placeholders: 0,
        excluded_entries: 0,
        skipped_mounts: 1,
        mount_aliases: 0,
        errors: 0,
      },
      bytes: { logical: 4096, allocated: 2048 },
      scope_completeness: 1,
      volume_coverage: 0.5,
      volume_used_bytes: 4096,
      hidden: [
        {
          kind: "system_volume",
          name: "Preboot",
          mount: "/System/Volumes/Preboot",
          bytes: 1024,
        },
        { kind: "unreadable", name: "", mount: null, bytes: 1024 },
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
    };
  });

  it("adds the hidden space to the chart and opens its rows", async () => {
    renderScanPage();

    const children = await screen.findByTestId("chart-children");
    expect(children).toHaveTextContent("Hidden space:2048");

    fireEvent.click(screen.getByRole("button", { name: "open-hidden" }));

    expect(
      await screen.findByRole("heading", { name: "Hidden space" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Preboot (system volume)")).toBeInTheDocument();
    expect(
      screen.getByText("Unreadable folders and file system data"),
    ).toBeInTheDocument();
  });

  it("reaches the hidden space from the list as well as the chart", async () => {
    renderScanPage();

    fireEvent.click(
      await screen.findByRole("button", { name: /^Hidden space/ }),
    );

    expect(
      await screen.findByRole("heading", { name: "Hidden space" }),
    ).toBeInTheDocument();
  });

  it("names the volume total in the centre without a share in the footer", async () => {
    renderScanPage();

    expect(await screen.findByTestId("chart-caption")).toHaveTextContent(
      "in use",
    );
    expect(document.querySelector(".chart-stage-figures")).toBeNull();
    expect(document.body.textContent).not.toContain("accounted");
  });

  it("counts only the size the chart is drawn by", async () => {
    feed.summary.totals.logical = 20_000;
    feed.summary.coverage_summary!.volume_used_bytes = 0;
    useAppStore.setState({ chartMetric: "logical" });
    renderScanPage();

    await screen.findByTestId("chart-children");
    const footer = document.querySelector(".chart-stage-totals") as HTMLElement;
    const text = (footer.textContent ?? "").replace(/[\u2066-\u2069]/g, "");
    expect(text).toContain("Logical size");
    expect(text).toContain("20 KB");
    expect(text).not.toContain("On disk");
    expect(text).not.toContain("Scope completeness");
  });

  it("reports a folder's share of the scan once the chart drills in", async () => {
    const layout = makeLayout("complete");
    layout.ancestors = [
      {
        id: 1,
        parent_id: 0,
        name: "fixture",
        path: "/fixture",
        kind: "dir",
        size: 4096,
        allocated: 4096,
        mtime: 1_700_000_000,
        file_count: 4,
        dir_count: 2,
        flags: 0,
        is_dir: true,
        is_root: true,
      },
    ];
    feed.layout = layout;
    renderScanPage();

    await screen.findByTestId("chart-children");
    const figures = document.querySelector(
      ".chart-stage-figures",
    ) as HTMLElement;
    const text = (figures.textContent ?? "").replace(/[\u2066-\u2069]/g, "");
    expect(text).toContain("of scanned");
  });
});

describe("ScanPage chart transitions", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.volumes = [];
    feed.cleanup = {
      scan_id: "scan-1",
      categories: [],
      items: [],
      truncated: false,
      duplicates_truncated: false,
      truncated_categories: [],
    };
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    layoutGate.pending.clear();
    layoutGate.summaryPending = null;
    layoutGate.layoutCalls = 0;
  });

  afterEach(() => {
    layoutGate.pending.clear();
    layoutGate.summaryPending = null;
    layoutGate.layoutCalls = 0;
  });

  it("keeps the chart stage quiet without a spinner while the first layout loads", async () => {
    let release!: (layout: LayoutResponse) => void;
    layoutGate.pending.set(
      null,
      new Promise<LayoutResponse>((resolve) => {
        release = resolve;
      }),
    );

    renderScanPage();

    const status = await screen.findByText(/Building the chart/);
    expect(status).toHaveAttribute("role", "status");
    expect(status).toHaveClass("sr-only");
    const stage = document.querySelector(".chart-stage-canvas");
    expect(stage).toHaveAttribute("aria-busy", "true");
    expect(stage?.querySelector(".inline-loading")).toBeNull();
    expect(stage?.querySelector(".spinner")).toBeNull();

    release(makeLayout("complete"));

    expect(await screen.findByTestId("chart-children")).toHaveTextContent(
      "bulk:2048",
    );
    expect(stage).not.toHaveAttribute("aria-busy");
  });

  it("fetches the initial layout in parallel with the scan summary", async () => {
    let releaseSummary!: (summary: ScanSummary) => void;
    layoutGate.summaryPending = new Promise<ScanSummary>((resolve) => {
      releaseSummary = resolve;
    });

    renderScanPage();

    await waitFor(() => expect(layoutGate.layoutCalls).toBe(1));

    releaseSummary(makeSummary("complete"));
    expect(await screen.findByTestId("chart-children")).toHaveTextContent(
      "bulk:2048",
    );
  });

  it("keeps the chart mounted while the next focus loads", async () => {
    let release!: (layout: LayoutResponse) => void;
    layoutGate.pending.set(
      2,
      new Promise<LayoutResponse>((resolve) => {
        release = resolve;
      }),
    );

    renderScanPage();
    expect(await screen.findByTestId("chart-children")).toHaveTextContent(
      "bulk:2048",
    );

    fireEvent.click(screen.getByRole("button", { name: "drill-bulk" }));

    expect(screen.getByTestId("sunburst")).toBeInTheDocument();
    expect(screen.getByTestId("chart-children")).toHaveTextContent("bulk:2048");

    release({
      ...makeLayout("complete"),
      focus: {
        id: 2,
        name: "bulk",
        kind: "dir",
        size: 2048,
        allocated: 2048,
        mtime: 1_700_000_000,
        file_count: 2,
        dir_count: 0,
        flags: 0,
        is_dir: true,
        is_other: false,
        other_count: 0,
        children: [
          {
            id: 3,
            name: "inside",
            kind: "file",
            size: 1024,
            allocated: 1024,
            mtime: 1_700_000_000,
            file_count: 1,
            dir_count: 0,
            flags: 0,
            is_dir: false,
            is_other: false,
            other_count: 0,
            children: [],
          },
        ],
      },
    });

    await waitFor(() =>
      expect(screen.getByTestId("chart-children")).toHaveTextContent(
        "inside:1024",
      ),
    );
  });
});

describe("ScanPage filter", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.volumes = [];
    feed.cleanup = {
      scan_id: "scan-1",
      categories: [],
      items: [],
      truncated: false,
      duplicates_truncated: false,
      truncated_categories: [],
    };
    feed.summary = makeSummary("complete");
    const layout = makeLayout("complete");
    const base = layout.focus.children[0]!;
    layout.focus.children = [
      { ...base, id: 2, name: "logs" },
      { ...base, id: 3, name: "media" },
    ];
    feed.layout = layout;
    layoutGate.pending.clear();
    childrenMock.rows = [];
    childrenMock.total = null;
    childrenMock.totalBytes = null;
    useAppStore.setState({ chart: "sunburst", chartMetric: "allocated" });
  });

  afterEach(() => {
    layoutGate.pending.clear();
  });

  it("renders the inspector's matches even when the layout never listed them", async () => {
    renderScanPage();

    expect(await screen.findByTestId("chart-children")).toHaveTextContent(
      "logs:2048|media:2048",
    );
    expect(document.querySelector(".chart-filter-bar")).toBeNull();

    childrenMock.rows = [
      {
        id: 77,
        name: "outside.bin",
        path: "/fixture/outside.bin",
        kind: "file",
        size: 1024,
        allocated: 1024,
        mtime: 1_700_000_000,
        file_count: 1,
        flags: 0,
        is_dir: false,
      },
    ];
    fireEvent.change(
      await screen.findByPlaceholderText(/Filter this folder/i),
      { target: { value: "outside" } },
    );

    await waitFor(() =>
      expect(screen.getByTestId("chart-children")).toHaveTextContent(
        "outside.bin:1024",
      ),
    );
    expect(screen.getByTestId("chart-children")).not.toHaveTextContent("logs");

    fireEvent.change(screen.getByPlaceholderText(/Filter this folder/i), {
      target: { value: "" },
    });
    childrenMock.rows = [];
    await waitFor(() =>
      expect(screen.getByTestId("chart-children")).toHaveTextContent(
        "logs:2048|media:2048",
      ),
    );

    fireEvent.click(screen.getByRole("button", { name: "Table" }));

    await waitFor(() =>
      expect(document.querySelector(".chart-filter-bar")).not.toBeNull(),
    );
  });

  it("folds the matches the capped listing hides into a remainder slice", async () => {
    const matchRow = (id: number): NodeRow => ({
      id,
      name: `match-${id}`,
      path: `/fixture/match-${id}`,
      kind: "file",
      size: 1000,
      allocated: 1000,
      mtime: 1_700_000_000,
      file_count: 1,
      flags: 0,
      is_dir: false,
    });
    childrenMock.rows = [
      matchRow(101),
      matchRow(102),
      matchRow(103),
      matchRow(104),
    ];
    childrenMock.total = 6;
    childrenMock.totalBytes = 6000;
    renderScanPage();

    fireEvent.change(
      await screen.findByPlaceholderText(/Filter this folder/i),
      { target: { value: "match" } },
    );

    await waitFor(() =>
      expect(screen.getByTestId("chart-children")).toHaveTextContent(
        "match-101:1000|match-102:1000|more-4:4000",
      ),
    );
  });

  it("does not narrow the chart through unsettled filter text", async () => {
    const layout = makeLayout("complete");
    const base = layout.focus.children[0]!;
    layout.focus.children = [
      { ...base, id: 2, name: "daisy.bin" },
      { ...base, id: 3, name: "media" },
    ];
    feed.layout = layout;
    feed.coverage = null;
    childrenMock.rows = [];
    renderScanPage();

    await waitFor(() =>
      expect(screen.getByTestId("chart-children")).toHaveTextContent(
        "daisy.bin:2048|media:2048",
      ),
    );
    chartFrames.length = 0;
    const input = screen.getByPlaceholderText(/Filter this folder/i);
    fireEvent.change(input, { target: { value: "d" } });
    fireEvent.change(input, { target: { value: "da" } });
    fireEvent.change(input, { target: { value: "dad" } });

    await waitFor(() =>
      expect(document.querySelector(".chart-empty")).toHaveTextContent(
        "No items match this filter",
      ),
    );
    expect(
      chartFrames.filter((frame) => frame !== "daisy.bin:2048|media:2048"),
    ).toEqual([]);
  });
});

describe("ScanPage toolbar", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.volumes = [];
    feed.cleanup = {
      scan_id: "scan-1",
      categories: [],
      items: [],
      truncated: false,
      duplicates_truncated: false,
      truncated_categories: [],
    };
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    childrenMock.rows = [];
    childrenMock.total = null;
    childrenMock.totalBytes = null;
    useAppStore.setState({ chart: "sunburst", chartMetric: "allocated" });
  });

  it("keeps the chart export beside the folder search", async () => {
    renderScanPage();

    const search = await screen.findByRole("button", { name: "Search here" });
    const save = await screen.findByRole("button", {
      name: "Save chart as PNG",
    });

    expect(search.nextElementSibling).toBe(save);
  });

  it("places the up button beside the breadcrumb when drilled in", async () => {
    feed.layout = {
      ...makeLayout("complete"),
      ancestors: [
        {
          id: 1,
          parent_id: 0,
          name: "fixture",
          path: "/fixture",
          kind: "dir",
          size: 4096,
          allocated: 4096,
          mtime: 1_700_000_000,
          file_count: 4,
          dir_count: 2,
          flags: 0,
          is_dir: true,
          is_root: true,
        },
      ],
    };
    renderScanPage();

    const up = await screen.findByRole("button", { name: "Up one level" });
    const nav = screen.getByRole("navigation", { name: "Scope" });

    expect(up.closest(".explorer-path")).not.toBeNull();
    expect(up.nextElementSibling).toBe(nav);
  });

  function stubCrumbWidths(available: number) {
    const rect = vi
      .spyOn(HTMLElement.prototype, "getBoundingClientRect")
      .mockImplementation(function (this: HTMLElement) {
        const width = this.parentElement?.classList.contains(
          "crumb-measure-row",
        )
          ? 120
          : 0;
        return { width, height: 0, top: 0, left: 0 } as DOMRect;
      });
    const client = vi
      .spyOn(HTMLElement.prototype, "clientWidth", "get")
      .mockImplementation(function (this: HTMLElement) {
        return this.classList.contains("breadcrumb") ? available : 0;
      });
    return () => {
      rect.mockRestore();
      client.mockRestore();
    };
  }

  function deepLayout() {
    const ancestor = (id: number, name: string, parent_id: number) => ({
      id,
      parent_id,
      name,
      path: `/fixture/${name}`,
      kind: "dir" as const,
      size: 4096,
      allocated: 4096,
      mtime: 1_700_000_000,
      file_count: 4,
      dir_count: 2,
      flags: 0,
      is_dir: true,
      is_root: parent_id === 0,
    });
    const base = makeLayout("complete");
    return {
      ...base,
      ancestors: [
        ancestor(1, "fixture", 0),
        ancestor(10, "projects", 1),
        ancestor(11, "dustbunny", 10),
      ],
      focus: { ...base.focus, id: 12, name: "src" },
    };
  }

  const shownCrumbs = (nav: HTMLElement) =>
    Array.from(nav.querySelectorAll(".crumb")).map((el) =>
      el.textContent?.trim(),
    );

  it("shows every breadcrumb level when the trail has room", async () => {
    const restore = stubCrumbWidths(1000);
    feed.layout = deepLayout();
    renderScanPage();

    const nav = await screen.findByRole("navigation", { name: "Scope" });
    await waitFor(() =>
      expect(shownCrumbs(nav)).toEqual([
        "fixture",
        "projects",
        "dustbunny",
        "src",
      ]),
    );
    expect(
      screen.queryByRole("button", { name: "Earlier path levels" }),
    ).not.toBeInTheDocument();
    restore();
  });

  it("collapses middle breadcrumbs into an ellipsis menu when deep", async () => {
    const restore = stubCrumbWidths(300);
    feed.layout = deepLayout();
    renderScanPage();

    const nav = await screen.findByRole("navigation", { name: "Scope" });
    await waitFor(() => expect(shownCrumbs(nav)).toEqual(["fixture", "src"]));
    restore();

    const ellipsis = screen.getByRole("button", {
      name: "Earlier path levels",
    });
    fireEvent.pointerDown(ellipsis, { button: 0, ctrlKey: false });
    fireEvent.click(ellipsis);

    expect(
      await screen.findByRole("menuitem", { name: "projects" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("menuitem", { name: "dustbunny" }),
    ).toBeInTheDocument();
  });

  it("groups secondary chart settings in the display options popover", async () => {
    useAppStore.setState({
      chart: "sunburst",
      chartLens: "structure",
      chartDepth: 4,
      chartMetric: "allocated",
    });
    renderScanPage();

    const trigger = await screen.findByRole("button", {
      name: "Display options",
    });
    expect(trigger).not.toHaveClass("has-custom");
    expect(
      screen.queryByRole("combobox", { name: "Depth" }),
    ).not.toBeInTheDocument();

    fireEvent.click(trigger);

    expect(
      await screen.findByRole("combobox", { name: "Color lens" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("combobox", { name: "Depth" })).toBeInTheDocument();
    expect(
      screen.getByRole("combobox", { name: "Size metric" }),
    ).toBeInTheDocument();

    useAppStore.getState().setChartMetric("logical");
    await waitFor(() => expect(trigger).toHaveClass("has-custom"));
  });

  it("anchors the chart switcher after conditional controls so view switches do not shift it", async () => {
    renderScanPage();

    const controls = await waitFor(() => {
      const node = document.querySelector(".explorer-controls");
      expect(node).not.toBeNull();
      return node!;
    });
    const displayTrigger = await screen.findByRole("button", {
      name: "Display options",
    });
    const chartSwitcher = screen.getByRole("group", { name: "Chart type" });
    const paneToggle = screen.getByRole("group", { name: "Inspector view" });

    const trailingBefore = Array.from(controls.children).slice(-3);
    expect(trailingBefore).toEqual([displayTrigger, chartSwitcher, paneToggle]);

    fireEvent.click(screen.getByRole("button", { name: "Table" }));

    const trailingAfter = Array.from(controls.children).slice(-3);
    expect(trailingAfter).toEqual([displayTrigger, chartSwitcher, paneToggle]);
  });
});

describe("ScanPage header", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    nodeMock.scanNode.mockReset().mockResolvedValue({
      id: 99,
      path: "/fixture/file.bin",
    });
    nodeMock.revealPath.mockReset().mockResolvedValue(undefined);
    feed.cleanupError = false;
    feed.cleanup = {
      scan_id: "scan-1",
      categories: [],
      items: [],
      truncated: false,
      duplicates_truncated: false,
      truncated_categories: [],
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

  it("confirms a copied path in the breadcrumb, not at the top of the page", async () => {
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    nodeMock.scanNode.mockResolvedValue({ id: 1, path: "/fixture/projects" });
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });
    useAppStore.setState({ platform: "macos" });
    renderScanPage();
    await screen.findByRole("button", { name: "Search here" });

    fireEvent.keyDown(window, {
      key: "c",
      metaKey: true,
      shiftKey: true,
    });

    await waitFor(() =>
      expect(writeText).toHaveBeenCalledWith("/fixture/projects"),
    );
    const callout = await waitFor(() => {
      const node = document.querySelector<HTMLElement>(".floating-callout");
      expect(node).not.toBeNull();
      return node!;
    });
    expect(callout).toHaveTextContent("Path copied");
    expect(document.querySelector(".page-feedback")).toBeNull();
  });

  it("opens a search scoped to the focused folder", async () => {
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    nodeMock.scanNode.mockResolvedValue({ id: 1, path: "/fixture/projects" });
    useAppStore.setState({
      searchOpen: false,
      searchSeed: "",
      searchSourceHint: null,
      searchFolder: null,
    });
    renderScanPage();

    fireEvent.click(await screen.findByRole("button", { name: "Search here" }));

    await waitFor(() =>
      expect(nodeMock.scanNode).toHaveBeenCalledWith("scan-1", 1),
    );
    await waitFor(() => expect(useAppStore.getState().searchOpen).toBe(true));
    expect(useAppStore.getState().searchSeed).toBe("");
    expect(useAppStore.getState().searchFolder).toBe("/fixture/projects");
    expect(useAppStore.getState().searchSourceHint).toBe("scan");
  });

  it("shows the scan progress in the header and leaves the chart clear", async () => {
    feed.summary = makeSummary("scanning");
    feed.layout = makeLayout("scanning");
    renderScanPage();

    const bar = await screen.findByRole("progressbar", {
      name: "Scan progress",
    });
    const head = bar.closest<HTMLElement>(".scan-head");

    expect(head).not.toBeNull();
    expect(head).not.toHaveTextContent("/fixture/bulk");
    expect(head).toHaveTextContent("1.5 s");
    expect(head).toHaveTextContent("1 issues");
    expect(head).not.toHaveTextContent("4 files");
    expect(
      document.querySelector(".chart-stage [role='progressbar']"),
    ).toBeNull();
    expect(screen.queryByText(/Largest so far/)).toBeNull();
  });

  it("disables the other tabs until the scan finishes", async () => {
    feed.summary = makeSummary("scanning");
    feed.layout = makeLayout("scanning");
    renderScanPage();

    const resultsTab = await screen.findByRole("tab", { name: "Results" });
    const coverageTab = screen.getByRole("tab", { name: "Coverage" });
    const historyTab = screen.getByRole("tab", { name: "History" });
    const cleanupTab = screen.getByRole("tab", { name: "Cleanup" });

    expect(resultsTab).toBeEnabled();
    expect(resultsTab).toHaveAttribute("aria-selected", "true");
    expect(coverageTab).toBeDisabled();
    expect(historyTab).toBeDisabled();
    expect(cleanupTab).toBeDisabled();

    fireEvent.click(coverageTab);
    fireEvent.keyDown(resultsTab, { key: "ArrowRight" });
    expect(resultsTab).toHaveAttribute("aria-selected", "true");
    expect(coverageTab).toHaveAttribute("aria-selected", "false");

    const bar = screen.getByRole("progressbar", { name: "Scan progress" });
    expect(bar.closest(".scan-head")).not.toBeNull();
    expect(bar.closest(".scan-head")).not.toHaveTextContent("4 files");
  });

  it("fills the bar with the share of the volume it has walked", async () => {
    const summary = makeSummary("scanning");
    summary.roots = [
      {
        display_path: "/",
        path_b64: "",
        volume_id: "vol-1",
        is_volume_root: true,
      },
    ];
    feed.summary = summary;
    feed.layout = makeLayout("scanning");
    feed.volumes = [
      {
        id: "vol-1",
        name: "Macintosh HD",
        mount: "/",
        file_system: "apfs",
        total_bytes: 16384,
        available_bytes: 8192,
        used_bytes: 8192,
        removable: false,
        network: false,
        kind: "ssd",
        is_home: false,
      },
    ];
    renderScanPage();

    const bar = await screen.findByRole("progressbar", {
      name: "Scan progress",
    });
    expect(bar).not.toHaveClass("is-indeterminate");
    expect(bar).toHaveAttribute("aria-valuenow", "50");
    expect(
      bar.querySelector<HTMLElement>(".progress-bar-fill")?.style.inlineSize,
    ).toBe("50%");
  });

  it("measures a folder scan by the directories it has listed", async () => {
    const summary = makeSummary("scanning");
    summary.progress = {
      ...summary.progress!,
      dirs_visited: 30,
      dirs_pending: 10,
    };
    feed.summary = summary;
    feed.layout = makeLayout("scanning");
    renderScanPage();

    const bar = await screen.findByRole("progressbar", {
      name: "Scan progress",
    });
    expect(bar).toHaveAttribute("aria-valuenow", "75");
  });

  it("names a volume root in the breadcrumb instead of a bare slash", async () => {
    feed.summary = makeSummary("complete");
    feed.volumes = [
      {
        id: "vol-1",
        name: "Macintosh HD",
        mount: "/",
        file_system: "apfs",
        total_bytes: 1000,
        available_bytes: 500,
        used_bytes: 500,
        removable: false,
        network: false,
        kind: "internal",
        is_home: false,
      },
    ];
    const layout = makeLayout("complete");
    layout.ancestors = [
      {
        id: 1,
        parent_id: 0,
        name: "/",
        path: "/",
        kind: "dir",
        size: 4096,
        allocated: 4096,
        mtime: 1_700_000_000,
        file_count: 4,
        dir_count: 2,
        flags: 0,
        is_dir: true,
        is_root: true,
      },
    ];
    feed.layout = layout;
    renderScanPage();

    await waitFor(() =>
      expect(document.querySelectorAll(".breadcrumb .crumb")).toHaveLength(2),
    );
    const crumbs = document.querySelectorAll(".breadcrumb .crumb");
    expect(crumbs[0]).toHaveTextContent("Macintosh HD");
  });

  it("keeps the stop action in the header and the primary off while scanning", async () => {
    feed.summary = makeSummary("scanning");
    feed.layout = makeLayout("scanning");
    renderScanPage();

    const stop = await screen.findByRole("button", { name: "Stop scan" });

    expect(stop).toHaveClass("danger-ghost");
    expect(stop.closest(".scan-head-actions")).not.toBeNull();
    expect(
      document.querySelector(".scan-head-actions .button.primary"),
    ).toBeNull();
    expect(
      screen.getByRole("button", { name: "More scan actions" }),
    ).toBeInTheDocument();
  });

  it("keeps the header actions on the title row without a title hint", async () => {
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    renderScanPage();

    const menu = await screen.findByRole("button", {
      name: "More scan actions",
    });

    expect(menu.closest(".scan-head-top")).not.toBeNull();
    expect(document.querySelector(".scan-head-actions")).not.toBeNull();
    expect(document.querySelector(".scan-root-path")).toBeNull();
    const heading = document.querySelector(".scan-head-title") as HTMLElement;
    expect(heading.tagName).toBe("H1");
    expect(heading).toHaveTextContent("fixture");
    expect(heading).not.toHaveAttribute("title");
    expect(heading).not.toHaveAttribute("role");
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

  it("shows the reclaimable total as the header primary", async () => {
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
      truncated_categories: [],
    };
    renderScanPage();

    const primary = await screen.findByRole("button", { name: /Review/ });

    expect(primary).toHaveClass("primary");
    expect(primary.closest(".scan-head-actions")).not.toBeNull();
    await waitFor(() => expect(primary).toHaveTextContent("1.03 GB"));

    fireEvent.click(primary);
    expect(screen.getByRole("tab", { name: "Cleanup" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
  });

  it("states that there is nothing to clean instead of a dead primary", async () => {
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    renderScanPage();

    expect(await screen.findByText("Nothing to clean")).toBeInTheDocument();
    expect(
      document.querySelector(".scan-head-actions .button.primary"),
    ).toBeNull();
  });

  it("falls back to Scan again and Summary only when cleanup cannot be read", async () => {
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    feed.cleanupError = true;
    renderScanPage();

    const tag = await screen.findByText("Summary only");
    fireEvent.pointerMove(tag, { pointerType: "mouse" });
    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "Only totals were kept for this scan. Scan again to explore it.",
    );
    const rescan = await screen.findByRole("button", { name: "Scan again" });
    expect(rescan).toHaveClass("primary");
    expect(document.querySelector(".scan-clean-state")).toBeNull();
  });

  it("keeps a read-only status beside the title and the live switch with the actions", async () => {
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
    const live = screen.getByRole("switch", { name: "Live updates" });
    const menu = screen.getByRole("button", { name: "More scan actions" });
    const heading = document.querySelector(".scan-head-heading") as HTMLElement;
    const row = document.querySelector(".scan-head-status") as HTMLElement;

    expect(document.querySelector(".scan-rail")).toBeNull();
    expect(heading).toContainElement(status);
    expect(row).not.toHaveTextContent("Live");
    expect(row.querySelector("button, [role='switch']")).toBeNull();
    expect(live).toBeChecked();
    expect(live.closest(".scan-head-actions")).not.toBeNull();
    expect(menu.closest(".scan-head-actions")).not.toBeNull();
    expect(
      screen.queryByRole("button", { name: "Open scan root" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Scan again" }),
    ).not.toBeInTheDocument();

    fireEvent.pointerDown(menu, { button: 0 });
    expect(
      await screen.findByRole("menuitem", { name: "Open scan root" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("menuitem", { name: "Scan again" }),
    ).toBeInTheDocument();
  });

  it("states a paused feed in words and resumes it from the switch", async () => {
    nodeMock.scanSetLive.mockReset().mockResolvedValue(undefined);
    feed.summary = {
      ...makeSummary("complete"),
      live: {
        enabled: true,
        state: "paused",
        added: 0,
        removed: 0,
        modified: 0,
        net_allocated: 0,
        updated_at: null,
      },
    };
    feed.layout = makeLayout("complete");
    renderScanPage();

    const live = await screen.findByRole("switch", { name: "Live updates" });
    expect(live).not.toBeChecked();
    expect(document.querySelector(".scan-head-status")).toHaveTextContent(
      "Live updates paused",
    );

    fireEvent.click(live);
    await waitFor(() =>
      expect(nodeMock.scanSetLive).toHaveBeenCalledWith("scan-1", true),
    );
  });

  it("keeps the live switch visible and off after live updates are turned off", async () => {
    nodeMock.scanSetLive.mockReset().mockResolvedValue(undefined);
    feed.summary = {
      ...makeSummary("complete"),
      live: {
        enabled: false,
        state: "off",
        added: 0,
        removed: 0,
        modified: 0,
        net_allocated: 0,
        updated_at: null,
      },
    };
    feed.layout = makeLayout("complete");
    renderScanPage();

    const live = await screen.findByRole("switch", { name: "Live updates" });
    expect(live).not.toBeChecked();

    fireEvent.click(live);
    await waitFor(() =>
      expect(nodeMock.scanSetLive).toHaveBeenCalledWith("scan-1", true),
    );
  });

  it("offers no live switch while the scan runs", async () => {
    feed.summary = {
      ...makeSummary("scanning"),
      live: {
        enabled: true,
        state: "pending",
        added: 0,
        removed: 0,
        modified: 0,
        net_allocated: 0,
        updated_at: null,
      },
    };
    feed.layout = makeLayout("scanning");
    renderScanPage();

    await screen.findByRole("button", { name: "Stop scan" });
    expect(screen.queryByRole("switch", { name: "Live updates" })).toBeNull();
  });

  it("shows a failed scan once, in the chart pane, in plain words", async () => {
    const layout = makeLayout("failed");
    feed.summary = {
      ...makeSummary("failed"),
      error: "permission denied: /private/var/db",
      error_code: "permission_denied",
      live: {
        ...makeSummary("complete").live,
        enabled: true,
        state: "pending",
      },
    };
    feed.layout = { ...layout, focus: { ...layout.focus, children: [] } };
    renderScanPage();

    const pane = await waitFor(() => {
      const node = document.querySelector<HTMLElement>(".chart-outcome");
      expect(node).not.toBeNull();
      return node!;
    });
    expect(pane).toHaveTextContent("Scan failed");
    expect(pane).toHaveTextContent(/Full Disk Access/);
    expect(pane).toHaveTextContent("permission denied: /private/var/db");
    expect(
      screen.queryByRole("progressbar", { name: "Scan progress" }),
    ).toBeNull();
    expect(document.querySelector(".inspector")).toBeNull();
    expect(screen.queryByRole("switch", { name: "Live updates" })).toBeNull();
    expect(document.querySelector(".scan-live-state")).toBeNull();
  });

  it("calls a stopped scan stopped, not failed", async () => {
    const layout = makeLayout("canceled");
    feed.summary = makeSummary("canceled");
    feed.layout = { ...layout, focus: { ...layout.focus, children: [] } };
    renderScanPage();

    const pane = await waitFor(() => {
      const node = document.querySelector<HTMLElement>(".chart-outcome");
      expect(node).not.toBeNull();
      return node!;
    });
    expect(pane).toHaveTextContent("Scan stopped");
    expect(pane).not.toHaveTextContent(/failed|went wrong/i);
  });

  it("returns focus to the menu trigger when the menu closes", async () => {
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    renderScanPage();

    const menu = await screen.findByRole("button", {
      name: "More scan actions",
    });
    menu.focus();
    fireEvent.pointerDown(menu, { button: 0 });
    await screen.findByRole("menuitem", { name: "Open scan root" });

    fireEvent.keyDown(document.activeElement ?? document, { key: "Escape" });

    await waitFor(() =>
      expect(screen.queryByRole("menu")).not.toBeInTheDocument(),
    );
    expect(menu).toHaveFocus();
  });

  it("leaves no progress bar once the scan completes", async () => {
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    renderScanPage();

    await screen.findByText("Scan complete");

    expect(
      screen.queryByRole("progressbar", { name: "Scan progress" }),
    ).toBeNull();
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

function mountScanPage() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const tree = (
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/scan/scan-1"]}>
        <Routes>
          <Route path="/scan/:scanId" element={<ScanPage />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>
  );
  const view = render(tree);
  return { client, view };
}

describe("ScanPage discovery", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    localStorage.clear();
    feed.volumes = [];
    feed.cleanup = {
      scan_id: "scan-1",
      categories: [
        {
          category: "caches",
          label: "Caches",
          count: 1,
          bytes: 2048,
          safe_bytes: 2048,
        },
      ],
      items: [],
      truncated: false,
      duplicates_truncated: false,
      truncated_categories: [],
    };
    feed.summary = makeSummary("scanning");
    feed.layout = makeLayout("scanning");
  });

  it("teaches the chart once and stops after the first drill", async () => {
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
    mountScanPage();

    expect(
      await screen.findByText(/Click to select · Double-click to zoom/),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "drill-bulk" }));

    await waitFor(() =>
      expect(
        screen.queryByText(/Click to select · Double-click to zoom/),
      ).not.toBeInTheDocument(),
    );
  });
});

describe("ScanPage remote scans", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    localStorage.clear();
    feed.volumes = [];
    feed.cleanup = {
      scan_id: "scan-1",
      categories: [],
      items: [],
      truncated: false,
      duplicates_truncated: false,
      truncated_categories: [],
    };
    feed.summary = {
      ...makeSummary("complete"),
      origin: {
        kind: "ssh",
        host: "example.com",
        port: 22,
        user: "me",
        root: "/srv",
        auth: "agent",
      },
      roots: [
        {
          display_path: "ssh://me@example.com:22/srv",
          path_b64: "",
          volume_id: null,
          is_volume_root: false,
          source: "ssh",
          read_only: true,
        },
      ],
    };
    feed.layout = makeLayout("complete");
  });

  it("hides cleanup and live controls and marks the run read-only", async () => {
    mountScanPage();

    expect(await screen.findByText("Remote · read-only")).toBeInTheDocument();
    expect(
      screen.queryByRole("tab", { name: "Cleanup" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /live/i }),
    ).not.toBeInTheDocument();
    expect(screen.queryByText("Show in Finder")).not.toBeInTheDocument();
    expect(screen.queryByText("Show in folder")).not.toBeInTheDocument();
  });
});

describe("ScanPage read-only volumes", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    localStorage.clear();
    feed.volumes = [];
    feed.cleanupCalls = 0;
    feed.cleanupError = false;
    feed.summary = {
      ...makeSummary("complete"),
      roots: [
        {
          display_path: "/Volumes/Installer",
          path_b64: "",
          volume_id: null,
          is_volume_root: true,
          read_only_mount: true,
        },
      ],
    };
    feed.layout = makeLayout("complete");
  });

  it("offers no cleanup for a volume mounted read-only", async () => {
    mountScanPage();

    expect(await screen.findByText("Read-only volume")).toBeInTheDocument();
    expect(
      screen.queryByRole("tab", { name: "Cleanup" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /^Review/ }),
    ).not.toBeInTheDocument();
    expect(
      await screen.findByRole("button", { name: "Scan again" }),
    ).toBeInTheDocument();
    expect(feed.cleanupCalls).toBe(0);
  });
});

describe("ScanPage list views", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    localStorage.clear();
    layoutGate.pending.clear();
    feed.volumes = [];
    feed.cleanup = {
      scan_id: "scan-1",
      categories: [],
      items: [],
      truncated: false,
      duplicates_truncated: false,
      truncated_categories: [],
    };
    feed.summary = makeSummary("complete");
    feed.layout = makeLayout("complete");
  });

  it("hides the side pane for Table and Types", async () => {
    renderScanPage();

    fireEvent.click(await screen.findByRole("button", { name: "Table" }));
    fireEvent.click(screen.getByRole("button", { name: "Types" }));

    expect(document.querySelector(".explorer-body")).toHaveClass("is-solo");
    expect(document.querySelector(".explorer-body .inspector")).toBeNull();
    expect(
      screen.queryByRole("complementary", { name: "Extensions" }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("columnheader", { name: "Extensions" }),
    ).toBeInTheDocument();
  });
});
