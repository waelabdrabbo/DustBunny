import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import ProgressBar from "./ProgressBar";

describe("ProgressBar", () => {
  it("reports the share done as a percentage", () => {
    render(<ProgressBar value={0.425} label="Comparing files" />);

    const bar = screen.getByRole("progressbar", { name: "Comparing files" });
    expect(bar).toHaveAttribute("aria-valuenow", "43");
  });

  it("clamps values outside the range", () => {
    render(<ProgressBar value={1.7} label="Done" />);

    expect(screen.getByRole("progressbar")).toHaveAttribute(
      "aria-valuenow",
      "100",
    );
  });

  it("reads a value that is not a number as nothing done", () => {
    render(<ProgressBar value={Number.NaN} label="Starting" />);

    expect(screen.getByRole("progressbar")).toHaveAttribute(
      "aria-valuenow",
      "0",
    );
  });
});
