import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "./store";

describe("toast lifecycle", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    useAppStore.setState({ toasts: [] });
  });

  afterEach(() => {
    vi.clearAllTimers();
    useAppStore.setState({ toasts: [] });
    vi.useRealTimers();
  });

  it("dismisses itself after five seconds", () => {
    useAppStore.getState().toast({ title: "Saved", tone: "success" });
    expect(useAppStore.getState().toasts).toHaveLength(1);

    vi.advanceTimersByTime(5000);
    expect(useAppStore.getState().toasts).toHaveLength(0);
  });

  it("holds a paused toast open and re-arms it on resume", () => {
    useAppStore.getState().toast({ title: "Saved", tone: "success" });
    const id = useAppStore.getState().toasts[0]!.id;

    useAppStore.getState().pauseToast(id);
    vi.advanceTimersByTime(20_000);
    expect(useAppStore.getState().toasts).toHaveLength(1);

    useAppStore.getState().resumeToast(id);
    vi.advanceTimersByTime(5000);
    expect(useAppStore.getState().toasts).toHaveLength(0);
  });

  it("leaves no timer behind when dismissed early", () => {
    useAppStore.getState().toast({ title: "Saved", tone: "neutral" });
    const id = useAppStore.getState().toasts[0]!.id;

    useAppStore.getState().dismissToast(id);
    expect(useAppStore.getState().toasts).toHaveLength(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("clears the timer of a toast pushed out of the four-slot stack", () => {
    for (let index = 0; index < 5; index += 1) {
      useAppStore
        .getState()
        .toast({ title: `Toast ${index}`, tone: "neutral" });
    }

    expect(useAppStore.getState().toasts).toHaveLength(4);
    expect(vi.getTimerCount()).toBe(4);
  });
});
