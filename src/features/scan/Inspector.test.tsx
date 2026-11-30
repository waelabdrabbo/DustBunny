import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ComponentProps } from "react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { runCommand } from "@/lib/commands";
import { FILTER_MORE_NODE_ID } from "@/lib/moreGroup";
import type { ChartMetric, LayoutNode, NodeRow } from "@/lib/types";
import { useAppStore } from "@/lib/store";
import { useConfirmStore } from "@/lib/confirm";
import ConfirmDialog from "@/components/ConfirmDialog";
import Inspector from "./Inspector";
import { EMPTY_QUEUE, useTrashQueue } from "./trashQueue";

const apiMock = vi.hoisted(() => ({
  scanChildren: vi.fn(),
  scanChildrenFiltered: vi.fn(),
  cleanupPreview: vi.fn(),
  cleanupExecute: vi.fn(),
  quickLook: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      ...apiMock,
    },
  };
});

const focus: LayoutNode = {
  id: 1,
  name: "fixture",
  kind: "dir",
  size: 100 * 1024,
  allocated: 100 * 1024,
  mtime: 1_700_000_000,
  file_count: 1,
  dir_count: 0,
  flags: 0,
  is_dir: true,
  is_other: false,
  other_count: 0,
  children: [],
};

const row: NodeRow = {
  id: 7,
  name: "Screen_Studio.dmg",
  path: "/fixture/Screen_Studio.dmg",
  kind: "file",
  size: 120 * 1024,
  allocated: 90 * 1024,
  mtime: 1_700_000_000,
  file_count: 0,
  flags: 0,
  is_dir: false,
};

const folderRow: NodeRow = {
  id: 8,
  name: "Archive",
  path: "/fixture/Archive",
  kind: "dir",
  size: 40 * 1024,
  allocated: 40 * 1024,
  mtime: 1_700_000_000,
  file_count: 0,
  flags: 0,
  is_dir: true,
};

const thirdRow: NodeRow = {
  id: 9,
  name: "notes.txt",
  path: "/fixture/notes.txt",
  kind: "file",
  size: 4 * 1024,
  allocated: 4 * 1024,
  mtime: 1_700_000_000,
  file_count: 0,
  flags: 0,
  is_dir: false,
};

/** Six matching rows, largest first, for a capped filtered listing. */
function matchingRows() {
  return [6000, 5000, 4000, 3000, 2000, 1000].map((bytes, index) => ({
    ...row,
    id: 20 + index,
    name: `match-${index}.log`,
    path: `/fixture/match-${index}.log`,
    size: bytes,
    allocated: bytes,
  }));
}

function childrenPage(
  rows: NodeRow[],
  overrides: Partial<{ total: number; total_bytes: number | null }> = {},
) {
  return {
    scan_id: "scan-1",
    node_id: 1,
    total: rows.length,
    total_bytes: null,
    offset: 0,
    limit: 120,
    has_more: false,
    rows,
    ...overrides,
  };
}

/** Presses a row, carries it over the tray, and releases it there. */
function carryToTray(source: HTMLElement, tray: HTMLElement) {
  fireEvent.pointerDown(source, {
    button: 0,
    pointerId: 1,
    clientX: 240,
    clientY: 400,
  });
  fireEvent.pointerMove(window, {
    pointerId: 1,
    clientX: 240,
    clientY: 430,
  });
  fireEvent.pointerOver(tray);
  fireEvent.pointerUp(window, {
    pointerId: 1,
    clientX: 240,
    clientY: 470,
  });
}

function inspectorTree(
  client: QueryClient,
  options: {
    scanId?: string;
    metric?: ChartMetric;
    hiddenSpace?: { bytes: number; onOpen: () => void } | null;
    readOnly?: boolean;
    focus?: LayoutNode;
    onFocus?: () => void;
    onReveal?: () => void;
    onHoverId?: (id: number | null) => void;
    onFilterChange?: NonNullable<
      ComponentProps<typeof Inspector>["onFilterChange"]
    >;
    pageSlice?: ComponentProps<typeof Inspector>["pageSlice"];
  } = {},
) {
  const {
    scanId = "scan-1",
    metric = "allocated",
    hiddenSpace = null,
    readOnly = false,
    focus: node = focus,
    onFocus = () => {},
    onReveal = () => {},
    onHoverId,
    onFilterChange,
    pageSlice = null,
  } = options;
  return (
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <Inspector
          scanId={scanId}
          focus={node}
          metric={metric}
          hiddenSpace={hiddenSpace}
          locale="en"
          readOnly={readOnly}
          onFocus={onFocus}
          onReveal={onReveal}
          onHoverId={onHoverId}
          onFilterChange={onFilterChange}
          pageSlice={pageSlice}
        />
        <ConfirmDialog />
      </MemoryRouter>
    </QueryClientProvider>
  );
}

