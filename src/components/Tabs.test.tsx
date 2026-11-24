import { useState } from "react";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import Tabs, { type TabItem } from "./Tabs";

const ITEMS: TabItem[] = [
  { value: "results", label: "Results" },
  { value: "history", label: "History", badge: 2 },
  { value: "coverage", label: "Coverage", dot: "warning" },
];

function Harness() {
  const [value, setValue] = useState("results");
  return (
    <Tabs
      items={ITEMS}
      value={value}
      onChange={setValue}
      label="Scan results"
      idPrefix="scan-tab"
      controlsId={(item) => `scan-panel-${item}`}
    />
  );
}

describe("Tabs", () => {
  it("renders one tablist with a roving tab stop", () => {
    render(<Harness />);

    expect(
      screen.getByRole("tablist", { name: "Scan results" }),
    ).toBeInTheDocument();
    expect(screen.getAllByRole("tab")).toHaveLength(3);
    expect(screen.getByRole("tab", { name: /Results/ })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    expect(screen.getByRole("tab", { name: /Results/ })).toHaveAttribute(
      "tabindex",
      "0",
    );
    expect(screen.getByRole("tab", { name: /History/ })).toHaveAttribute(
      "tabindex",
      "-1",
    );
    expect(screen.getByRole("tab", { name: /History/ })).toHaveAttribute(
      "aria-controls",
      "scan-panel-history",
    );
    expect(screen.getByText("2")).toHaveClass("tab-badge");
    expect(
      screen.getByRole("tab", { name: /Coverage/ }).querySelector(".tab-dot"),
    ).toHaveClass("is-warning");
  });

  it("selects on click", async () => {
    const user = userEvent.setup();
    render(<Harness />);

    await user.click(screen.getByRole("tab", { name: /Coverage/ }));
    expect(screen.getByRole("tab", { name: /Coverage/ })).toHaveAttribute(
      "aria-selected",
      "true",
    );
  });

  it("moves with arrows, Home and End, and takes focus along", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    const results = screen.getByRole("tab", { name: /Results/ });

    results.focus();
    await user.keyboard("{ArrowRight}");
    expect(screen.getByRole("tab", { name: /History/ })).toHaveFocus();
    expect(screen.getByRole("tab", { name: /History/ })).toHaveAttribute(
      "aria-selected",
      "true",
    );

    await user.keyboard("{End}");
    expect(screen.getByRole("tab", { name: /Coverage/ })).toHaveFocus();

    await user.keyboard("{Home}");
    expect(screen.getByRole("tab", { name: /Results/ })).toHaveFocus();
  });

  it("follows the document direction", async () => {
    const user = userEvent.setup();
    document.documentElement.dir = "rtl";
    try {
      render(<Harness />);
      screen.getByRole("tab", { name: /Results/ }).focus();
      await user.keyboard("{ArrowLeft}");
      expect(screen.getByRole("tab", { name: /History/ })).toHaveFocus();
    } finally {
      document.documentElement.dir = "";
    }
  });
});
