import { describe, expect, it } from "vitest";
import { liveLabelKey, liveState, type LiveStateKey } from "./live";

const live = (enabled: boolean, state: string) => ({ enabled, state });

describe("liveState", () => {
  it("names a run without a watcher as record only", () => {
    expect(liveState(live(true, "watching"), false)).toBe("record_only");
    expect(liveState(live(true, "paused"), false)).toBe("record_only");
    expect(liveState(live(false, "off"), false)).toBe("record_only");
  });

  it("reads the watcher's own state when the run is available", () => {
    expect(liveState(live(true, "watching"), true)).toBe("watching");
    expect(liveState(live(true, "degraded"), true)).toBe("degraded");
    expect(liveState(live(true, "paused"), true)).toBe("paused");
    expect(liveState(live(true, "out_of_sync"), true)).toBe("out_of_sync");
    expect(liveState(live(true, "off"), true)).toBe("off");
  });

  it("treats a pending monitor as watching: it updates the scan it belongs to", () => {
    expect(liveState(live(true, "pending"), true)).toBe("watching");
  });

  it("never reads a disabled watcher as watching or paused", () => {
    for (const state of [
      "watching",
      "degraded",
      "pending",
      "paused",
      "out_of_sync",
    ]) {
      expect(liveState(live(false, state), true)).toBe("off");
    }
  });

  it("falls back to off for a state this build does not know", () => {
    expect(liveState(live(true, "catching_up"), true)).toBe("off");
  });
});

describe("liveLabelKey", () => {
  it("maps every state to a shipped label", () => {
    const expected: Record<LiveStateKey, string> = {
      watching: "history.live",
      degraded: "scan.liveDegraded",
      paused: "common.paused",
      out_of_sync: "scan.outOfSync",
      off: "common.off",
      record_only: "history.recordOnly",
    };
    for (const [state, key] of Object.entries(expected)) {
      expect(liveLabelKey(state as LiveStateKey)).toBe(key);
    }
  });
});
