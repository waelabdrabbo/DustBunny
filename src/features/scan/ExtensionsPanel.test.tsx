import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import type { CleanupPlan, NodeRow } from "@/lib/types";
import ExtensionsPanel from "./ExtensionsPanel";
import { EMPTY_QUEUE, useTrashQueue } from "./trashQueue";

const mockApi = vi.hoisted(() => ({
  scanExtensions: vi.fn(),
  scanExtensionFiles: vi.fn(),
  openPath: vi.fn(),
  quickLook: vi.fn(),
  cleanupPreview: vi.fn(),
  cleanupExecute: vi.fn(),
}));

vi.mock("@/lib/api", () => ({
  onCleanupProgress: vi.fn(() => Promise.resolve(() => {})),
  api: mockApi,
  isTauri: () => true,
}));

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

function stagedRow(id: number, name: string): NodeRow {
  return {
    id,
    name,
    path: `/fixture/${name}`,
    kind: "file",
    size: 8_000,
    allocated: 8_000,
    file_count: 0,
    flags: 0,
    mtime: 0,
    is_dir: false,
  };
}

function planFor(row: NodeRow, token: string): CleanupPlan {
  return {
    token,
    scan_id: "scan-1",
    items: [
      {
        node_id: row.id,
        path: row.path,
        path_b64: "",
        category: "manual",
        safety: "review",
        allocated: row.allocated,
        is_dir: false,
      },
    ],
    total_allocated: row.allocated,
    warnings: [],
  };
}

function renderPanel(props?: Partial<Parameters<typeof ExtensionsPanel>[0]>) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const onSelectExt = props?.onSelectExt ?? vi.fn();
  const onReveal = props?.onReveal ?? vi.fn();
  const onOpenFolder = props?.onOpenFolder ?? vi.fn();
  const onSelectionIdsChange = props?.onSelectionIdsChange ?? vi.fn();
  render(
    <QueryClientProvider client={client}>
      <ExtensionsPanel
        scanId="scan-1"
        focusId={1}
        revision={0}
        metric="allocated"
        locale="en"
        activeExt={null}
        onSelectExt={onSelectExt}
        onReveal={onReveal}
        onOpenFolder={onOpenFolder}
        onSelectionIdsChange={onSelectionIdsChange}
        {...props}
      />
    </QueryClientProvider>,
  );
  return { onSelectExt, onReveal, onOpenFolder, onSelectionIdsChange };
}

