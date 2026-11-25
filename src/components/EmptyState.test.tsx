import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ArrowsClockwiseIcon, HardDriveIcon } from "@phosphor-icons/react";
import { describe, expect, it, vi } from "vitest";
import EmptyState from "./EmptyState";

describe("EmptyState", () => {
  it("states the situation and offers one way forward", async () => {
    const onRefresh = vi.fn();
    render(
      <EmptyState
        icon={HardDriveIcon}
        title="No disks found"
        body="DustBunny could not read any mounted volumes."
        action={{
          label: "Refresh",
          icon: ArrowsClockwiseIcon,
          onClick: onRefresh,
        }}
      />,
    );

    expect(
      screen.getByRole("heading", { name: "No disks found" }),
    ).toBeInTheDocument();
    expect(
      screen.getByText("DustBunny could not read any mounted volumes."),
    ).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Refresh" }));
    expect(onRefresh).toHaveBeenCalledTimes(1);
  });

  it("takes the page heading level and a primary action when it is a page state", () => {
    render(
      <EmptyState
        size="large"
        level={2}
        title="No saved scans yet."
        action={{ label: "Choose a folder", primary: true, onClick: () => {} }}
      />,
    );

    expect(
      screen.getByRole("heading", { level: 2, name: "No saved scans yet." }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Choose a folder" })).toHaveClass(
      "primary",
    );
  });

  it("keeps the action optional", () => {
    render(<EmptyState title="Nothing here" />);

    expect(screen.queryByRole("button")).not.toBeInTheDocument();
  });

  it("announces a busy phase and stands in as a card", () => {
    render(<EmptyState busy surface="card" size="large" title="Analyzing" />);

    const status = screen.getByRole("status");
    expect(status).toHaveClass("is-card", "is-large");
    expect(
      screen.getByRole("heading", { level: 2, name: "Analyzing" }),
    ).toBeInTheDocument();
  });
});
