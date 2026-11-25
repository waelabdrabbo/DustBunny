import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import SegmentedControl from "./SegmentedControl";

describe("SegmentedControl", () => {
  it("is a named group whose chosen option is pressed", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <SegmentedControl
        label="Delete mode"
        value="trash"
        onChange={onChange}
        options={[
          { value: "trash", label: "Trash" },
          { value: "permanent", label: "Permanent", tone: "danger" },
        ]}
      />,
    );

    expect(screen.getByRole("group", { name: "Delete mode" })).toBeVisible();
    const trash = screen.getByRole("button", { name: "Trash" });
    const permanent = screen.getByRole("button", { name: "Permanent" });
    expect(trash).toHaveAttribute("aria-pressed", "true");
    expect(permanent).toHaveAttribute("aria-pressed", "false");
    expect(permanent).toHaveAttribute("data-value", "permanent");
    expect(permanent).not.toHaveClass("danger");

    await user.click(permanent);
    expect(onChange).toHaveBeenCalledWith("permanent");
  });

  it("marks a chosen destructive option", () => {
    render(
      <SegmentedControl
        label="Delete mode"
        value="permanent"
        onChange={() => {}}
        options={[{ value: "permanent", label: "Permanent", tone: "danger" }]}
      />,
    );

    expect(screen.getByRole("button", { name: "Permanent" })).toHaveClass(
      "is-active",
      "danger",
    );
  });
});
