import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import Button from "./Button";
import SelectionBar from "./SelectionBar";

describe("SelectionBar", () => {
  it("shows a live count, figure and actions", () => {
    render(
      <SelectionBar label="3 selected" value="1.2 GB">
        <Button>Review cleanup</Button>
      </SelectionBar>,
    );

    expect(screen.getByText("3 selected")).toHaveAttribute(
      "aria-live",
      "polite",
    );
    expect(screen.getByText("1.2 GB").tagName).toBe("STRONG");
    expect(
      screen.getByRole("button", { name: "Review cleanup" }),
    ).toBeInTheDocument();
    expect(document.querySelector(".selection-bar")).not.toHaveClass(
      "is-sticky",
    );
  });

  it("carries the sticky modifier and a hint", () => {
    render(
      <SelectionBar
        sticky
        label="2 pending changes"
        hint="Select at least one item to review."
      >
        <Button>Review changes</Button>
      </SelectionBar>,
    );

    expect(document.querySelector(".selection-bar")).toHaveClass("is-sticky");
    expect(screen.getByText("Select at least one item to review.")).toHaveClass(
      "selection-bar-hint",
    );
  });
});
