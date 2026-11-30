import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import "@/i18n";
import RowFeedback from "./RowFeedback";
import type { FeedbackItem } from "@/lib/feedback";

const item = (over: Partial<FeedbackItem>): FeedbackItem => ({
  id: 1,
  tone: "success",
  message: "Path copied",
  ...over,
});

describe("RowFeedback", () => {
  it("renders nothing without feedback", () => {
    const { container } = render(<RowFeedback feedback={null} />);
    expect(container).toBeEmptyDOMElement();
  });

  it("draws an error as the row's alert line", () => {
    render(
      <RowFeedback
        feedback={item({
          tone: "error",
          title: "Could not reveal",
          message: "/Users/me/report.pdf",
        })}
      />,
    );

    const alert = screen.getByRole("alert");
    expect(alert).toHaveClass("row-feedback", "is-error");
    expect(alert).toHaveTextContent("Could not reveal");
    expect(alert).toHaveTextContent("/Users/me/report.pdf");
  });

  it("floats a success as a polite status with its action", () => {
    const onClick = vi.fn();
    render(
      <RowFeedback
        feedback={item({
          message: "480 MB reclaimed",
          action: { label: "Reveal", onClick },
        })}
      />,
    );

    const status = screen.getByRole("status");
    expect(status).toHaveClass("floating-callout");
    fireEvent.click(
      screen.getByRole("button", { name: "Reveal", hidden: true }),
    );
    expect(onClick).toHaveBeenCalledOnce();
  });

  it("dismisses through its own control", async () => {
    const onDismiss = vi.fn();
    const user = userEvent.setup();
    render(
      <RowFeedback
        feedback={item({ tone: "error", message: "Failed" })}
        onDismiss={onDismiss}
      />,
    );

    await user.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(onDismiss).toHaveBeenCalledOnce();
  });
});
