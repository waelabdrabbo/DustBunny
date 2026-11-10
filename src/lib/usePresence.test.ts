import { act, renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { usePresence } from "./usePresence";

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("usePresence", () => {
  it("holds a closed surface mounted for its exit animation", () => {
    vi.useFakeTimers();
    const { result, rerender } = renderHook(
      ({ open }) => usePresence(open, 200),
      {
        initialProps: { open: true },
      },
    );

    expect(result.current).toEqual({ present: true, leaving: false });

    rerender({ open: false });
    expect(result.current).toEqual({ present: true, leaving: true });

    act(() => vi.advanceTimersByTime(199));
    expect(result.current.present).toBe(true);

    act(() => vi.advanceTimersByTime(1));
    expect(result.current).toEqual({ present: false, leaving: false });
  });

  it("cancels a pending exit when the surface reopens", () => {
    vi.useFakeTimers();
    const { result, rerender } = renderHook(
      ({ open }) => usePresence(open, 200),
      {
        initialProps: { open: true },
      },
    );

    rerender({ open: false });
    act(() => vi.advanceTimersByTime(100));
    rerender({ open: true });
    act(() => vi.advanceTimersByTime(500));

    expect(result.current).toEqual({ present: true, leaving: false });
  });

  it("unmounts at once when Reduce Motion is on", () => {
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
    const { result, rerender } = renderHook(
      ({ open }) => usePresence(open, 200),
      {
        initialProps: { open: true },
      },
    );

    rerender({ open: false });

    expect(result.current).toEqual({ present: false, leaving: false });
  });
});
