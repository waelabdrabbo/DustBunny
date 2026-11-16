import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import RetryAction from "./RetryAction";

describe("RetryAction", () => {
  it("stays quiet inside a pane", () => {
    render(<RetryAction label="Try again" onClick={() => {}} />);

    const button = screen.getByRole("button", { name: "Try again" });
    expect(button).toHaveClass("button", "subtle", "small");
  });

  it("takes the primary rank for page-level recovery", () => {
    render(<RetryAction label="Try again" primary onClick={() => {}} />);

    expect(screen.getByRole("button", { name: "Try again" })).toHaveClass(
      "button",
      "primary",
    );
  });

  it("runs the retry and respects disabled", async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    const { rerender } = render(
      <RetryAction label="Try again" onClick={onClick} />,
    );

    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(onClick).toHaveBeenCalledTimes(1);

    rerender(<RetryAction label="Try again" onClick={onClick} disabled />);
    expect(screen.getByRole("button", { name: "Try again" })).toBeDisabled();
  });
});
