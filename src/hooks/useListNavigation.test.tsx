import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { useListNavigation } from "./useListNavigation";

function List({ roving = false }: { roving?: boolean }) {
  const { containerRef, onKeyDown, getItemProps } = useListNavigation<HTMLDivElement>({
    itemSelector: ".item",
    roving,
  });
  return (
    <div ref={containerRef} onKeyDown={onKeyDown}>
      {[0, 1, 2].map((index) => (
        <button key={index} type="button" className="item" {...getItemProps(index)}>
          Item {index}
        </button>
      ))}
    </div>
  );
}

describe("useListNavigation", () => {
  it("moves focus with ArrowDown/ArrowUp and Home/End", () => {
    render(<List />);
    const items = screen.getAllByRole("button");
    items[0]!.focus();
    fireEvent.keyDown(items[0]!, { key: "ArrowDown" });
    expect(document.activeElement).toBe(items[1]);
    fireEvent.keyDown(items[1]!, { key: "End" });
    expect(document.activeElement).toBe(items[2]);
    fireEvent.keyDown(items[2]!, { key: "ArrowUp" });
    expect(document.activeElement).toBe(items[1]);
    fireEvent.keyDown(items[1]!, { key: "Home" });
    expect(document.activeElement).toBe(items[0]);
  });

  it("keeps only the active row in the tab order when roving", () => {
    render(<List roving />);
    const items = screen.getAllByRole("button");
    expect(items[0]).toHaveAttribute("tabindex", "0");
    expect(items[1]).toHaveAttribute("tabindex", "-1");
    fireEvent.keyDown(items[0]!, { key: "ArrowDown" });
    expect(items[0]).toHaveAttribute("tabindex", "-1");
    expect(items[1]).toHaveAttribute("tabindex", "0");
    expect(document.activeElement).toBe(items[1]);
  });
});
