import { beforeEach, describe, expect, it } from "vitest";
import { hasSeen, markSeen } from "./seen";

describe("one-time notes", () => {
  beforeEach(() => localStorage.clear());

  it("remembers an id it was given", () => {
    expect(hasSeen("k", "scan-1")).toBe(false);
    markSeen("k", "scan-1");
    expect(hasSeen("k", "scan-1")).toBe(true);
  });

  it("keeps the newest ids and drops the oldest", () => {
    for (let index = 0; index < 30; index += 1) markSeen("k", `scan-${index}`);
    expect(hasSeen("k", "scan-29")).toBe(true);
    expect(hasSeen("k", "scan-0")).toBe(false);
  });

  it("re-marking an id does not duplicate it", () => {
    markSeen("k", "scan-1");
    markSeen("k", "scan-1");
    expect(JSON.parse(localStorage.getItem("k")!)).toEqual(["scan-1"]);
  });

  it("survives a corrupt record", () => {
    localStorage.setItem("k", "{not json");
    expect(hasSeen("k", "scan-1")).toBe(false);
    markSeen("k", "scan-1");
    expect(hasSeen("k", "scan-1")).toBe(true);
  });

  it("ignores entries that are not strings", () => {
    localStorage.setItem("k", JSON.stringify([1, "scan-1", null]));
    expect(hasSeen("k", "scan-1")).toBe(true);
  });
});
