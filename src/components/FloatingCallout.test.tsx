import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import type { FeedbackItem } from "@/lib/feedback";
import {
  installInteractionOrigin,
  interactionOrigin,
  resetInteractionOrigin,
} from "@/lib/interactionOrigin";
import FloatingCallout from "./FloatingCallout";

const saved = (over: Partial<FeedbackItem> = {}): FeedbackItem => ({
  id: 1,
  tone: "success",
  message: "Saved",
  ...over,
});

function callout() {
  return document.querySelector<HTMLElement>(".floating-callout");
}

afterEach(() => {
  vi.useRealTimers();
  resetInteractionOrigin();
});

describe("FloatingCallout", () => {
  it("renders a bottom-center global notification pill in document.body", () => {
    render(
      <FloatingCallout
        feedback={saved({ title: "Chart image saved", message: "295 KB" })}
      />,
    );
    const node = callout();
    expect(node).not.toBeNull();
    expect(node).toHaveAttribute("role", "status");
    expect(node).toHaveAttribute("data-state", "open");
    expect(node?.parentElement).toHaveClass("toast-viewport");
    expect(node?.parentElement?.parentElement).toBe(document.body);
    expect(node).toHaveTextContent("Chart image saved");
    expect(node).toHaveTextContent("295 KB");
  });

  it("plays its slide-down exit state on the same node without flashing before unmounting", () => {
    vi.useFakeTimers();
    const view = render(<FloatingCallout feedback={saved()} />);
    const openNode = callout();
    expect(openNode).toHaveAttribute("data-state", "open");

    view.rerender(<FloatingCallout feedback={null} />);
    const closingNode = callout();
    expect(closingNode).toBe(openNode);
    expect(closingNode).toHaveClass("is-leaving");
    expect(closingNode).toHaveAttribute("data-state", "closed");

    act(() => vi.advanceTimersByTime(200));
    expect(callout()).toBeNull();
  });

  it("shows only the most recent notification when multiple fire", () => {
    vi.useFakeTimers();
    render(
      <>
        <FloatingCallout feedback={saved({ id: 1, message: "First" })} />
        <FloatingCallout feedback={saved({ id: 2, message: "Second" })} />
      </>,
    );
    act(() => vi.advanceTimersByTime(200));
    const pills = document.querySelectorAll(".floating-callout");
    expect(pills).toHaveLength(1);
    expect(pills[0]).toHaveTextContent("Second");
  });

  it("dismisses on Escape and calls onDismiss", () => {
    const onDismiss = vi.fn();
    render(<FloatingCallout feedback={saved()} onDismiss={onDismiss} />);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onDismiss).toHaveBeenCalledOnce();
  });
});

describe("interactionOrigin", () => {
  it("remembers the pressed control while it stays on screen", () => {
    installInteractionOrigin();
    const view = render(
      <button type="button">
        <span>Export</span>
      </button>,
    );
    fireEvent.pointerDown(screen.getByText("Export"));
    const button = screen.getByRole("button", { name: "Export" });
    expect(interactionOrigin()).toBe(button);

    view.unmount();
    expect(interactionOrigin()).toBeNull();
  });
});
