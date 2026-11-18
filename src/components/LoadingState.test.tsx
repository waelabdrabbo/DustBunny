import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import LoadingState from "./LoadingState";

describe("LoadingState", () => {
  it("announces the wait and keeps the placeholders out of the reading order", () => {
    const { container } = render(
      <LoadingState label="Loading scans" rows={3} />,
    );

    expect(screen.getByRole("status")).toHaveTextContent("Loading scans");

    const bars = [...container.querySelectorAll(".skeleton")];
    expect(bars).toHaveLength(9);
    for (const bar of bars) {
      expect(bar).toHaveAttribute("aria-hidden", "true");
    }
  });

  it("stands in for a form's fields when the pane is a form", () => {
    const { container } = render(
      <LoadingState shape="form" rows={2} label="Loading settings" />,
    );

    expect(container.querySelectorAll(".skeleton-field")).toHaveLength(2);
    expect(container.querySelectorAll(".skeleton-row")).toHaveLength(0);
  });

  it("keeps the rows compact in a tight list", () => {
    const { container } = render(
      <LoadingState density="compact" rows={2} label="Loading folders" />,
    );

    expect(container.querySelector(".skeleton-block")).toHaveClass(
      "is-compact",
    );
  });
});
