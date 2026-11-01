import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import CleanupItemList from "./CleanupItemList";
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
    reason: "fixture",
  }));
}

function renderList(items: CleanupItem[], selected = new Set<number>()) {
  const onToggle = vi.fn();
  const menuItems = vi.fn((item: CleanupItem, checked: boolean) => [
    {
      label: checked ? "Deselect" : "Select",
      onSelect: () => onToggle(item.node_id),
    },
  ]);
  render(
    <CleanupItemList
      items={items}
      selected={selected}
      locale="en"
      truncated={false}
      onToggle={onToggle}
      menuItems={menuItems}
    />,
  );
  return { onToggle, menuItems };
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

  it("shows the empty message when there are no items", () => {
    renderList([]);
    expect(screen.queryAllByRole("listitem")).toHaveLength(0);
    expect(screen.getByText("No reclaimable items in this category.")).toBeInTheDocument();
  });
});
