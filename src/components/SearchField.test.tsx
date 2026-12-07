import { useRef, useState } from "react";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import SearchField from "./SearchField";

function Harness({ variant }: { variant?: "field" | "bar" }) {
  const [value, setValue] = useState("");
  return (
    <SearchField
      variant={variant}
      value={value}
      onChange={setValue}
      placeholder="Search files…"
      label="Search files"
      clearLabel="Clear"
    />
  );
}

describe("SearchField", () => {
  it("renders one named text input with the shared box", () => {
    const { container } = render(<Harness />);
    const input = screen.getByRole("textbox", { name: "Search files" });

    expect(input).toHaveAttribute("placeholder", "Search files…");
    expect(input).toHaveAttribute("autocomplete", "off");
    expect(input).toHaveAttribute("spellcheck", "false");
    expect(container.querySelector(".search-field")).not.toBeNull();
  });

  it("shows the clear control only while there is a value", async () => {
    const user = userEvent.setup();
    render(<Harness />);

    expect(
      screen.queryByRole("button", { name: "Clear" }),
    ).not.toBeInTheDocument();

    await user.type(
      screen.getByRole("textbox", { name: "Search files" }),
      "pdf",
    );
    await user.click(screen.getByRole("button", { name: "Clear" }));

    const input = screen.getByRole("textbox", { name: "Search files" });
    expect(input).toHaveValue("");
    expect(input).toHaveFocus();
    expect(
      screen.queryByRole("button", { name: "Clear" }),
    ).not.toBeInTheDocument();
  });

  it("keeps surface controls outside the input but in the same box", () => {
    render(
      <SearchField
        variant="bar"
        value="pdf"
        onChange={() => {}}
        placeholder="Search"
        label="Search"
        clearLabel="Clear"
        trailing={<button type="button">Close</button>}
      />,
    );

    const box = screen.getByRole("textbox", { name: "Search" }).parentElement;
    expect(box).toHaveClass("search-field", "is-bar");
    const trailingButton = screen.getByRole("button", { name: "Close" });
    const clearButton = screen.getByRole("button", { name: "Clear" });
    expect(trailingButton).toHaveAttribute("type", "button");
    expect(
      trailingButton.compareDocumentPosition(clearButton) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it("hands the caller the same input ref it focuses", () => {
    function RefHarness() {
      const ref = useRef<HTMLInputElement>(null);
      return (
        <>
          <SearchField
            value=""
            onChange={() => {}}
            placeholder="Search"
            label="Search"
            clearLabel="Clear"
            inputRef={ref}
          />
          <button type="button" onClick={() => ref.current?.focus()}>
            Focus search
          </button>
        </>
      );
    }
    render(<RefHarness />);

    screen.getByRole("button", { name: "Focus search" }).click();
    expect(screen.getByRole("textbox", { name: "Search" })).toHaveFocus();
  });

  it("focuses the input from the mark and the box padding", () => {
    const { container } = render(<Harness />);
    const input = screen.getByRole("textbox", { name: "Search files" });
    const mark = container.querySelector(".search-field-icon") as SVGElement;
    const box = container.querySelector(".search-field") as HTMLElement;

    mark.dispatchEvent(
      new MouseEvent("mousedown", { bubbles: true, cancelable: true }),
    );
    expect(input).toHaveFocus();

    input.blur();
    box.dispatchEvent(
      new MouseEvent("mousedown", { bubbles: true, cancelable: true }),
    );
    expect(input).toHaveFocus();
  });

  it("leaves the clear button's own mousedown alone", () => {
    const { container } = render(
      <SearchField
        value="pdf"
        onChange={() => {}}
        placeholder="Search"
        label="Search files"
        clearLabel="Clear"
      />,
    );
    const clear = screen.getByRole("button", { name: "Clear" });
    const notPrevented = clear.dispatchEvent(
      new MouseEvent("mousedown", { bubbles: true, cancelable: true }),
    );

    expect(notPrevented).toBe(true);
    expect(container.querySelector(".search-field")).not.toBeNull();
  });

  it("keeps a caller-supplied onChange contract", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <SearchField
        value=""
        onChange={onChange}
        placeholder="Search"
        label="Search"
        clearLabel="Clear"
      />,
    );

    await user.type(screen.getByRole("textbox", { name: "Search" }), "a");
    expect(onChange).toHaveBeenCalledWith("a");
  });
});
