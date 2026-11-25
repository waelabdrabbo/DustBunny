import { render, screen } from "@testing-library/react";
import { ShieldWarningIcon } from "@phosphor-icons/react";
import { describe, expect, it } from "vitest";
import Button from "./Button";
import Notice from "./Notice";

describe("Notice", () => {
  it("names a banner by its title and renders its actions", () => {
    render(
      <Notice
        variant="banner"
        tone="warning"
        icon={ShieldWarningIcon}
        title="Full Disk Access needed"
        actions={<Button>Open System Settings</Button>}
      >
        Some folders cannot be read yet.
      </Notice>,
    );

    const banner = document.querySelector(".notice");
    expect(banner).toHaveClass("notice-banner", "is-warning");
    expect(banner).toHaveAttribute("aria-labelledby");
    expect(
      screen.getByRole("heading", { name: "Full Disk Access needed" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Open System Settings" }),
    ).toBeInTheDocument();
  });

  it("keeps a quiet note as one line without a box", () => {
    render(
      <Notice variant="note" className="coverage-remote-note">
        Remote coverage is read-only.
      </Notice>,
    );

    const note = document.querySelector(".notice");
    expect(note).toHaveClass("notice-note");
    expect(note).toHaveClass("coverage-remote-note");
    expect(note).not.toHaveAttribute("aria-labelledby");
    expect(screen.getByText("Remote coverage is read-only.")).toHaveClass(
      "notice-body",
    );
  });

  it("supports a positive inline notice", () => {
    render(
      <Notice tone="positive" icon={ShieldWarningIcon}>
        Full Disk Access is on.
      </Notice>,
    );

    expect(document.querySelector(".notice")).toHaveClass(
      "notice-inline",
      "is-positive",
    );
    expect(screen.getByText("Full Disk Access is on.")).toBeInTheDocument();
  });
});
