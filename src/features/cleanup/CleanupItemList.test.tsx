import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import CleanupItemList, { type CleanupListRow } from "./CleanupItemList";
import type { CleanupItem } from "@/lib/types";

function makeItems(count: number): CleanupItem[] {
  return Array.from({ length: count }, (_, index) => ({
    node_id: index + 1,
    scan_id: "scan",
    category: "developer_artifacts",
    safety: "review",
    name: `item-${index}`,
    path: `/fixture/item-${index}`,
    path_b64: "",
    size: 1024,
    allocated: 1024,
    mtime: 1_700_000_000,
    is_dir: true,
    file_type: "other",
    reason: "fixture",
  }));
}

function renderRows(rows: CleanupListRow[], selected = new Set<number>()) {
  const onToggle = vi.fn();
  const onToggleGroup = vi.fn();
  const menuItems = vi.fn((item: CleanupItem, checked: boolean) => [
    {
      label: checked ? "Deselect" : "Select",
      onSelect: () => onToggle(item.node_id),
    },
  ]);
  render(
    <CleanupItemList
      rows={rows}
      selected={selected}
      locale="en"
      truncated={false}
      onToggle={onToggle}
      onToggleGroup={onToggleGroup}
      menuItems={menuItems}
    />,
  );
  return { onToggle, onToggleGroup, menuItems };
}

function renderList(items: CleanupItem[], selected = new Set<number>()) {
  return renderRows(
    items.map((item): CleanupListRow => ({ kind: "item", item })),
    selected,
  );
}

