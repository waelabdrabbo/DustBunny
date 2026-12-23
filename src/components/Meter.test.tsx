import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import Meter from "./Meter";

describe("Meter", () => {
  it("reports a level, not task progress", () => {
    render(<Meter value={0.734} label="Memory" valueText="73% used" />);

    const meter = screen.getByRole("meter", { name: "Memory" });
    expect(meter).toHaveAttribute("aria-valuenow", "73");
    expect(meter).toHaveAttribute("aria-valuetext", "73% used");
    expect(screen.queryByRole("progressbar")).toBeNull();
  });

  it("clamps a value outside the range", () => {
    render(<Meter value={3} label="Memory" />);
    expect(screen.getByRole("meter")).toHaveAttribute("aria-valuenow", "100");
  });
});
