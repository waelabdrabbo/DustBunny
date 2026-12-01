import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import {
  afterAll,
  beforeAll,
  beforeEach,
  describe,
  expect,
  it,
  vi,
} from "vitest";
import i18n from "@/i18n";
import { runCommand } from "@/lib/commands";
import { HIDDEN_NODE_ID } from "@/lib/hidden";
import type { ExtensionFileRow, LayoutNode, NodeRow } from "@/lib/types";
import type { ListSort, ListSortField } from "./listItems";
import ScanListView from "./ScanListView";
import { EMPTY_QUEUE, useTrashQueue } from "./trashQueue";

const apiMock = vi.hoisted(() => ({
  scanChildren: vi.fn(),
  scanNode: vi.fn(),
  scanExtensions: vi.fn(),
  scanExtensionFiles: vi.fn(),
  cleanupPreview: vi.fn(),
  cleanupExecute: vi.fn(),
  revealPath: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return { ...actual, api: { ...actual.api, ...apiMock } };
});

function node(
  id: number,
  name: string,
  bytes: number,
  extra: Partial<LayoutNode> = {},
): LayoutNode {
  return {
    id,
    name,
    kind: extra.is_dir ? "dir" : "file",
    size: bytes,
    allocated: bytes,
    mtime: 1_700_000_000,
    file_count: 1,
    dir_count: 0,
    flags: 0,
    is_dir: false,
    is_other: false,
    other_count: 0,
    children: [],
    ...extra,
  };
}

const archive = node(2, "Archive", 60_000, { is_dir: true, kind: "dir" });
const movie = node(3, "movie.mov", 30_000);
const notes = node(4, "notes.txt", 5_000);
const root = node(1, "fixture", 100_000, {
  is_dir: true,
  kind: "dir",
  children: [archive, movie, notes],
});

const nested: NodeRow = {
  id: 9,
  name: "inner.zip",
  path: "/fixture/Archive/inner.zip",
  kind: "file",
  size: 40_000,
  allocated: 40_000,
  mtime: 1_700_000_000,
  file_count: 1,
  flags: 0,
  is_dir: false,
};

function listedRow(item: LayoutNode): NodeRow {
  return {
    id: item.id,
    name: item.name,
    path: `/fixture/${item.name}`,
    kind: item.kind,
    size: item.size,
    allocated: item.allocated,
    mtime: item.mtime,
    file_count: item.file_count,
    flags: item.flags,
    is_dir: item.is_dir,
  };
}

const rootListing: NodeRow[] = [
  listedRow(archive),
  listedRow(movie),
  listedRow(notes),
  listedRow(node(5, "tiny.log", 200)),
];

function extensionFile(
  id: number,
  name: string,
  bytes: number,
): ExtensionFileRow {
  return {
    id,
    parent_id: root.id,
    name,
    path: `/fixture/Downloads/${name}`,
    size: bytes,
    allocated: bytes,
    mtime: 1_700_000_000,
    file_type: "binary",
  };
}

const dmgFiles: ExtensionFileRow[] = [
  extensionFile(101, "installer.dmg", 20_000),
  extensionFile(102, "tool.dmg", 15_000),
  extensionFile(103, "spare.dmg", 15_000),
  extensionFile(104, "old.dmg", 10_000),
  extensionFile(105, "tiny.dmg", 10_000),
];

const looseFiles: ExtensionFileRow[] = [
  {
    ...extensionFile(201, "README", 20_000),
    path: "/fixture/README",
    file_type: "document",
  },
  {
    ...extensionFile(202, "LICENSE", 10_000),
    path: "/fixture/LICENSE",
    file_type: "document",
  },
];

const extensionStats = {
  focus_id: root.id,
  total_allocated: 100_000,
  total_logical: 100_000,
  total_files: 7,
  entries: [
    {
      ext: "dmg",
      file_type: "binary",
      allocated: 70_000,
      logical: 70_000,
      files: 5,
    },
    {
      ext: "",
      file_type: "other",
      allocated: 30_000,
      logical: 30_000,
      files: 2,
    },
  ],
  truncated: false,
};

function renderList(
  view: "table" | "columns",
  options: {
    root?: LayoutNode;
    readOnly?: boolean;
    onFocus?: (id: number) => void;
    complete?: boolean;
    sort?: ListSort;
    onToggleSort?: (field: ListSortField) => void;
    matches?: NodeRow[] | null;
    pane?: "items" | "types";
    focusId?: number | null;
  } = {},
) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const tray = document.createElement("div");
  document.body.append(tray);
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <ScanListView
          view={view}
          pane={options.pane ?? "items"}
          scanId="scan-1"
          root={options.root ?? root}
          focusId={options.focusId ?? null}
          metric="allocated"
          locale="en"
          readOnly={options.readOnly ?? false}
          filterActive={false}
          hoveredId={null}
          onHoverId={() => {}}
          onSelectionIdsChange={() => {}}
          onFocus={options.onFocus ?? (() => {})}
          sort={options.sort ?? { field: "size", desc: true }}
          onToggleSort={options.onToggleSort ?? (() => {})}
          complete={options.complete ?? false}
          matches={options.matches ?? null}
          trayContainer={tray}
        />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  return { tray };
}

