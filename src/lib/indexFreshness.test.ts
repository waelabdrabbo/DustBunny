import { describe, expect, it } from "vitest";
import {
  INDEX_STALE_DAYS,
  indexAgeDays,
  indexFreshnessTimestamp,
  isIndexStale,
  isIndexStatusStale,
} from "./indexFreshness";

const NOW = Date.parse("2026-11-11T12:00:00Z");
const daysAgo = (days: number) =>
  new Date(NOW - days * 24 * 60 * 60 * 1000).toISOString();

describe("index freshness", () => {
  it("has no age without a build timestamp", () => {
    expect(indexAgeDays(null, NOW)).toBeNull();
    expect(isIndexStale(null, NOW)).toBe(false);
  });

  it("treats an unparsable timestamp as unknown", () => {
    expect(indexAgeDays("not a date", NOW)).toBeNull();
    expect(isIndexStale("not a date", NOW)).toBe(false);
  });

  it("counts whole days since the build", () => {
    expect(indexAgeDays(new Date(NOW).toISOString(), NOW)).toBe(0);
    expect(indexAgeDays(daysAgo(2), NOW)).toBe(2);
    expect(isIndexStale(daysAgo(2), NOW)).toBe(false);
  });

  it("turns stale at seven days", () => {
    expect(indexAgeDays(daysAgo(INDEX_STALE_DAYS), NOW)).toBe(INDEX_STALE_DAYS);
    expect(isIndexStale(daysAgo(INDEX_STALE_DAYS), NOW)).toBe(true);
    expect(isIndexStale(daysAgo(INDEX_STALE_DAYS + 1), NOW)).toBe(true);
    expect(isIndexStale(daysAgo(INDEX_STALE_DAYS - 1), NOW)).toBe(false);
  });

  it("never ages an index built in the future", () => {
    const future = new Date(NOW + 2 * 24 * 60 * 60 * 1000).toISOString();
    expect(indexAgeDays(future, NOW)).toBe(0);
    expect(isIndexStale(future, NOW)).toBe(false);
  });

  it("treats a watching or syncing index as fresh and out_of_sync as stale", () => {
    expect(
      isIndexStatusStale(
        { built_at: daysAgo(14), updated_at: null, live_state: "watching" },
        NOW,
      ),
    ).toBe(false);
    expect(
      isIndexStatusStale(
        { built_at: daysAgo(14), updated_at: null, live_state: "syncing" },
        NOW,
      ),
    ).toBe(false);
    expect(
      isIndexStatusStale(
        { built_at: daysAgo(0), updated_at: null, live_state: "out_of_sync" },
        NOW,
      ),
    ).toBe(true);
  });

  it("prefers updated_at over built_at when live sync is off", () => {
    const recent = daysAgo(1);
    const old = daysAgo(10);
    expect(indexFreshnessTimestamp({ built_at: old, updated_at: recent })).toBe(
      recent,
    );
    expect(
      isIndexStatusStale(
        { built_at: old, updated_at: recent, live_state: "off" },
        NOW,
      ),
    ).toBe(false);
    expect(
      isIndexStatusStale(
        { built_at: old, updated_at: null, live_state: "off" },
        NOW,
      ),
    ).toBe(true);
  });
});
