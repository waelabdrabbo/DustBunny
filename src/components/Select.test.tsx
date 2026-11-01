import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import Select from "./Select";

// Radix Select measures and captures the pointer; jsdom implements neither.
Element.prototype.hasPointerCapture ??= () => false;
Element.prototype.setPointerCapture ??= () => {};
Element.prototype.releasePointerCapture ??= () => {};
Element.prototype.scrollIntoView ??= () => {};

const options = [
  { value: "allocated", label: "Allocated" },
  { value: "logical", label: "Logical" },
];

describe("Select", () => {
  it("shows the current option under its field label", () => {
    render(
      <Select
        aria-label="Size metric"
        value="allocated"
        onValueChange={() => {}}
        options={options}
      />,
    );

    const trigger = screen.getByRole("combobox", { name: "Size metric" });
    expect(trigger).toHaveTextContent("Allocated");
    expect(trigger).toHaveAttribute("aria-expanded", "false");
  });

  it("reports the picked option and closes the listbox", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    render(
      <Select
        aria-label="Size metric"
        value="allocated"
        onValueChange={onValueChange}
        options={options}
      />,
    );

    await user.click(screen.getByRole("combobox", { name: "Size metric" }));
    expect(screen.getByRole("listbox")).toBeInTheDocument();

    await user.click(screen.getByRole("option", { name: "Logical" }));

    expect(onValueChange).toHaveBeenCalledWith("logical");
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
  });

  it("closes on Escape without a change and returns focus to the trigger", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    render(
      <Select
        aria-label="Size metric"
        value="allocated"
        onValueChange={onValueChange}
        options={options}
      />,
    );

    const trigger = screen.getByRole("combobox", { name: "Size metric" });
    await user.click(trigger);
    await user.keyboard("{Escape}");

    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    expect(onValueChange).not.toHaveBeenCalled();
    expect(trigger).toHaveFocus();
    expect(trigger).toHaveAttribute("aria-expanded", "false");
  });

  it("selects with the keyboard", async () => {
    const user = userEvent.setup();
    const onValueChange = vi.fn();
    render(
      <Select
        aria-label="Size metric"
        value="allocated"
        onValueChange={onValueChange}
        options={options}
      />,
    );

    const trigger = screen.getByRole("combobox", { name: "Size metric" });
    trigger.focus();
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("listbox")).toBeInTheDocument();
    await user.keyboard("{ArrowDown}{Enter}");

    expect(onValueChange).toHaveBeenCalledWith("logical");
  });
});
