import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import "@/i18n";
import type { DeleteMode } from "@/lib/types";
import {
  DeleteModeField,
  ReviewError,
  ReviewItemsSummary,
  ReviewPath,
  ReviewRow,
} from "./Review";

function Mode() {
  const [mode, setMode] = useState<DeleteMode>("trash");
  return <DeleteModeField value={mode} onChange={setMode} />;
}

describe("Review", () => {
  it("warns only once a permanent delete is chosen", async () => {
    const user = userEvent.setup();
    render(<Mode />);
    const permanent = screen.getByRole("button", {
      name: "Delete permanently",
    });

    expect(document.querySelector(".permanent-warning")).toBeNull();
    await user.click(permanent);
    expect(permanent).toHaveAttribute("aria-pressed", "true");
    expect(document.querySelector(".permanent-warning")).not.toBeNull();
  });

  it("draws a planned path as a focusable left-to-right row", () => {
    render(
      <ReviewRow
        safety="safe"
        path={<ReviewPath path="/tmp/cache/a.bin" />}
        size="4 MB"
      />,
    );

    const path = screen.getByText("/tmp/cache/a.bin");
    expect(path).toHaveAttribute("dir", "ltr");
    expect(path).toHaveAttribute("tabindex", "0");
    expect(screen.getByText("4 MB")).toBeInTheDocument();
  });

  it("omits the focusable tooltip wrapper when tooltip is false", () => {
    render(<ReviewPath path="/tmp/cache/a.bin" tooltip={false} />);

    const path = screen.getByText("/tmp/cache/a.bin");
    expect(path).toHaveAttribute("dir", "ltr");
    expect(path).not.toHaveAttribute("tabindex");
    expect(path).not.toHaveAttribute("data-state");
  });

  it("offers a retry when the plan fails", async () => {
    const user = userEvent.setup();
    const onRetry = vi.fn();
    render(
      <ReviewError message="Could not plan" detail="busy" onRetry={onRetry} />,
    );

    expect(screen.getByRole("alert")).toHaveTextContent("Could not plan");
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(onRetry).toHaveBeenCalledOnce();
  });

  it("summarizes a single item with its name, parent location, and size", () => {
    render(
      <ReviewItemsSummary
        items={[
          {
            path: "/Users/me/Downloads/archive.zip",
            safety: "safe",
            size: "42 MB",
          },
        ]}
        totalBytes={42_000_000}
        mode="trash"
        locale="en"
      />,
    );

    expect(screen.getByText("archive.zip")).toBeInTheDocument();
    expect(screen.getByText("/Users/me/Downloads")).toBeInTheDocument();
    expect(screen.getByText("42 MB")).toBeInTheDocument();
    expect(screen.getByText("Move to Trash")).toBeInTheDocument();
  });

  it("summarizes multiple items with safety status and permanent-delete cue", () => {
    render(
      <ReviewItemsSummary
        items={[
          { path: "/tmp/a", safety: "safe" },
          { path: "/tmp/b", safety: "review" },
        ]}
        totalBytes={75_000_000}
        mode="permanent"
        locale="en"
      />,
    );

    expect(
      screen.getByText(/items/).textContent?.replace(/[\u2066\u2069]/g, ""),
    ).toBe("2 items");
    expect(
      screen.getByText(/to review/).textContent?.replace(/[\u2066\u2069]/g, ""),
    ).toBe("1 item to review");
    expect(screen.getByText("Delete permanently")).toBeInTheDocument();
    expect(
      document.querySelector(".review-summary-icon.is-danger"),
    ).not.toBeNull();
  });
});