const sized = {
  clientHeight: Object.getOwnPropertyDescriptor(
    HTMLElement.prototype,
    "clientHeight",
  ),
  clientWidth: Object.getOwnPropertyDescriptor(
    HTMLElement.prototype,
    "clientWidth",
  ),
};

beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, "clientHeight", {
    configurable: true,
    get: () => 600,
  });
  Object.defineProperty(HTMLElement.prototype, "clientWidth", {
    configurable: true,
    get: () => 800,
  });
});

afterAll(() => {
  if (sized.clientHeight) {
    Object.defineProperty(
      HTMLElement.prototype,
      "clientHeight",
      sized.clientHeight,
    );
  }
  if (sized.clientWidth) {
    Object.defineProperty(
      HTMLElement.prototype,
      "clientWidth",
      sized.clientWidth,
    );
  }
});

beforeEach(async () => {
  await i18n.changeLanguage("en");
  useTrashQueue.setState({ scanId: "", rows: EMPTY_QUEUE });
  apiMock.scanChildren.mockReset();
  apiMock.scanNode.mockReset();
  apiMock.scanExtensions.mockReset();
  apiMock.scanExtensions.mockResolvedValue(extensionStats);
  apiMock.scanExtensionFiles.mockReset();
  apiMock.scanExtensionFiles.mockImplementation(
    async (
      _scan: string,
      _focus: number | null,
      ext: string,
      _sort: string,
      _metric: string,
      offset: number,
    ) => {
      const all = ext === "dmg" ? dmgFiles : looseFiles;
      const rows = all.slice(offset, offset + 2);
      const bytes = all.reduce((sum, row) => sum + row.allocated, 0);
      return {
        focus_id: root.id,
        ext,
        total: all.length,
        total_allocated: bytes,
        total_logical: bytes,
        offset,
        has_more: offset + rows.length < all.length,
        rows,
      };
    },
  );
  apiMock.scanChildren.mockImplementation(
    async (_scan: string, id: number, _sort: string, offset: number) => {
      const all = id === root.id ? rootListing : [nested];
      const rows = all.slice(offset, offset + 2);
      return {
        scan_id: "scan-1",
        node_id: id,
        total: all.length,
        total_bytes: null,
        offset,
        limit: 500,
        has_more: offset + rows.length < all.length,
        rows,
      };
    },
  );
  apiMock.scanNode.mockImplementation(async (_scan: string, id: number) => ({
    id,
    parent_id: 1,
    name: id === movie.id ? movie.name : "x",
    path: id === movie.id ? "/fixture/movie.mov" : `/fixture/${id}`,
    kind: "file",
    size: 0,
    allocated: 0,
    mtime: 0,
    file_count: 0,
    dir_count: 0,
    flags: 0,
    is_dir: false,
    is_root: false,
  }));
});

function tableRow(name: string): HTMLElement {
  const found = Array.from(
    document.querySelectorAll<HTMLElement>(".pro-table-row"),
  ).find((row) => row.getAttribute("data-name") === name);
  if (!found) throw new Error(`no row ${name}`);
  return found;
}

