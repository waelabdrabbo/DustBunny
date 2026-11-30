import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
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

  it("moves a banner's detail into a tooltip on its title", async () => {
    const user = userEvent.setup();
    render(
      <Notice
        variant="banner"
        tone="warning"
        icon={ShieldWarningIcon}
        title="Full Disk Access needed"
        hint="Some folders cannot be read yet."
      />,
    );

    expect(document.querySelector(".notice-body")).toBeNull();
    expect(
      screen.queryByText("Some folders cannot be read yet."),
    ).not.toBeInTheDocument();

    await user.tab();
    const title = screen.getByRole("heading", {
      name: "Full Disk Access needed",
    });
    expect(title).toHaveFocus();
    expect(await screen.findByRole("tooltip")).toHaveTextContent(
      "Some folders cannot be read yet.",
    );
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

  it("carries a failed action's error as a danger notice", () => {
    render(
      <Notice variant="inline" tone="danger" role="alert">
        Could not read /Users/me/Library.
      </Notice>,
    );

    const notice = screen.getByRole("alert");
    expect(notice).toHaveClass("notice-inline", "is-danger");
    expect(notice).toHaveTextContent("Could not read /Users/me/Library.");
  });
});
