import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import RowMenu from "./RowMenu";

describe("RowMenu", () => {
  it("is a named button that opens the row's entries", async () => {
    const remove = vi.fn();
    render(
      <RowMenu
        label="Scan actions"
        items={[
          { label: "Pin", onSelect: vi.fn() },
          { separator: true },
          { label: "Delete scan", danger: true, onSelect: remove },
        ]}
      />,
    );

    const trigger = screen.getByRole("button", { name: "Scan actions" });
    fireEvent.pointerDown(trigger, { button: 0 });
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Delete scan" }),
    );

    expect(remove).toHaveBeenCalledTimes(1);
  });
});
