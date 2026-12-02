import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import Chip, { ChipButton } from "./Chip";
import Kbd from "./Kbd";
import RowMark from "./RowMark";
import { SettingsGroup, SettingsRow } from "./Settings";
import SizeFigure from "./SizeFigure";
import Toolbar, { ToolbarSkeleton } from "./Toolbar";

describe("row parts", () => {
  it("closes a row with its figure over an optional caption", () => {
    const { rerender } = render(<SizeFigure value="4 GB" caption="12%" />);
    expect(screen.getByText("4 GB").tagName).toBe("STRONG");
    expect(screen.getByText("12%").tagName).toBe("SMALL");

    rerender(<SizeFigure value="4 GB" size="md" />);
    expect(screen.getByText("4 GB").parentElement).toHaveClass("is-md");
    expect(document.querySelector(".size-figure small")).toBeNull();
  });

  it("keeps a row's mark out of the accessible name", () => {
    render(
      <RowMark tile>
        <svg />
      </RowMark>,
    );

    const mark = document.querySelector(".row-mark");
    expect(mark).toHaveAttribute("aria-hidden", "true");
    expect(mark).toHaveClass("is-tile");
  });

  it("draws keys as keyboard elements", () => {
    render(<Kbd>esc</Kbd>);
    expect(screen.getByText("esc").tagName).toBe("KBD");
  });

  it("runs a chip's action and leaves a plain chip inert", async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    render(
      <>
        <Chip>Home folder</Chip>
        <ChipButton onClick={onClick}>Large files</ChipButton>
      </>,
    );

    await user.click(screen.getByRole("button", { name: "Large files" }));
    expect(onClick).toHaveBeenCalledOnce();
    expect(screen.getByRole("button", { name: "Large files" })).toHaveAttribute(
      "type",
      "button",
    );
    expect(screen.getByText("Home folder").tagName).toBe("SPAN");
  });

  it("bands a list toolbar unless it sits inline", () => {
    const { rerender } = render(<Toolbar>tools</Toolbar>);
    expect(screen.getByText("tools")).toHaveClass("toolbar", "is-band");
    rerender(<Toolbar variant="inline">tools</Toolbar>);
    expect(screen.getByText("tools")).not.toHaveClass("is-band");
  });

  it("draws a hidden skeleton toolbar matching the banded toolbar geometry", () => {
    const { container } = render(
      <ToolbarSkeleton
        start={[{ flex: true, height: 32 }]}
        end={[
          { width: 120, height: 28 },
          { width: 28, height: 28, round: true },
        ]}
      />,
    );
    const bar = container.querySelector(".toolbar-skeleton")!;
    expect(bar).toHaveClass("toolbar", "is-band");
    expect(bar).toHaveAttribute("aria-hidden", "true");
    expect(bar.querySelectorAll(".skeleton")).toHaveLength(3);
    expect(bar.querySelector(".toolbar-skeleton-search")).not.toBeNull();
    expect(bar.querySelector(".toolbar-skeleton-icon")).not.toBeNull();
  });

  it("titles a settings card and names each preference", () => {
    render(
      <SettingsGroup title="Cleanup" id="cleanup">
        <SettingsRow title="Delete mode" hint="Trash keeps a copy">
          <button type="button">Trash</button>
        </SettingsRow>
      </SettingsGroup>,
    );

    expect(
      screen.getByRole("heading", { level: 4, name: "Cleanup" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Delete mode")).toHaveClass("settings-row-title");
    expect(screen.getByText("Trash keeps a copy")).toHaveClass("field-hint");
    expect(document.getElementById("cleanup")).toHaveClass("settings-section");
  });
});
