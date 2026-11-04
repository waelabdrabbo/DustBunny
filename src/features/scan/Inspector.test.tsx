import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { ChartMetric, LayoutNode, NodeRow } from "@/lib/types";
import { useAppStore } from "@/lib/store";
import { useConfirmStore } from "@/lib/confirm";
import ConfirmDialog from "@/components/ConfirmDialog";
import Inspector from "./Inspector";

const apiMock = vi.hoisted(() => ({
  scanChildren: vi.fn(),
  cleanupPreview: vi.fn(),
  cleanupExecute: vi.fn(),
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
  child_count: 1,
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
  child_count: 0,
  file_count: 0,
  flags: 0,
  is_dir: false,
};

function childrenPage(rows: NodeRow[]) {
  return {
    scan_id: "scan-1",
    node_id: 1,
    total: rows.length,
    offset: 0,
    limit: 120,
    has_more: false,
    rows,
  };
}

function renderInspector(
  metric: ChartMetric = "allocated",
  hiddenSpace: { bytes: number; onOpen: () => void } | null = null,
) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <Inspector
          scanId="scan-1"
          focus={focus}
          metric={metric}
          hiddenSpace={hiddenSpace}
          locale="en"
          onFocus={() => {}}
          onReveal={() => {}}
        />
        <ConfirmDialog />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  return client;
}

beforeEach(async () => {
  await i18n.changeLanguage("en");
  useConfirmStore.setState({ request: null, resolve: null });
  useAppStore.setState({ toasts: [] });
  apiMock.scanChildren.mockReset();
  apiMock.cleanupPreview.mockReset();
  apiMock.cleanupExecute.mockReset();
  apiMock.scanChildren.mockResolvedValue(childrenPage([row]));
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

  it("ends the panel with the list, without a totals strip", async () => {
    renderInspector();

    await screen.findByRole("button", { name: /Screen_Studio\.dmg/ });
    const list = document.querySelector(".child-list");

    expect(document.querySelector(".inspector-stats")).toBeNull();
    expect(list?.parentElement).toBe(document.querySelector(".inspector"));
    expect(list?.nextElementSibling).toBeNull();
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

  it("asks before moving a dragged row to Trash", async () => {
    const user = userEvent.setup();
    renderInspector();

    const target = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    fireEvent.pointerDown(target, {
      button: 0,
      pointerId: 1,
      clientX: 300,
      clientY: 100,
    });
    fireEvent.pointerMove(target, {
      pointerId: 1,
      clientX: 220,
      clientY: 102,
    });
    fireEvent.pointerUp(target, {
      pointerId: 1,
      clientX: 220,
      clientY: 102,
    });

    const dialog = await screen.findByRole("alertdialog", {
      name: "Move to Trash?",
    });
    expect(dialog).toHaveTextContent("Screen_Studio.dmg");
    expect(apiMock.cleanupPreview).not.toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: "Move to Trash" }));

    await waitFor(() =>
      expect(apiMock.cleanupPreview).toHaveBeenCalledWith("scan-1", [
        { node_id: 7, category: "large_files", safety: "review" },
      ]),
    );
    await waitFor(() =>
      expect(apiMock.cleanupExecute).toHaveBeenCalledWith(
        "plan-1",
        "trash",
        true,
      ),
    );
    await waitFor(() =>
      expect(useAppStore.getState().toasts[0]?.title).toBe("Moved to Trash"),
    );
  });

  it("leaves a short drag alone", async () => {
    renderInspector();

    const target = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    fireEvent.pointerDown(target, {
      button: 0,
      pointerId: 1,
      clientX: 300,
      clientY: 100,
    });
    fireEvent.pointerMove(target, {
      pointerId: 1,
      clientX: 280,
      clientY: 101,
    });
    fireEvent.pointerUp(target, {
      pointerId: 1,
      clientX: 280,
      clientY: 101,
    });

    expect(
      screen.queryByRole("alertdialog", { name: "Move to Trash?" }),
    ).not.toBeInTheDocument();
    expect(apiMock.cleanupPreview).not.toHaveBeenCalled();
  });

  it("offers the same confirmation from the keyboard", async () => {
    const user = userEvent.setup();
    renderInspector();

    const target = await screen.findByRole("button", {
      name: /Screen_Studio\.dmg/,
    });
    target.focus();
    await user.keyboard("{Delete}");

    expect(
      await screen.findByRole("alertdialog", { name: "Move to Trash?" }),
    ).toBeInTheDocument();
  });

  it("reveals the trash action toward the trailing edge in RTL", async () => {
    document.documentElement.dir = "rtl";
    try {
      renderInspector();

      const target = await screen.findByRole("button", {
        name: /Screen_Studio\.dmg/,
      });
      fireEvent.pointerDown(target, {
        button: 0,
        pointerId: 1,
        clientX: 200,
        clientY: 100,
      });
      fireEvent.pointerMove(target, {
        pointerId: 1,
        clientX: 280,
        clientY: 102,
      });
      fireEvent.pointerUp(target, {
        pointerId: 1,
        clientX: 280,
        clientY: 102,
      });

      expect(
        await screen.findByRole("alertdialog", { name: "Move to Trash?" }),
      ).toBeInTheDocument();
    } finally {
      document.documentElement.dir = "ltr";
    }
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