describe("ScanListView table", () => {
  it("offers the inspector's row menu on a right-click", async () => {
    renderList("table");
    fireEvent.contextMenu(tableRow("movie.mov"));

    expect(
      await screen.findByRole("menuitem", { name: "Move to Trash" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: /copy path/i })).toBeVisible();
    expect(screen.getByRole("menuitem", { name: /Offload to/i })).toBeVisible();
    expect(tableRow("movie.mov")).toHaveAttribute("aria-selected", "true");
  });

  it("offers no menu on a read-only scan beyond copying", async () => {
    renderList("table", { readOnly: true });
    fireEvent.contextMenu(tableRow("movie.mov"));

    expect(
      await screen.findByRole("menuitem", { name: /copy path/i }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("menuitem", { name: "Move to Trash" }),
    ).not.toBeInTheDocument();
  });

  it("extends the selection with Shift and stages it with Delete", async () => {
    const user = userEvent.setup();
    const { tray } = renderList("table");

    await user.click(tableRow("Archive"));
    fireEvent.click(tableRow("notes.txt"), { shiftKey: true });
    tableRow("notes.txt").focus();
    await user.keyboard("{Delete}");

    expect(tray).toHaveTextContent("3 items");
    expect(
      screen.getByRole("combobox", { name: "Collector delete mode" }),
    ).toHaveTextContent("Move to Trash");
  });

  it("opens a file by revealing its looked-up path", async () => {
    apiMock.revealPath.mockResolvedValue(undefined);
    renderList("table");

    fireEvent.doubleClick(tableRow("movie.mov"));

    await waitFor(() =>
      expect(apiMock.revealPath).toHaveBeenCalledWith("/fixture/movie.mov"),
    );
  });

  it("drills into a folder on Enter", async () => {
    const user = userEvent.setup();
    const onFocus = vi.fn();
    renderList("table", { onFocus });

    tableRow("Archive").focus();
    await user.keyboard("{Enter}");

    expect(onFocus).toHaveBeenCalledWith(archive.id);
  });

  it("loads a folder past the chart's depth when it is expanded", async () => {
    const user = userEvent.setup();
    renderList("table");

    tableRow("Archive").focus();
    await user.keyboard("{ArrowRight}");

    expect(await screen.findByText("inner.zip")).toBeInTheDocument();
    expect(apiMock.scanChildren).toHaveBeenCalledWith(
      "scan-1",
      archive.id,
      "allocated",
      0,
      500,
    );
  });

  it("lists every child of the folder, page by page, not the chart's slice", async () => {
    renderList("table", { complete: true });

    await waitFor(() => expect(tableRow("tiny.log")).toBeInTheDocument());
    expect(apiMock.scanChildren).toHaveBeenCalledWith(
      "scan-1",
      root.id,
      "allocated",
      2,
      500,
    );
  });

  it("orders rows by the shared sort and asks for a new one from a header", async () => {
    const user = userEvent.setup();
    const onToggleSort = vi.fn();
    renderList("table", {
      sort: { field: "name", desc: false },
      onToggleSort,
    });

    const names = Array.from(
      document.querySelectorAll(".pro-table-row .pro-table-name"),
    ).map((element) => element.textContent);
    expect(names).toEqual(["Archive", "movie.mov", "notes.txt"]);

    await user.click(screen.getByRole("button", { name: /On disk/ }));
    expect(onToggleSort).toHaveBeenCalledWith("size");
  });

  it("lists the hidden space and opens it", async () => {
    const user = userEvent.setup();
    const onFocus = vi.fn();
    const hidden = node(HIDDEN_NODE_ID, "hidden", 9_000);
    renderList("table", {
      onFocus,
      root: { ...root, children: [...root.children, hidden] },
    });

    await user.click(tableRow("Hidden space"));

    expect(onFocus).toHaveBeenCalledWith(HIDDEN_NODE_ID);
  });

  it("copies the selected paths from the menu bar command", async () => {
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });
    renderList("table");

    await user.click(tableRow("movie.mov"));
    runCommand("copy-path");

    await waitFor(() =>
      expect(writeText).toHaveBeenCalledWith("/fixture/movie.mov"),
    );
  });
});

