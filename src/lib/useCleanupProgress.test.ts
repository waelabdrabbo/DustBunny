import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

type ProgressEvent = {
  token: string;
  done: number;
  total: number;
  unit: "items" | "entries";
};

const subscriber = vi.hoisted(() => ({
  handler: null as ((event: ProgressEvent) => void) | null,
  unlisten: 0,
}));

vi.mock("./api", () => ({
  onCleanupProgress: (handler: (event: ProgressEvent) => void) => {
    subscriber.handler = handler;
    return Promise.resolve(() => {
      subscriber.handler = null;
      subscriber.unlisten += 1;
    });
  },
}));

import { useCleanupProgress } from "./useCleanupProgress";

describe("useCleanupProgress", () => {
  beforeEach(() => {
    subscriber.handler = null;
    subscriber.unlisten = 0;
  });

  it("keeps the active token's progress and clears it when the token goes away", async () => {
    const { result, rerender } = renderHook(
      ({ token }: { token: string | null }) => useCleanupProgress(token),
      { initialProps: { token: "active" as string | null } },
    );
    await waitFor(() => expect(subscriber.handler).not.toBeNull());

    act(() =>
      subscriber.handler!({
        token: "other",
        done: 1,
        total: 10,
        unit: "entries",
      }),
    );
    expect(result.current).toBeNull();

    const progress = {
      token: "active",
      done: 4,
      total: 10,
      unit: "entries" as const,
    };
    act(() => subscriber.handler!(progress));
    expect(result.current).toEqual(progress);

    rerender({ token: null });
    expect(result.current).toBeNull();
    await waitFor(() => expect(subscriber.unlisten).toBe(1));
  });
});