describe("CleanupItemList", () => {
  beforeEach(() => {
    // jsdom has no layout; give the scroll container a viewport so the
    // virtualizer renders a window instead of nothing.
    vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(450);
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(800);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("renders only a window of a long list", () => {
    renderList(makeItems(2500));
    const rows = screen.getAllByRole("listitem");
    expect(rows.length).toBeGreaterThan(0);
    expect(rows.length).toBeLessThan(50);
    expect(rows[0]).toHaveAttribute("aria-posinset", "1");
    expect(rows[0]).toHaveAttribute("aria-setsize", "2500");
  });

  it("toggles a row by checkbox or row button", () => {
    const items = makeItems(5);
    const { onToggle } = renderList(items);
    const rows = screen.getAllByRole("listitem");
    fireEvent.click(rows[0]!.querySelector('input[type="checkbox"]')!);
    expect(onToggle).toHaveBeenCalledWith(1);
    fireEvent.click(rows[1]!.querySelector(".cleanup-item-main")!);
    expect(onToggle).toHaveBeenCalledWith(2);
  });

  it("opens a menu built for the row and its checked state", async () => {
    const items = makeItems(3);
    const { menuItems, onToggle } = renderList(items, new Set([1]));
    const row = screen.getAllByRole("listitem")[0]!;
    fireEvent.contextMenu(row.firstElementChild!);
    expect(menuItems).toHaveBeenCalledWith(items[0], true);
    fireEvent.click(await screen.findByRole("menuitem", { name: "Deselect" }));
    expect(onToggle).toHaveBeenCalledWith(1);
  });

  it("marks redundant copies with the copy count", async () => {
    const items = makeItems(1);
    items[0]!.name = "archive-b.mov";
    items[0]!.duplicate = {
      kept_name: "archive-a.mov",
      kept_path: "/fixture/archive-a.mov",
      kept_node_id: 9,
      kept_allocated: 1024,
      kept_mtime: 1_700_000_000,
      kept_file_type: "other",
      copies: 3,
    };
    renderList(items);
    const badge = screen.getByText("Extra copy");
    expect(badge).toBeInTheDocument();
    fireEvent.pointerMove(badge, { pointerType: "mouse" });
    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "Identical copy kept at archive-a.mov",
    );
    expect(
      screen.getByLabelText("Select for cleanup archive-b.mov (Extra copy)"),
    ).toBeInTheDocument();
  });

  it("marks the kept copy and its own checkbox", async () => {
    const items = makeItems(1);
    items[0]!.name = "archive-a.mov";
    items[0]!.duplicate = {
      kept_name: "archive-a.mov",
      kept_path: "/fixture/archive-a.mov",
      kept_node_id: 1,
      kept_allocated: 1024,
      kept_mtime: 1_700_000_000,
      kept_file_type: "other",
      copies: 2,
      kept: true,
    };
    renderList(items);
    const badge = screen.getByText("Kept");
    expect(badge).toBeInTheDocument();
    fireEvent.pointerMove(badge, { pointerType: "mouse" });
    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "This copy stays unless you select it.",
    );
    expect(
      screen.getByLabelText("Select for cleanup archive-a.mov (Kept)"),
    ).toBeInTheDocument();
  });

  it("expands a group row from the keyboard", () => {
    const rows: CleanupListRow[] = [
      {
        kind: "group",
        key: 7,
        name: "archive.mov",
        copies: 2,
        allocated: 4096,
        selected: 1,
        expanded: false,
      },
    ];
    const { onToggleGroup } = renderRows(rows);
    const group = screen.getByRole("button", { name: /archive.mov.*2 copies/ });
    expect(group).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(group);
    expect(onToggleGroup).toHaveBeenCalledWith(7);
  });

  it("renders expanded group children as nested rows", () => {
    const items = makeItems(2);
    const rows: CleanupListRow[] = [
      {
        kind: "group",
        key: 7,
        name: "archive.mov",
        copies: 2,
        allocated: 2048,
        selected: 1,
        expanded: true,
      },
      { kind: "item", item: items[0]!, nested: true },
      { kind: "item", item: items[1]!, nested: true },
    ];
    renderRows(rows);
    const nested = document.querySelectorAll(".cleanup-item.is-nested");
    expect(nested).toHaveLength(2);
  });

  it("omits safe and review tags on rows while keeping risky tags", () => {
    const items = makeItems(3);
    items[0]!.safety = "review";
    items[1]!.safety = "safe";
    items[2]!.safety = "risky";
    renderList(items);
    expect(screen.queryByText("Review")).not.toBeInTheDocument();
    expect(screen.queryByText("Safe to remove")).not.toBeInTheDocument();
    expect(screen.getByText("Risky")).toBeInTheDocument();
  });

  it("shows the empty message when there are no items", () => {
    renderList([]);
    expect(screen.queryAllByRole("listitem")).toHaveLength(0);
    expect(
      screen.getByText("No reclaimable items in this category."),
    ).toBeInTheDocument();
  });

  it("resets scroll position when resetKey changes while preserving it on re-renders", () => {
    const items = makeItems(100);
    const rows: CleanupListRow[] = items.map((item) => ({
      kind: "item",
      item,
    }));
    const onToggle = vi.fn();
    const onToggleGroup = vi.fn();
    const menuItems = vi.fn(() => []);

    const { rerender } = render(
      <CleanupItemList
        rows={rows}
        selected={new Set()}
        locale="en"
        truncated={false}
        resetKey="caches"
        onToggle={onToggle}
        onToggleGroup={onToggleGroup}
        menuItems={menuItems}
      />,
    );

    const list = screen.getByRole("list");
    list.scrollTop = 640;
    fireEvent.scroll(list);

    rerender(
      <CleanupItemList
        rows={rows}
        selected={new Set([1])}
        locale="en"
        truncated={false}
        resetKey="caches"
        onToggle={onToggle}
        onToggleGroup={onToggleGroup}
        menuItems={menuItems}
      />,
    );
    expect(list.scrollTop).toBe(640);

    rerender(
      <CleanupItemList
        rows={rows}
        selected={new Set([1])}
        locale="en"
        truncated={false}
        resetKey="logs"
        onToggle={onToggle}
        onToggleGroup={onToggleGroup}
        menuItems={menuItems}
      />,
    );
    expect(list.scrollTop).toBe(0);
  });
});
