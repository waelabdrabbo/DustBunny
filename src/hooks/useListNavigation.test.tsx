import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useListNavigation } from "./useListNavigation";

function List({ roving = false }: { roving?: boolean }) {
  const { containerRef, onKeyDown, getItemProps } =
    useListNavigation<HTMLDivElement>({
      itemSelector: ".item",
      roving,
    });
  return (
    <div ref={containerRef} onKeyDown={onKeyDown}>
      {[0, 1, 2].map((index) => (
        <button
          key={index}
          type="button"
          className="item"
          {...getItemProps(index)}
        >
          Item {index}
        </button>
      ))}
    </div>
  );
}

function WindowedList({
  count,
  onActivate,
  renderedCount = 3,
}: {
  count: number;
  onActivate: (index: number) => void;
  renderedCount?: number;
}) {
  const { containerRef, onKeyDown } = useListNavigation<HTMLDivElement>({
    itemSelector: ".item",
    count,
    onActivate,
  });
  return (
    <div ref={containerRef} onKeyDown={onKeyDown}>
      {Array.from({ length: renderedCount }, (_, index) => (
        <button key={index} type="button" className="item" data-index={index}>
          Item {index}
        </button>
      ))}
    </div>
  );
}

function NamedList({ names }: { names: string[] }) {
  const { containerRef, onKeyDown } = useListNavigation<HTMLDivElement>({
    itemSelector: ".item",
    roving: true,
  });
  return (
    <div ref={containerRef} onKeyDown={onKeyDown}>
      {names.map((name) => (
        <button
          key={name}
          type="button"
          className="item"
          data-name={name}
          data-index={names.indexOf(name)}
        >
          {name}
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

  it("activates indices beyond a rendered window", () => {
    const onActivate = vi.fn();
    render(<WindowedList count={100} onActivate={onActivate} />);
    const items = screen.getAllByRole("button");
    items[0]!.focus();
    fireEvent.keyDown(items[0]!, { key: "End" });
    expect(onActivate).toHaveBeenCalledWith(99);
    expect(document.activeElement).toBe(items[0]);
  });

  it("focuses a windowed row once it renders", () => {
    const onActivate = vi.fn();
    const { rerender } = render(
      <WindowedList count={100} onActivate={onActivate} />,
    );
    const items = screen.getAllByRole("button");
    items[0]!.focus();
    fireEvent.keyDown(items[0]!, { key: "End" });
    expect(onActivate).toHaveBeenCalledWith(99);

    rerender(
      <WindowedList count={100} onActivate={onActivate} renderedCount={100} />,
    );
    expect(document.activeElement).toBe(screen.getByText("Item 99"));
  });

  it("pages through rows with PageUp and PageDown", () => {
    const names = Array.from({ length: 40 }, (_, index) => `row-${index}`);
    render(<NamedList names={names} />);
    const items = screen.getAllByRole("button");
    items[0]!.focus();
    fireEvent.keyDown(items[0]!, { key: "PageDown" });
    expect(document.activeElement).toBe(items[10]);
    fireEvent.keyDown(items[10]!, { key: "PageDown" });
    expect(document.activeElement).toBe(items[20]);
    fireEvent.keyDown(items[20]!, { key: "PageUp" });
    expect(document.activeElement).toBe(items[10]);
  });

  it("jumps to the first and last row with the platform modifier", () => {
    const names = ["alpha", "beta", "gamma"];
    render(<NamedList names={names} />);
    const items = screen.getAllByRole("button");
    items[0]!.focus();
    fireEvent.keyDown(items[0]!, { key: "ArrowDown", metaKey: true });
    expect(document.activeElement).toBe(items[2]);
    fireEvent.keyDown(items[2]!, { key: "ArrowUp", metaKey: true });
    expect(document.activeElement).toBe(items[0]);
  });

  it("jumps to a row by its first letters", () => {
    const names = ["Screenshots", "Archive", "note.txt", "settings.json"];
    render(<NamedList names={names} />);
    const items = screen.getAllByRole("button");
    items[0]!.focus();
    fireEvent.keyDown(items[0]!, { key: "s" });
    expect(document.activeElement).toBe(items[3]);
    fireEvent.keyDown(items[3]!, { key: "e" });
    fireEvent.keyDown(document.activeElement!, { key: "t" });
    expect(document.activeElement).toBe(items[3]);
  });

  it("leaves an unmatched letter to the page", () => {
    const names = ["alpha", "beta"];
    render(<NamedList names={names} />);
    const items = screen.getAllByRole("button");
    items[0]!.focus();
    const event = new KeyboardEvent("keydown", {
      key: "z",
      bubbles: true,
      cancelable: true,
    });
    items[0]!.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(false);
    expect(document.activeElement).toBe(items[0]);
  });

  it("uses data-index for the current row", () => {
    const onActivate = vi.fn();
    render(<WindowedList count={50} onActivate={onActivate} />);
    const items = screen.getAllByRole("button");
    items[1]!.focus();
    fireEvent.keyDown(items[1]!, { key: "ArrowDown" });
    expect(onActivate).toHaveBeenCalledWith(2);
    expect(document.activeElement).toBe(items[2]);
  });
});
