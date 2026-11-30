import { act, render } from "@testing-library/react";
import { SUCCESS_MAX_MS } from "./feedbackTimer";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useEffect } from "react";
import { useRowFeedback, type RowFeedbackApi } from "./useRowFeedback";

let api: RowFeedbackApi<number>;

function Probe() {
  const value = useRowFeedback<number>();
  useEffect(() => {
    api = value;
  });
  return null;
}

beforeEach(() => {
  vi.useFakeTimers();
  render(<Probe />);
});

afterEach(() => {
  vi.useRealTimers();
});

describe("useRowFeedback", () => {
  it("keeps a row error until it is cleared", () => {
    act(() =>
      api.report(7, { tone: "error", message: "Could not open report.pdf" }),
    );
    act(() => vi.advanceTimersByTime(10_000));
    expect(api.items.get(7)?.message).toBe("Could not open report.pdf");

    act(() => api.clear(7));
    expect(api.items.has(7)).toBe(false);
  });

  it("clears a row's success on its own", () => {
    act(() => api.report(7, { tone: "success", message: "480 MB reclaimed" }));
    act(() => vi.advanceTimersByTime(SUCCESS_MAX_MS));
    expect(api.items.has(7)).toBe(false);
  });

  it("gives a success with an action the longest time, then clears it", () => {
    act(() =>
      api.report(7, {
        tone: "success",
        message: "Archived",
        action: { label: "Reveal", onClick: () => {} },
      }),
    );
    act(() => vi.advanceTimersByTime(SUCCESS_MAX_MS - 100));
    expect(api.items.has(7)).toBe(true);
    act(() => vi.advanceTimersByTime(200));
    expect(api.items.has(7)).toBe(false);
  });

  it("reports rows independently and drops the ones a refresh removes", () => {
    act(() => api.report(1, { tone: "error", message: "A failed" }));
    act(() => api.report(2, { tone: "error", message: "B failed" }));
    expect(api.items.size).toBe(2);

    act(() => api.retain([2]));
    expect(api.items.has(1)).toBe(false);
    expect(api.items.get(2)?.message).toBe("B failed");
  });

  it("clears every row at once", () => {
    act(() => api.report(1, { tone: "error", message: "A failed" }));
    act(() => api.report(2, { tone: "error", message: "B failed" }));
    act(() => api.clearAll());
    expect(api.items.size).toBe(0);
  });
});
