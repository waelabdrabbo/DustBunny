import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { HardDrive, RefreshCw } from "lucide-react";
import { describe, expect, it, vi } from "vitest";
import EmptyState from "./EmptyState";

describe("EmptyState", () => {
  it("states the situation and offers one way forward", async () => {
    const onRefresh = vi.fn();
    render(
      <EmptyState
        icon={HardDrive}
        title="No disks found"
        body="DustBunny could not read any mounted volumes."
        action={{ label: "Refresh", icon: RefreshCw, onClick: onRefresh }}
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

  it("keeps the action optional", () => {
    render(<EmptyState title="Nothing here" />);

    expect(screen.queryByRole("button")).not.toBeInTheDocument();
  });
});