describe("ExtensionsPanel", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockApi.scanExtensions.mockResolvedValue({
      focus_id: 1,
      total_allocated: 10_000,
      total_logical: 9_000,
      total_files: 5,
      truncated: false,
      entries: [
        {
          ext: "mp4",
          file_type: "video",
          allocated: 8_000,
          logical: 7_500,
          files: 2,
        },
        {
          ext: "log",
          file_type: "other",
          allocated: 2_000,
          logical: 1_500,
          files: 3,
        },
      ],
    });
    mockApi.scanExtensionFiles.mockResolvedValue({
      focus_id: 1,
      ext: "mp4",
      total: 2,
      total_allocated: 10_000,
      total_logical: 9_000,
      offset: 0,
      has_more: false,
      rows: [
        {
          id: 42,
          parent_id: 7,
          name: "demo.mp4",
          path: "/Users/me/Downloads/demo.mp4",
          size: 7_500,
          allocated: 8_000,
          mtime: 1_700_000_000,
          file_type: "video",
        },
        {
          id: 43,
          parent_id: 7,
          name: "clip.mp4",
          path: "/Users/me/Downloads/clip.mp4",
          size: 1_500,
          allocated: 2_000,
          mtime: 1_700_000_000,
          file_type: "video",
        },
      ],
    });
    useTrashQueue.setState({ scanId: "", rows: EMPTY_QUEUE });
  });

  it("renders resolved sort label and drills into an extension on click", async () => {
    const user = userEvent.setup();
    const { onSelectExt } = renderPanel();

    expect(screen.getByText("Size")).toBeInTheDocument();
    expect(screen.queryByText("inspector.sortSize")).toBeNull();

    const mp4Btn = await screen.findByRole("button", { name: /^\.mp4/i });
    await user.click(mp4Btn);
    expect(onSelectExt).toHaveBeenCalledWith("mp4");
  });

  it("filters extensions by typed needle", async () => {
    const user = userEvent.setup();
    renderPanel();
    await screen.findByRole("button", { name: /^\.mp4/i });

    const input = screen.getByPlaceholderText(/Filter extensions/i);
    await user.type(input, "log");
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: /^\.mp4/i })).toBeNull();
    });
    expect(screen.getByRole("button", { name: /^\.log/i })).toBeInTheDocument();
  });

  it("supports multi-select (Cmd/Ctrl toggle, Shift extend) and multi-item Delete staging", async () => {
    const user = userEvent.setup();
    const { onSelectionIdsChange } = renderPanel({ activeExt: "mp4" });

    const first = await screen.findByRole("button", { name: /demo\.mp4/i });
    const second = screen.getByRole("button", { name: /clip\.mp4/i });
    expect(
      screen.queryByRole("button", { name: /Back to extensions/i }),
    ).toBeNull();

    await user.click(first);
    expect(onSelectionIdsChange).toHaveBeenLastCalledWith([42]);

    await user.keyboard("{Shift>}");
    await user.click(second);
    await user.keyboard("{/Shift}");
    expect(onSelectionIdsChange).toHaveBeenLastCalledWith([42, 43]);
    expect(first).toHaveAttribute("aria-pressed", "true");
    expect(second).toHaveAttribute("aria-pressed", "true");

    await user.keyboard("{Delete}");
    expect(screen.getByText("2 items")).toBeInTheDocument();

    await user.keyboard("{Escape}");
    expect(onSelectionIdsChange).toHaveBeenLastCalledWith([]);
  });

  it("renders the Trash drop tray in Types view and stages files via Delete", async () => {
    const user = userEvent.setup();
    renderPanel({ activeExt: "mp4" });

    expect(
      screen.getByText(/Drag items here to move them to Trash/i),
    ).toBeInTheDocument();

    const fileBtn = await screen.findByRole("button", { name: /demo\.mp4/i });
    fileBtn.focus();
    await user.keyboard("{Delete}");

    expect(screen.getByText("1 item")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /Move to Trash/i }),
    ).toBeInTheDocument();
  });

  it("syncs hover state on Level-1 extension rows with chart slices", async () => {
    const user = userEvent.setup();
    const onHoverId = vi.fn();
    renderPanel({
      extIdByExt: new Map([["mp4", 0x70000000]]),
      swatchById: new Map([[0x70000000, "#123456"]]),
      onHoverId,
    });

    const mp4Btn = await screen.findByRole("button", { name: /^\.mp4/i });
    await user.hover(mp4Btn);
    expect(onHoverId).toHaveBeenCalledWith(0x70000000);
    await user.unhover(mp4Btn);
    expect(onHoverId).toHaveBeenCalledWith(null);
  });

  it("matches drilled file row bottom bar color to the chart swatch", async () => {
    renderPanel({
      activeExt: "mp4",
      swatchById: new Map([[42, "rgb(10, 120, 130)"]]),
    });

    const fileBtn = await screen.findByRole("button", { name: /demo\.mp4/i });
    const bar = fileBtn.querySelector(".child-bar");
    expect(bar).toHaveStyle({ backgroundColor: "rgb(10, 120, 130)" });
  });

  it("renders a chart-synced more-items row and expands across all rows when filtering", async () => {
    const user = userEvent.setup();
    const onOpen = vi.fn();
    const onHoverId = vi.fn();
    renderPanel({
      onHoverId,
      pageSlice: {
        offset: 0,
        limit: 1,
        totalBytes: 10_000,
        moreGroup: {
          id: 999,
          count: 1,
          bytes: 2_000,
          onOpen,
        },
        moreColor: "#707888",
      },
    });

    await screen.findByRole("button", { name: /^\.mp4/i });
    expect(screen.queryByRole("button", { name: /^\.log/i })).toBeNull();

    const moreBtn = screen.getByRole("button", { name: /1 more/i });
    await user.hover(moreBtn);
    expect(onHoverId).toHaveBeenCalledWith(999);
    await user.click(moreBtn);
    expect(onOpen).toHaveBeenCalledTimes(1);

    const input = screen.getByPlaceholderText(/Filter extensions/i);
    await user.type(input, "log");
    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: /^\.log/i }),
      ).toBeInTheDocument();
    });
    expect(screen.queryByRole("button", { name: /1 more/i })).toBeNull();
  });

  it("executes the newest cleanup preview when an older one resolves last", async () => {
    const user = userEvent.setup();
    const older = deferred<CleanupPlan>();
    const latest = deferred<CleanupPlan>();
    mockApi.cleanupPreview.mockReset();
    mockApi.cleanupPreview
      .mockReturnValueOnce(older.promise)
      .mockReturnValueOnce(latest.promise);
    mockApi.cleanupExecute.mockReset();
    mockApi.cleanupExecute.mockResolvedValue({
      token: "plan-b",
      removed: 1,
      failed: 0,
      bytes: 8_000,
      errors: [],
      finished_at: "2026-12-07T00:00:00Z",
    });
    renderPanel();

    const itemA = stagedRow(42, "demo.mp4");
    const itemB = stagedRow(43, "clip.mp4");
    act(() => {
      useTrashQueue.setState({ scanId: "scan-1", rows: [itemA] });
    });
    await user.click(screen.getByRole("button", { name: "Move to Trash" }));

    const firstDialog = await screen.findByRole("dialog", {
      name: "Review cleanup",
    });
    await user.click(
      within(firstDialog).getByRole("button", { name: "Cancel" }),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole("dialog", { name: "Review cleanup" }),
      ).toBeNull(),
    );

    act(() => {
      useTrashQueue.setState({ scanId: "scan-1", rows: [itemB] });
    });
    await user.click(screen.getByRole("button", { name: "Move to Trash" }));

    await act(async () => latest.resolve(planFor(itemB, "plan-b")));
    const dialog = await screen.findByRole("dialog", {
      name: "Review cleanup",
    });
    await waitFor(() => expect(dialog).toHaveTextContent("clip.mp4"));

    await act(async () => older.resolve(planFor(itemA, "plan-a")));

    await user.click(
      within(dialog).getByRole("button", { name: /Move .* to Trash/ }),
    );

    await waitFor(() =>
      expect(mockApi.cleanupExecute).toHaveBeenCalledWith(
        "plan-b",
        "trash",
        true,
      ),
    );
    expect(mockApi.cleanupExecute).not.toHaveBeenCalledWith(
      "plan-a",
      "trash",
      true,
    );
  });
});