describe("ScanListView columns", () => {
  it("opens a folder's contents in the next column", async () => {
    const user = userEvent.setup();
    renderList("columns");

    await user.click(screen.getByRole("button", { name: /Archive/ }));

    expect(
      await screen.findByRole("button", { name: /inner\.zip/ }),
    ).toBeInTheDocument();
  });

  it("offers the row menu and stages rows with Delete", async () => {
    const user = userEvent.setup();
    const { tray } = renderList("columns");
    const item = screen.getByRole("button", { name: /movie\.mov/ });

    fireEvent.contextMenu(item);
    expect(
      await screen.findByRole("menuitem", { name: "Move to Trash" }),
    ).toBeInTheDocument();
    await user.keyboard("{Escape}");

    await user.click(item);
    item.focus();
    await user.keyboard("{Delete}");

    expect(tray).toHaveTextContent("1 item");
  });

  it("lists every child in the first column once the listing loads", async () => {
    renderList("columns", { complete: true });

    expect(
      await screen.findByRole("button", { name: /tiny\.log/ }),
    ).toBeInTheDocument();
  });
});

describe("ScanListView filter matches", () => {
  const deep: NodeRow = {
    ...nested,
    id: 21,
    name: "deep.log",
    path: "/fixture/a/b/c/deep.log",
    allocated: 9_000,
    size: 9_000,
  };
  const shallow: NodeRow = {
    ...nested,
    id: 22,
    name: "top.log",
    path: "/fixture/top.log",
    allocated: 1_000,
    size: 1_000,
  };

  it.each(["table", "columns"] as const)(
    "lists matches flat with their location in the %s view",
    async (view) => {
      const user = userEvent.setup();
      const { tray } = renderList(view, { matches: [shallow, deep] });

      const names = Array.from(
        document.querySelectorAll(".pro-table-row .pro-table-cell.is-name"),
      ).map((element) => element.textContent);
      expect(names).toEqual(["deep.log", "top.log"]);
      expect(tableRow("deep.log")).toHaveTextContent("/fixture/a/b/c");
      expect(
        screen.getByRole("columnheader", { name: "Location" }),
      ).toBeInTheDocument();
      if (view === "table") {
        expect(document.querySelector(".pro-table-twist-spacer")).toBeNull();
        expect(
          tableRow("deep.log").querySelector<HTMLElement>(
            ".pro-table-cell.is-name",
          )?.style.paddingInlineStart,
        ).toBe("");
      }

      await user.click(tableRow("deep.log"));
      tableRow("deep.log").focus();
      await user.keyboard("{Delete}");
      expect(tray).toHaveTextContent("1 item");
    },
  );

  it("falls back to the flat matches in the types list", async () => {
    renderList("table", { pane: "types", matches: [shallow, deep] });

    expect(tableRow("deep.log")).toHaveTextContent("/fixture/a/b/c");
    expect(tableRow("top.log")).toBeInTheDocument();
    expect(document.querySelector('[data-name=".dmg"]')).toBeNull();
    expect(apiMock.scanExtensions).not.toHaveBeenCalled();
  });
});