function renderInspector(
  metric: ChartMetric = "allocated",
  hiddenSpace: { bytes: number; onOpen: () => void } | null = null,
  readOnly = false,
) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const view = render(inspectorTree(client, { metric, hiddenSpace, readOnly }));
  return { client, view };
}

function renderInspectorWith(
  options: NonNullable<Parameters<typeof inspectorTree>[1]>,
) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const view = render(inspectorTree(client, options));
  return { client, view };
}

beforeEach(async () => {
  await i18n.changeLanguage("en");
  useConfirmStore.setState({ request: null, resolve: null });
  useAppStore.setState({ toasts: [] });
  useTrashQueue.setState({ scanId: "", rows: EMPTY_QUEUE });
  apiMock.scanChildren.mockReset();
  apiMock.scanChildrenFiltered.mockReset();
  apiMock.cleanupPreview.mockReset();
  apiMock.cleanupExecute.mockReset();
  apiMock.quickLook.mockReset();
  apiMock.quickLook.mockResolvedValue(undefined);
  apiMock.scanChildren.mockResolvedValue(childrenPage([row]));
  apiMock.scanChildrenFiltered.mockResolvedValue(childrenPage([row]));
  apiMock.cleanupPreview.mockResolvedValue({
    token: "plan-1",
    scan_id: "scan-1",
    items: [
      {
        node_id: row.id,
        path: row.path,
        path_b64: "",
        category: "large_files",
        safety: "review",
        allocated: row.allocated,
        is_dir: false,
      },
    ],
    total_allocated: row.allocated,
    warnings: [],
  });
  apiMock.cleanupExecute.mockResolvedValue({
    token: "plan-1",
    removed: 1,
    failed: 0,
    bytes: row.allocated,
    errors: [],
    finished_at: "2026-11-02T00:00:00Z",
  });
});

