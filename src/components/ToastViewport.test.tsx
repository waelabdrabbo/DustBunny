import { act, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/lib/store";
import ToastViewport from "./ToastViewport";

beforeEach(() => {
  vi.useFakeTimers();
  useAppStore.setState({ toasts: [] });
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("ToastViewport", () => {
  it("holds a dismissed toast until its exit animation finishes", () => {
    useAppStore.setState({
      toasts: [{ id: 1, title: "Scan saved", tone: "success" }],
    });
    render(<ToastViewport />);

    expect(screen.getByText("Scan saved")).toBeInTheDocument();

    act(() => useAppStore.getState().dismissToast(1));

    const leaving = document.querySelector(".toast-slot");
    expect(leaving).toHaveClass("is-leaving");
    expect(leaving).toHaveAttribute("aria-hidden", "true");

    act(() => vi.advanceTimersByTime(220));

    expect(document.querySelector(".toast-slot")).toBeNull();
  });

  it("drops a toast at once when Reduce Motion is on", () => {
    vi.stubGlobal(
      "matchMedia",
      vi.fn(
        (query: string) =>
          ({
            matches: query.includes("prefers-reduced-motion"),
            media: query,
            addEventListener: () => {},
            removeEventListener: () => {},
          }) as unknown as MediaQueryList,
      ),
    );
    useAppStore.setState({
      toasts: [{ id: 1, title: "Scan saved", tone: "success" }],
    });
    render(<ToastViewport />);

    act(() => useAppStore.getState().dismissToast(1));

    expect(document.querySelector(".toast-slot")).toBeNull();
  });
});
