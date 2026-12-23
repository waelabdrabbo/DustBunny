import { renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { scanShare, useSteadyShare } from "./progress";
import type { ScanProgress } from "./types";

function progress(overrides: Partial<ScanProgress>): ScanProgress {
  return {
    status: "scanning",
    dirs_visited: 0,
    dirs_denied: 0,
    dirs_errored: 0,
    files: 0,
    symlinks: 0,
    special: 0,
    hardlinks: 0,
    placeholders: 0,
    excluded_entries: 0,
    skipped_mounts: 0,
    errors: 0,
    current_path: "",
    elapsed_ms: 0,
    files_per_sec: 0,
    logical: 0,
    allocated: 0,
    total_files: 0,
    total_dirs: 0,
    ...overrides,
  } as ScanProgress;
}

describe("scanShare", () => {
  it("measures bytes against the volume's used space first", () => {
    expect(
      scanShare(
        progress({ allocated: 25, dirs_visited: 9, dirs_pending: 1 }),
        100,
      ),
    ).toBe(0.25);
  });

  it("falls back to the bytes the source reports in use", () => {
    expect(scanShare(progress({ allocated: 30, expected_bytes: 60 }))).toBe(
      0.5,
    );
  });

  it("measures directories listed against directories found", () => {
    expect(scanShare(progress({ dirs_visited: 30, dirs_pending: 10 }))).toBe(
      0.75,
    );
  });

  it("never passes the end", () => {
    expect(scanShare(progress({ allocated: 120 }), 100)).toBe(1);
  });

  it("has no share before anything can be measured", () => {
    expect(scanShare(null)).toBeNull();
    expect(scanShare(progress({ dirs_visited: 4 }))).toBeNull();
    expect(
      scanShare(progress({ dirs_visited: 1, dirs_pending: 1 })),
    ).toBeNull();
  });
});

describe("useSteadyShare", () => {
  it("keeps the highest share and starts over for a new key", () => {
    const { result, rerender } = renderHook(
      ({ share, key }: { share: number | null; key: string }) =>
        useSteadyShare(share, key),
      { initialProps: { share: 0.4, key: "a" } },
    );
    expect(result.current).toBe(0.4);
    rerender({ share: 0.3, key: "a" });
    expect(result.current).toBe(0.4);
    rerender({ share: 0.6, key: "a" });
    expect(result.current).toBe(0.6);
    rerender({ share: 0.1, key: "b" });
    expect(result.current).toBe(0.1);
  });
});
