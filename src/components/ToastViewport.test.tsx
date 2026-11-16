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
  it("announces a danger toast assertively", () => {
    useAppStore.setState({
      toasts: [{ id: 1, title: "Cleanup failed", tone: "danger" }],
    });
    render(<ToastViewport />);

    expect(screen.getByRole("region")).toHaveAttribute(
      "aria-live",
      "assertive",
    );
    expect(screen.getByRole("alert")).toHaveTextContent("Cleanup failed");
  });

  it("pauses its dismissal while the pointer is over it", () => {
    useAppStore.getState().toast({ title: "Saved", tone: "success" });
    render(<ToastViewport />);
    const toast = screen.getByText("Saved").closest(".toast") as HTMLElement;

    act(() => {
      toast.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
    });
    act(() => vi.advanceTimersByTime(10_000));
    expect(useAppStore.getState().toasts).toHaveLength(1);

    act(() => {
      toast.dispatchEvent(new MouseEvent("mouseout", { bubbles: true }));
    });
    act(() => vi.advanceTimersByTime(5000));
    expect(useAppStore.getState().toasts).toHaveLength(0);
  });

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