describe("Inspector", () => {
  it("puts the sort control beside the folder label without a label", async () => {
    renderInspector();

    const sort = await screen.findByRole("combobox", { name: "Sort" });

    expect(sort.closest(".inspector-toolbar")).not.toBeNull();
    expect(sort.closest(".inspector-stats")).toBeNull();
    expect(screen.queryByText("Sort")).not.toBeInTheDocument();
    expect(document.querySelector(".inspector-toolbar")).toHaveTextContent(
      "Inside this folder",
    );
  });

  it("ends the panel with the trash tray, without a totals strip", async () => {
    renderInspector();

    await screen.findByRole("button", { name: /Screen_Studio\.dmg/ });
    const list = document.querySelector(".child-list");
    const tray = document.querySelector(".inspector-tray");

    expect(document.querySelector(".inspector-stats")).toBeNull();
    expect(list?.parentElement).toBe(document.querySelector(".inspector"));
    expect(list?.nextElementSibling).toBe(tray);
    expect(tray?.lastElementChild?.nextElementSibling).toBeNull();
    expect(tray).toHaveTextContent("Drag items here to move them to Trash");
  });

  it("offers one size order rather than the two metrics", async () => {
    const user = userEvent.setup();
    renderInspector();

    await user.click(await screen.findByRole("combobox", { name: "Sort" }));

    const options = await screen.findAllByRole("option");
    expect(options.map((option) => option.textContent)).toEqual([
      "Size",
      "Name",
      "Modified",
    ]);
  });

  it("reads the rows in the chart's metric", async () => {
    renderInspector("logical");

    const item = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });

    expect(item).toHaveTextContent("123 KB");
    expect(apiMock.scanChildren).toHaveBeenCalledWith(
      "scan-1",
      1,
      "size",
      0,
      120,
    );
  });

  it("selects a row instead of opening it", async () => {
    const user = userEvent.setup();
    const onReveal = vi.fn();
    const onFocus = vi.fn();
    renderInspectorWith({ onReveal, onFocus });

    const item = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    await user.click(item);

    expect(item).toHaveAttribute("aria-pressed", "true");
    expect(item.closest(".child-row")).toHaveAttribute("data-selected", "true");
    expect(onReveal).not.toHaveBeenCalled();
    expect(onFocus).not.toHaveBeenCalled();
  });

  it("opens a file on double-click", async () => {
    const user = userEvent.setup();
    const onReveal = vi.fn();
    renderInspectorWith({ onReveal });

    const item = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    await user.dblClick(item);

    expect(onReveal).toHaveBeenCalledTimes(1);
  });

  it("opens a folder with Enter rather than a click", async () => {
    const user = userEvent.setup();
    const onFocus = vi.fn();
    apiMock.scanChildren.mockResolvedValue(childrenPage([folderRow]));
    renderInspectorWith({ onFocus });

    const item = await screen.findByRole("button", { name: /Archive/ });
    await user.click(item);
    expect(onFocus).not.toHaveBeenCalled();

    await user.keyboard("{Enter}");
    expect(onFocus).toHaveBeenCalledTimes(1);
  });

  it("extends the selection from the anchor with Shift", async () => {
    const user = userEvent.setup();
    apiMock.scanChildren.mockResolvedValue(
      childrenPage([row, folderRow, thirdRow]),
    );
    renderInspectorWith({});

    await user.click(
      await screen.findByRole("button", { name: /Screen_Studio\.dmg/ }),
    );
    fireEvent.click(await screen.findByRole("button", { name: /notes\.txt/ }), {
      shiftKey: true,
    });

    expect(
      document.querySelectorAll('.child-row[data-selected="true"]'),
    ).toHaveLength(3);
  });

  it("peeks the selection as one panel, from the row that opened it", async () => {
    const user = userEvent.setup();
    document.documentElement.dataset.platform = "macos";
    try {
      apiMock.scanChildren.mockResolvedValue(
        childrenPage([row, folderRow, thirdRow]),
      );
      renderInspectorWith({});

      await user.click(await screen.findByRole("button", { name: /Archive/ }));
      fireEvent.click(
        await screen.findByRole("button", { name: /notes\.txt/ }),
        { shiftKey: true },
      );
      runCommand("quick-look");

      expect(apiMock.quickLook).toHaveBeenCalledWith(
        [folderRow.path, thirdRow.path],
        0,
      );
    } finally {
      delete document.documentElement.dataset.platform;
    }
  });

  it("stages the selection in the tray when Delete is pressed", async () => {
    const user = userEvent.setup();
    renderInspectorWith({});

    const item = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    await user.click(item);
    await user.keyboard("{Delete}");

    expect(document.querySelector(".inspector-tray")).toHaveTextContent(
      "1 item",
    );
  });

  it("lists the space no child accounts for", async () => {
    const onOpen = vi.fn();
    renderInspector("allocated", { bytes: 2048, onOpen });

    const entry = await screen.findByRole("button", { name: /Hidden space/ });
    fireEvent.click(entry);

    expect(onOpen).toHaveBeenCalledTimes(1);
    expect(entry).toHaveTextContent("2.05 KB");
  });

  it("reads on-disk bytes while the chart does", async () => {
    renderInspector();

    const item = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });

    expect(item).toHaveTextContent("92.2 KB");
    expect(apiMock.scanChildren).toHaveBeenCalledWith(
      "scan-1",
      1,
      "allocated",
      0,
      120,
    );
  });

  it("caps filtered matches at the chart row count with a more row", async () => {
    const user = userEvent.setup();
    const matches = matchingRows();
    apiMock.scanChildrenFiltered.mockResolvedValue(
      childrenPage(matches, { total: matches.length, total_bytes: 21_000 }),
    );
    renderInspectorWith({
      pageSlice: {
        nodeId: 1,
        offset: 0,
        limit: 2,
        totalBytes: 100 * 1024,
        moreGroup: null,
      },
    });

    await screen.findByRole("button", { name: /Screen_Studio\.dmg/ });
    await user.type(
      screen.getByPlaceholderText(/Filter this folder/i),
      "match",
    );

    const more = await screen.findByRole("button", { name: /4 more/i });
    expect(
      document.querySelectorAll(".child-row:not(.is-more-group)"),
    ).toHaveLength(2);
    expect(more).toHaveTextContent("10 KB");

    await user.click(more);

    await waitFor(() => {
      expect(document.querySelectorAll(".child-row")).toHaveLength(
        matches.length,
      );
    });
    expect(screen.queryByRole("button", { name: /4 more/i })).toBeNull();
  });

  it("caps filtered matches again once the filter changes", async () => {
    const user = userEvent.setup();
    const matches = matchingRows();
    apiMock.scanChildrenFiltered.mockResolvedValue(
      childrenPage(matches, { total: matches.length, total_bytes: 21_000 }),
    );
    renderInspectorWith({
      pageSlice: {
        nodeId: 1,
        offset: 0,
        limit: 2,
        totalBytes: 100 * 1024,
        moreGroup: null,
      },
    });

    const input = screen.getByPlaceholderText(/Filter this folder/i);
    await user.type(input, "match");
    const more = await screen.findByRole("button", { name: /4 more/i });
    await user.click(more);
    await waitFor(() => {
      expect(screen.queryByRole("button", { name: /4 more/i })).toBeNull();
    });

    await user.clear(input);
    await user.type(input, "other");

    expect(
      await screen.findByRole("button", { name: /4 more/i }),
    ).toBeInTheDocument();
    expect(
      document.querySelectorAll(".child-row:not(.is-more-group)"),
    ).toHaveLength(2);
  });

  it("reports the matches the cap hides to the chart", async () => {
    const user = userEvent.setup();
    const matches = matchingRows();
    const onFilterChange = vi.fn();
    const onHoverId = vi.fn();
    apiMock.scanChildrenFiltered.mockResolvedValue(
      childrenPage(matches, { total: matches.length, total_bytes: 21_000 }),
    );
    renderInspectorWith({
      onFilterChange,
      onHoverId,
      pageSlice: {
        nodeId: 1,
        offset: 0,
        limit: 2,
        totalBytes: 100 * 1024,
        moreGroup: null,
      },
    });

    await user.type(
      screen.getByPlaceholderText(/Filter this folder/i),
      "match",
    );
    const more = await screen.findByRole("button", { name: /4 more/i });

    await waitFor(() => {
      expect(onFilterChange).toHaveBeenLastCalledWith({
        text: "match",
        rows: matches,
        remainder: { ids: [22, 23, 24, 25], count: 4, bytes: 10_000 },
      });
    });

    await user.hover(more);
    expect(onHoverId).toHaveBeenCalledWith(FILTER_MORE_NODE_ID);
    await user.unhover(more);
    expect(onHoverId).toHaveBeenCalledWith(null);

    await user.click(more);
    await waitFor(() => {
      expect(onFilterChange).toHaveBeenLastCalledWith({
        text: "match",
        rows: matches,
        remainder: null,
      });
    });
  });

  it("queues a row dropped on the tray, then trashes it after asking", async () => {
    const user = userEvent.setup();
    renderInspector();

    const source = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    const tray = document.querySelector(".inspector-tray") as HTMLElement;

    carryToTray(source, tray);

    expect(tray).toHaveTextContent("1 item");
    expect(tray).toHaveTextContent("92.2 KB");
    expect(source.closest(".child-row")).toHaveClass("is-queued");
    expect(apiMock.cleanupPreview).not.toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: "Move to Trash" }));

    await waitFor(() =>
      expect(apiMock.cleanupPreview).toHaveBeenCalledWith("scan-1", [
        { node_id: 7, category: "manual", safety: "review" },
      ]),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Review cleanup",
    });
    expect(dialog).toHaveTextContent("Screen_Studio.dmg");

    await user.click(
      within(dialog).getByRole("button", { name: /Move .* to Trash/ }),
    );

    await waitFor(() =>
      expect(apiMock.cleanupExecute).toHaveBeenCalledWith(
        "plan-1",
        "trash",
        true,
      ),
    );
    const resultDialog = await screen.findByRole("dialog", {
      name: "Cleanup finished",
    });
    expect(
      within(resultDialog).getByRole("button", { name: "Show Trash" }),
    ).toBeInTheDocument();
    await user.click(
      within(resultDialog).getByRole("button", { name: "Done" }),
    );
    await waitFor(() =>
      expect(document.querySelector(".inspector-tray")).toHaveTextContent(
        "Drag items here to move them to Trash",
      ),
    );
  });

  it("counts every dropped row in one plan", async () => {
    const user = userEvent.setup();
    const second: NodeRow = {
      ...row,
      id: 8,
      name: "Archive.zip",
      path: "/fixture/Archive.zip",
      size: 64 * 1024,
      allocated: 60 * 1024,
    };
    apiMock.scanChildren.mockResolvedValue(childrenPage([row, second]));
    renderInspector();

    const first = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    const other = await screen.findByRole("button", { name: /Archive\.zip/ });
    const tray = document.querySelector(".inspector-tray") as HTMLElement;

    carryToTray(first, tray);
    carryToTray(other, tray);

    expect(tray).toHaveTextContent("2 items");

    await user.click(screen.getByRole("button", { name: "Move to Trash" }));
    await waitFor(() =>
      expect(apiMock.cleanupPreview).toHaveBeenCalledWith("scan-1", [
        { node_id: 7, category: "manual", safety: "review" },
        { node_id: 8, category: "manual", safety: "review" },
      ]),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Review cleanup",
    });
    await user.click(
      within(dialog).getByRole("button", { name: /Move .* to Trash/ }),
    );
    await waitFor(() =>
      expect(apiMock.cleanupExecute).toHaveBeenCalledWith(
        "plan-1",
        "trash",
        true,
      ),
    );
  });

  it("carries every selected row to the tray", async () => {
    apiMock.scanChildren.mockResolvedValue(
      childrenPage([row, folderRow, thirdRow]),
    );
    renderInspector();

    const first = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    const last = await screen.findByRole("button", { name: /notes\.txt/ });
    fireEvent.click(first);
    fireEvent.click(last, { shiftKey: true });
    const tray = document.querySelector(".inspector-tray") as HTMLElement;

    fireEvent.pointerDown(last, {
      button: 0,
      pointerId: 1,
      clientX: 240,
      clientY: 400,
    });
    fireEvent.pointerMove(window, {
      pointerId: 1,
      clientX: 240,
      clientY: 430,
    });

    expect(document.querySelector(".carry-ghost")).toHaveTextContent("3 items");

    fireEvent.pointerOver(tray);
    fireEvent.pointerUp(window, {
      pointerId: 1,
      clientX: 240,
      clientY: 470,
    });

    expect(tray).toHaveTextContent("3 items");
    expect(document.querySelectorAll(".child-row.is-queued")).toHaveLength(3);
  });

  it("carries only the pressed row when it is outside the selection", async () => {
    apiMock.scanChildren.mockResolvedValue(
      childrenPage([row, folderRow, thirdRow]),
    );
    renderInspector();

    const first = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    const folder = await screen.findByRole("button", { name: /Archive/ });
    const last = await screen.findByRole("button", { name: /notes\.txt/ });
    fireEvent.click(first);
    fireEvent.click(folder, { metaKey: true });
    const tray = document.querySelector(".inspector-tray") as HTMLElement;

    carryToTray(last, tray);

    expect(tray).toHaveTextContent("1 item");
    expect(tray).toHaveTextContent("4.1 KB");
    expect(document.querySelectorAll(".child-row.is-queued")).toHaveLength(1);
    expect(last.closest(".child-row")).toHaveClass("is-queued");
  });

  it("ignores a release over the tray that did not come from a row", async () => {
    renderInspector();

    await screen.findByRole("button", { name: /Screen_Studio\.dmg/ });
    const tray = document.querySelector(".inspector-tray") as HTMLElement;
    fireEvent.pointerOver(tray);
    fireEvent.pointerUp(window, {
      pointerId: 1,
      clientX: 240,
      clientY: 470,
    });

    expect(tray).toHaveTextContent("Drag items here to move them to Trash");
    expect(apiMock.cleanupPreview).not.toHaveBeenCalled();
  });

  it("carries the row under the pointer and only lands on the tray", async () => {
    renderInspector();

    const source = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    const tray = document.querySelector(".inspector-tray") as HTMLElement;

    fireEvent.pointerDown(source, {
      button: 0,
      pointerId: 1,
      clientX: 240,
      clientY: 400,
    });
    fireEvent.pointerMove(window, {
      pointerId: 1,
      clientX: 240,
      clientY: 430,
    });

    expect(document.querySelector(".carry-ghost")).toHaveTextContent(
      "Screen_Studio.dmg",
    );
    expect(source.closest(".child-row")).toHaveClass("is-carried");
    expect(tray).toHaveClass("is-ready");

    fireEvent.pointerUp(window, {
      pointerId: 1,
      clientX: 240,
      clientY: 300,
    });

    expect(document.querySelector(".carry-ghost")).toBeNull();
    expect(tray).toHaveTextContent("Drag items here to move them to Trash");
    expect(apiMock.cleanupPreview).not.toHaveBeenCalled();
  });

  it("does not queue a carried row when Escape cancels the carry", async () => {
    renderInspector();

    const source = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    const tray = document.querySelector(".inspector-tray") as HTMLElement;
    fireEvent.pointerDown(source, {
      button: 0,
      pointerId: 1,
      clientX: 240,
      clientY: 400,
    });
    fireEvent.pointerMove(window, {
      pointerId: 1,
      clientX: 240,
      clientY: 430,
    });
    fireEvent.keyDown(window, { key: "Escape" });
    fireEvent.pointerOver(tray);
    fireEvent.pointerUp(window, {
      pointerId: 1,
      clientX: 240,
      clientY: 470,
    });

    expect(document.querySelector(".carry-ghost")).toBeNull();
    expect(tray).toHaveTextContent("Drag items here to move them to Trash");
  });

  it("keeps queued rows across folder navigations within the same scan", async () => {
    const { client, view } = renderInspector();

    const source = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    const tray = document.querySelector(".inspector-tray") as HTMLElement;
    carryToTray(source, tray);
    expect(tray).toHaveTextContent("1 item");

    view.rerender(
      inspectorTree(client, { focus: { ...focus, id: 2, name: "elsewhere" } }),
    );

    expect(document.querySelector(".inspector-tray")).toHaveTextContent(
      "1 item",
    );

    view.rerender(
      inspectorTree(client, { scanId: "scan-2", focus: { ...focus, id: 2 } }),
    );

    expect(document.querySelector(".inspector-tray")).toHaveTextContent(
      "Drag items here to move them to Trash",
    );
  });

  it("leaves a press that never travels alone", async () => {
    renderInspector();

    const source = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    const tray = document.querySelector(".inspector-tray") as HTMLElement;
    fireEvent.pointerDown(source, {
      button: 0,
      pointerId: 1,
      clientX: 240,
      clientY: 400,
    });
    fireEvent.pointerMove(window, {
      pointerId: 1,
      clientX: 242,
      clientY: 402,
    });
    fireEvent.pointerOver(tray);
    fireEvent.pointerUp(window, {
      pointerId: 1,
      clientX: 242,
      clientY: 402,
    });

    expect(tray).toHaveTextContent("Drag items here to move them to Trash");
  });

  it("empties the tray with Clear", async () => {
    const user = userEvent.setup();
    renderInspector();

    const source = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    const tray = document.querySelector(".inspector-tray") as HTMLElement;
    carryToTray(source, tray);
    expect(tray).toHaveTextContent("1 item");

    await user.click(screen.getByRole("button", { name: "Clear" }));

    expect(tray).toHaveTextContent("Drag items here to move them to Trash");
    expect(source.closest(".child-row")).not.toHaveClass("is-queued");
  });

  it("queues the focused row from the keyboard without trashing it", async () => {
    const user = userEvent.setup();
    renderInspector();

    const target = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    target.focus();
    await user.keyboard("{Delete}");

    expect(document.querySelector(".inspector-tray")).toHaveTextContent(
      "1 item",
    );
    expect(
      screen.queryByRole("alertdialog", { name: "Move to Trash?" }),
    ).not.toBeInTheDocument();
    expect(apiMock.cleanupPreview).not.toHaveBeenCalled();
  });

  it("leaves a read-only scan without a tray or a carried row", async () => {
    renderInspector("allocated", null, true);

    const source = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    fireEvent.pointerDown(source, {
      button: 0,
      pointerId: 1,
      clientX: 240,
      clientY: 400,
    });
    fireEvent.pointerMove(window, {
      pointerId: 1,
      clientX: 240,
      clientY: 470,
    });

    expect(document.querySelector(".inspector-tray")).toBeNull();
    expect(document.querySelector(".carry-ghost")).toBeNull();
  });

  it("offers the same destructive action in the row menu", async () => {
    renderInspector();

    const target = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    fireEvent.contextMenu(target);

    expect(
      await screen.findByRole("menuitem", { name: "Move to Trash" }),
    ).toBeInTheDocument();
  });
});
