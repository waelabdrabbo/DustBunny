import { act, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { XIcon } from "@phosphor-icons/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { BUSY_MIN_VISIBLE_MS, BUSY_SHOW_DELAY_MS } from "@/lib/useDelayedBusy";
import Button from "./Button";
import IconButton from "./IconButton";
import TextButton from "./TextButton";

afterEach(() => {
  vi.useRealTimers();
});

describe("Button", () => {
  it("keeps the shared skin and variant classes", () => {
    render(
      <>
        <Button variant="primary">Save</Button>
        <Button variant="ghost" size="sm">
          Cancel
        </Button>
      </>,
    );

    expect(screen.getByRole("button", { name: "Save" })).toHaveClass(
      "button",
      "primary",
    );
    expect(screen.getByRole("button", { name: "Cancel" })).toHaveClass(
      "button",
      "ghost",
      "small",
    );
  });

  it("blocks a pending action at once without flashing a spinner", () => {
    vi.useFakeTimers();
    const onClick = vi.fn();
    const view = render(
      <Button loading onClick={onClick}>
        Save
      </Button>,
    );

    const button = screen.getByRole("button", { name: "Save" });
    expect(button).toHaveAttribute("aria-busy", "true");
    expect(button).toHaveAttribute("aria-disabled", "true");
    expect(button).not.toBeDisabled();
    expect(button.querySelector(".spin")).toBeNull();
    fireEvent.click(button);
    expect(onClick).not.toHaveBeenCalled();

    act(() => vi.advanceTimersByTime(BUSY_SHOW_DELAY_MS - 50));
    view.rerender(<Button onClick={onClick}>Save</Button>);
    act(() => vi.advanceTimersByTime(BUSY_MIN_VISIBLE_MS));
    expect(button.querySelector(".spin")).toBeNull();
    expect(button).not.toBeDisabled();
  });

  it("shows the spinner for a wait long enough to notice, without blinking", () => {
    vi.useFakeTimers();
    const view = render(<Button loading>Save</Button>);
    const button = screen.getByRole("button", { name: "Save" });

    act(() => vi.advanceTimersByTime(BUSY_SHOW_DELAY_MS));
    expect(button).toBeDisabled();
    expect(button.querySelector(".spin")).not.toBeNull();

    view.rerender(<Button>Save</Button>);
    act(() => vi.advanceTimersByTime(BUSY_MIN_VISIBLE_MS - 100));
    expect(button.querySelector(".spin")).not.toBeNull();
    act(() => vi.advanceTimersByTime(100));
    expect(button.querySelector(".spin")).toBeNull();
    expect(button).not.toBeDisabled();
  });

  it("keeps the words the action is known by", () => {
    render(<Button>Save</Button>);

    expect(screen.getByRole("button", { name: "Save" })).not.toHaveAttribute(
      "aria-busy",
    );
  });
});

describe("IconButton", () => {
  it("sizes the glyph from the control, not the call site", () => {
    render(
      <>
        <IconButton label="Close">
          <XIcon size={22} />
        </IconButton>
        <IconButton label="Dismiss" size="sm">
          <XIcon size={22} />
        </IconButton>
      </>,
    );

    const glyph = (name: string) =>
      screen.getByRole("button", { name }).querySelector("svg");
    expect(glyph("Close")).toHaveAttribute("width", "16");
    expect(glyph("Dismiss")).toHaveAttribute("width", "14");
  });

  it("names an icon-only control", async () => {
    const onClick = vi.fn();
    render(
      <IconButton label="Close" size="sm" tone="danger" onClick={onClick}>
        <XIcon size={14} />
      </IconButton>,
    );

    const button = screen.getByRole("button", { name: "Close" });
    expect(button).toHaveClass("icon-button", "tiny", "danger");
    await userEvent.click(button);
    expect(onClick).toHaveBeenCalledTimes(1);
  });
});

describe("TextButton", () => {
  it("stays a quiet inline action", () => {
    render(<TextButton>View history</TextButton>);

    expect(screen.getByRole("button", { name: "View history" })).toHaveClass(
      "text-button",
    );
  });
});