describe("ScanListView types", () => {
  async function expandDmg(user: ReturnType<typeof userEvent.setup>) {
    await waitFor(() => expect(tableRow(".dmg")).toBeInTheDocument());
    await user.click(
      within(tableRow(".dmg")).getByRole("button", { name: "Expand" }),
    );
    await waitFor(() => expect(tableRow("installer.dmg")).toBeInTheDocument());
  }

  it("lists one row per extension with its files, size, and share", async () => {
    const user = userEvent.setup();
    renderList("table", { pane: "types" });

    await waitFor(() => expect(tableRow(".dmg")).toBeInTheDocument());
    expect(tableRow(".dmg")).toHaveTextContent("70 KB");
    expect(tableRow(".dmg")).toHaveTextContent("5");
    expect(tableRow(".dmg")).toHaveTextContent("70%");
    expect(tableRow("(no extension)")).toHaveTextContent("30 KB");
    expect(apiMock.scanExtensions).toHaveBeenCalledWith(
      "scan-1",
      null,
      "allocated",
      500,
    );

    await user.click(tableRow(".dmg"));
    expect(tableRow(".dmg")).toHaveAttribute("aria-selected", "true");
  });

  it("loads every page of an expanded extension's files", async () => {
    const user = userEvent.setup();
    renderList("table", { pane: "types" });
    await expandDmg(user);

    expect(await screen.findByText("tiny.dmg")).toBeInTheDocument();
    expect(tableRow("installer.dmg")).toHaveTextContent("/fixture/Downloads");
    expect(apiMock.scanExtensionFiles).toHaveBeenCalledWith(
      "scan-1",
      null,
      "dmg",
      "size",
      "allocated",
      0,
      500,
    );
    expect(apiMock.scanExtensionFiles).toHaveBeenCalledWith(
      "scan-1",
      null,
      "dmg",
      "size",
      "allocated",
      2,
      500,
    );
    expect(apiMock.scanExtensionFiles).toHaveBeenCalledWith(
      "scan-1",
      null,
      "dmg",
      "size",
      "allocated",
      4,
      500,
    );
  });

  it("gives an extension's files the row menu and Delete to the tray", async () => {
    const user = userEvent.setup();
    const { tray } = renderList("table", { pane: "types" });
    await expandDmg(user);

    fireEvent.contextMenu(tableRow("installer.dmg"));
    expect(
      await screen.findByRole("menuitem", { name: "Move to Trash" }),
    ).toBeInTheDocument();
    await user.keyboard("{Escape}");

    await user.click(tableRow("tool.dmg"));
    tableRow("tool.dmg").focus();
    await user.keyboard("{Delete}");

    expect(tray).toHaveTextContent("1 item");
  });

  it("offers no menu or file actions on an extension row", async () => {
    const user = userEvent.setup();
    const { tray } = renderList("table", { pane: "types" });
    await waitFor(() => expect(tableRow(".dmg")).toBeInTheDocument());

    fireEvent.contextMenu(tableRow(".dmg"));

    expect(screen.queryByRole("menuitem")).not.toBeInTheDocument();
    expect(screen.queryByText("Move to Trash")).not.toBeInTheDocument();
    await user.click(tableRow(".dmg"));
    expect(tableRow(".dmg")).toHaveAttribute("aria-selected", "true");

    tableRow(".dmg").focus();
    await user.keyboard("{Delete}");
    expect(tray).not.toHaveTextContent("1 item");
  });

  it("publishes an extension's file rows to the menu-bar commands", async () => {
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });
    renderList("table", { pane: "types" });
    await expandDmg(user);

    await user.click(tableRow("tool.dmg"));
    runCommand("copy-path");

    await waitFor(() =>
      expect(writeText).toHaveBeenCalledWith("/fixture/Downloads/tool.dmg"),
    );
  });

  it("opens an extension's files in the second column", async () => {
    const user = userEvent.setup();
    renderList("columns", { pane: "types" });

    await user.click(await screen.findByRole("button", { name: /^\.dmg/ }));

    expect(
      await screen.findByRole("button", { name: /installer\.dmg/ }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /^\(no extension\)/ }),
    ).toBeInTheDocument();
    expect(apiMock.scanExtensionFiles).toHaveBeenCalledWith(
      "scan-1",
      null,
      "dmg",
      "size",
      "allocated",
      0,
      500,
    );
  });

  it("indents nested extension rows by one step without double-padding the top level", async () => {
    const user = userEvent.setup();
    renderList("table", { pane: "types" });
    await expandDmg(user);

    expect(
      tableRow(".dmg").querySelector<HTMLElement>(".pro-table-cell.is-name")
        ?.style.paddingInlineStart,
    ).toBe("");
    expect(
      tableRow("tool.dmg").querySelector<HTMLElement>(".pro-table-cell.is-name")
        ?.style.paddingInlineStart,
    ).toBe("18px");
  });
});
