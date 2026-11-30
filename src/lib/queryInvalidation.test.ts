import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { QueryClient } from "@tanstack/react-query";
import {
  discardInvalidations,
  flushInvalidations,
  invalidateSoon,
  invalidateSoonMany,
} from "./queryInvalidation";

function fakeClient() {
  const invalidateQueries = vi.fn(
    (_filters: { queryKey: unknown }, _options?: { cancelRefetch: boolean }) =>
      Promise.resolve(),
  );
  return {
    client: { invalidateQueries } as unknown as QueryClient,
    invalidateQueries,
  };
}

describe("invalidateSoon", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("invalidates the first call immediately", () => {
    const { client, invalidateQueries } = fakeClient();
    invalidateSoon(client, ["layout", "scan"]);
    expect(invalidateQueries).toHaveBeenCalledTimes(1);
    expect(invalidateQueries).toHaveBeenCalledWith({
      queryKey: ["layout", "scan"],
    });
  });

  it("coalesces a burst into one trailing pass per key", () => {
    const { client, invalidateQueries } = fakeClient();
    invalidateSoon(client, ["layout", "scan"]);
    invalidateSoon(client, ["children", "scan"]);
    invalidateSoon(client, ["coverage", "scan"]);
    invalidateSoon(client, ["layout", "scan"]);
    expect(invalidateQueries).toHaveBeenCalledTimes(1);

    vi.advanceTimersByTime(400);
    expect(invalidateQueries).toHaveBeenCalledTimes(4);
    expect(
      invalidateQueries.mock.calls.map((call) => call[0].queryKey),
    ).toEqual([
      ["layout", "scan"],
      ["children", "scan"],
      ["coverage", "scan"],
      ["layout", "scan"],
    ]);
  });

  it("keeps a trailing pass under a steady stream of events", () => {
    const { client, invalidateQueries } = fakeClient();
    for (let tick = 0; tick < 10; tick += 1) {
      invalidateSoon(client, ["layout", "scan"]);
      vi.advanceTimersByTime(100);
    }
    expect(invalidateQueries.mock.calls.length).toBeGreaterThanOrEqual(2);
    expect(invalidateQueries.mock.calls.length).toBeLessThanOrEqual(4);
  });

  it("separates different scans", () => {
    const { client, invalidateQueries } = fakeClient();
    invalidateSoon(client, ["layout", "one"]);
    invalidateSoon(client, ["layout", "two"]);
    vi.advanceTimersByTime(400);
    expect(
      invalidateQueries.mock.calls.map((call) => call[0].queryKey),
    ).toEqual([
      ["layout", "one"],
      ["layout", "two"],
    ]);
  });

  it("flushes a pending pass immediately", () => {
    const { client, invalidateQueries } = fakeClient();
    invalidateSoon(client, ["layout", "scan"]);
    invalidateSoon(client, ["children", "scan"]);
    flushInvalidations(client);
    expect(invalidateQueries).toHaveBeenCalledTimes(2);
    vi.advanceTimersByTime(400);
    expect(invalidateQueries).toHaveBeenCalledTimes(2);
  });

  it("drops a pending pass on teardown", () => {
    const { client, invalidateQueries } = fakeClient();
    invalidateSoon(client, ["layout", "scan"]);
    invalidateSoon(client, ["children", "scan"]);
    discardInvalidations(client);
    vi.advanceTimersByTime(400);
    expect(invalidateQueries).toHaveBeenCalledTimes(1);
  });
});

describe("invalidateSoonMany", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("lets a running fetch finish for progress ticks only", () => {
    const { client, invalidateQueries } = fakeClient();
    invalidateSoonMany(client, [["layout", "tick"]], { keepRunning: true });
    expect(invalidateQueries).toHaveBeenLastCalledWith(
      { queryKey: ["layout", "tick"] },
      { cancelRefetch: false },
    );

    invalidateSoonMany(client, [["layout", "mixed"]], { keepRunning: true });
    invalidateSoonMany(client, [["layout", "mixed"]]);
    vi.advanceTimersByTime(400);
    expect(invalidateQueries).toHaveBeenLastCalledWith({
      queryKey: ["layout", "mixed"],
    });
  });
});
