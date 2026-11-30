import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import "@/i18n";
import InlineFeedback from "./InlineFeedback";
import type { FeedbackItem } from "@/lib/feedback";

const item = (over: Partial<FeedbackItem>): FeedbackItem => ({
  id: 1,
  tone: "success",
  message: "Saved",
  ...over,
});

describe("InlineFeedback", () => {
  it("renders nothing without feedback", () => {
    const { container } = render(<InlineFeedback feedback={null} />);
    expect(container).toBeEmptyDOMElement();
  });

  it("announces an error assertively with its title and action", async () => {
    const onClick = vi.fn();
    const user = userEvent.setup();
    render(
      <InlineFeedback
        variant="dialog"
        feedback={item({
          tone: "error",
          title: "Could not save",
          message: "Permission denied",
          action: { label: "Try again", onClick },
        })}
        onDismiss={() => {}}
      />,
    );

    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent("Could not save");
    expect(alert).toHaveTextContent("Permission denied");
    expect(alert).toHaveClass("inline-feedback-dialog", "is-error");

    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(onClick).toHaveBeenCalledOnce();
  });

  it("announces a success politely and offers no dismiss by default", () => {
    render(<InlineFeedback feedback={item({ message: "Exported" })} />);
    expect(screen.getByRole("status")).toHaveTextContent("Exported");
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("dismisses when the surface passes a handler", async () => {
    const onDismiss = vi.fn();
    const user = userEvent.setup();
    render(
      <InlineFeedback
        feedback={item({ tone: "error", message: "Failed" })}
        onDismiss={onDismiss}
      />,
    );

    await user.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(onDismiss).toHaveBeenCalledOnce();
  });
});
