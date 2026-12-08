import { describe, expect, it } from "vitest";
import {
  latestPerLocation,
  locationKey,
  pathKey,
  runsByLocation,
  runsForPath,
  volumeLocationKeys,
  type LocatedScan,
} from "./history";

const scan = (
  id: string,
  created_at: string,
  ...roots: string[]
): LocatedScan => ({
  id,
  created_at,
  roots: roots.map((display_path) => ({ display_path })),
});

describe("locationKey", () => {
  it("ignores root order and a trailing separator", () => {
    expect(
      locationKey(
        scan("a", "2026-10-01T09:00:00+00:00", "/Users/me/A", "/Users/me/B"),
      ),
    ).toBe(
      locationKey(
        scan("b", "2026-10-02T09:00:00+00:00", "/Users/me/B/", "/Users/me/A"),
      ),
    );
  });

  it("keeps a folder scanned alone apart from the same folder in a wider run", () => {
    expect(
      locationKey(scan("a", "2026-10-01T09:00:00+00:00", "/Users/me/A")),
    ).not.toBe(
      locationKey(
        scan("b", "2026-10-01T09:00:00+00:00", "/Users/me/A", "/Users/me/B"),
      ),
    );
  });

  it("gives rootless runs their own key", () => {
    expect(locationKey(scan("a", "2026-10-01T09:00:00+00:00"))).not.toBe(
      locationKey(scan("b", "2026-10-01T09:00:00+00:00")),
    );
  });
});

describe("pathKey", () => {
  it("drops a trailing separator but keeps the path", () => {
    expect(pathKey("/Users/me/Downloads/")).toBe("/Users/me/Downloads");
    expect(pathKey("/Users/me/Downloads")).toBe("/Users/me/Downloads");
  });

  it("reads the root volume as the same empty key as a run rooted there", () => {
    expect(pathKey("/")).toBe("");
    expect(locationKey(scan("root", "2026-10-01T09:00:00+00:00", "/"))).toBe(
      pathKey("/"),
    );
  });
});

describe("runsForPath", () => {
  const runs = runsByLocation([
    scan("volume-old", "2026-10-20T09:00:00+00:00", "/Volumes/Backup/"),
    scan("downloads", "2026-10-21T09:00:00+00:00", "/Users/me/Downloads"),
    scan("volume-new", "2026-10-22T09:00:00+00:00", "/Volumes/Backup"),
  ]);

  it("returns a path's runs newest first", () => {
    expect(runsForPath(runs, "/Volumes/Backup")?.map((run) => run.id)).toEqual([
      "volume-new",
      "volume-old",
    ]);
  });

  it("matches a mount that carries a trailing separator", () => {
    expect(runsForPath(runs, "/Volumes/Backup/")?.map((run) => run.id)).toEqual(
      ["volume-new", "volume-old"],
    );
  });

  it("finds nothing at a path that was only scanned with another root", () => {
    const mixed = runsByLocation([
      scan(
        "mixed",
        "2026-10-22T09:00:00+00:00",
        "/Volumes/Backup",
        "/Volumes/Other",
      ),
    ]);
    expect(runsForPath(mixed, "/Volumes/Backup")).toBeUndefined();
  });
  it("matches a Windows drive whose run recorded the verbatim path", () => {
    const windows = runsByLocation([
      scan("drive", "2026-10-22T09:00:00+00:00", "\\\\?\\C:\\"),
      scan("share", "2026-10-23T09:00:00+00:00", "\\\\?\\UNC\\nas\\media"),
    ]);
    expect(runsForPath(windows, "C:\\")?.map((run) => run.id)).toEqual([
      "drive",
    ]);
    expect(
      runsForPath(windows, "\\\\nas\\media")?.map((run) => run.id),
    ).toEqual(["share"]);
  });
});

describe("volumeLocationKeys", () => {
  it("keys each mount the way a run rooted there is keyed", () => {
    const keys = volumeLocationKeys(["/", "/Volumes/Backup/"]);
    expect(
      keys.has(locationKey(scan("root", "2026-10-01T09:00:00+00:00", "/"))),
    ).toBe(true);
    expect(
      keys.has(
        locationKey(
          scan("backup", "2026-10-01T09:00:00+00:00", "/Volumes/Backup"),
        ),
      ),
    ).toBe(true);
    expect(keys.size).toBe(2);
  });

  it("does not claim a run that also covered another root", () => {
    const keys = volumeLocationKeys(["/Volumes/Backup"]);
    const key = locationKey(
      scan(
        "mixed",
        "2026-10-01T09:00:00+00:00",
        "/Volumes/Backup",
        "/Users/me/Downloads",
      ),
    );
    expect(keys.has(key)).toBe(false);
  });
});

describe("runsByLocation", () => {
  it("groups the runs of each location newest first", () => {
    const groups = runsByLocation([
      scan("downloads-1", "2026-10-20T09:00:00+00:00", "/Users/me/Downloads"),
      scan("pictures", "2026-10-21T09:00:00+00:00", "/Users/me/Pictures"),
      scan("downloads-2", "2026-10-22T09:00:00+00:00", "/Users/me/Downloads"),
      scan("downloads-3", "2026-10-23T09:00:00+00:00", "/Users/me/Downloads"),
    ]);

    const groupsInOrder = [...groups.values()];
    expect(groupsInOrder.map((runs) => runs.map((run) => run.id))).toEqual([
      ["downloads-3", "downloads-2", "downloads-1"],
      ["pictures"],
    ]);
  });

  it("orders groups by their newest run rather than by input order", () => {
    const groups = runsByLocation([
      scan("old", "2026-10-01T09:00:00+00:00", "/Volumes/Backup"),
      scan("new", "2026-10-05T09:00:00+00:00", "/Users/me/Downloads"),
    ]);

    expect([...groups.values()].map((runs) => runs[0]!.id)).toEqual([
      "new",
      "old",
    ]);
  });

  it("returns no groups for no runs", () => {
    expect(runsByLocation([]).size).toBe(0);
  });
});

describe("latestPerLocation", () => {
  it("keeps only the newest run for a location", () => {
    const recent = latestPerLocation([
      scan("newer", "2026-10-29T12:00:00+00:00", "/Users/me/Downloads"),
      scan("older", "2026-10-28T09:00:00+00:00", "/Users/me/Downloads"),
    ]);
    expect(recent.map((entry) => entry.id)).toEqual(["newer"]);
  });

  it("keeps one run per distinct location, newest first", () => {
    const recent = latestPerLocation([
      scan("downloads-2", "2026-10-29T12:00:00+00:00", "/Users/me/Downloads"),
      scan("library", "2026-10-29T11:00:00+00:00", "/Users/me/Pictures"),
      scan("downloads-1", "2026-10-28T09:00:00+00:00", "/Users/me/Downloads"),
      scan("home", "2026-10-27T09:00:00+00:00", "/Users/me"),
    ]);
    expect(recent.map((entry) => entry.id)).toEqual([
      "downloads-2",
      "library",
      "home",
    ]);
  });

  it("treats the same roots in another order as one location", () => {
    const recent = latestPerLocation([
      scan("ab", "2026-10-02T09:00:00+00:00", "/Users/me/A", "/Users/me/B"),
      scan("ba", "2026-10-01T09:00:00+00:00", "/Users/me/B", "/Users/me/A"),
    ]);
    expect(recent.map((entry) => entry.id)).toEqual(["ab"]);
  });

  it("separates a multi-root run from either root run alone", () => {
    const recent = latestPerLocation([
      scan("multi", "2026-10-03T09:00:00+00:00", "/Users/me/A", "/Users/me/B"),
      scan("single", "2026-10-02T09:00:00+00:00", "/Users/me/A"),
    ]);
    expect(recent.map((entry) => entry.id)).toEqual(["multi", "single"]);
  });

  it("caps the list at the limit after grouping", () => {
    const scans = Array.from({ length: 8 }, (_, index) =>
      scan(
        `s${index}`,
        `2026-10-${String(20 - index).padStart(2, "0")}T09:00:00+00:00`,
        `/root/${index}`,
      ),
    );
    expect(latestPerLocation(scans, 5).map((entry) => entry.id)).toEqual([
      "s0",
      "s1",
      "s2",
      "s3",
      "s4",
    ]);
  });

  it("does not merge runs that have no roots", () => {
    const recent = latestPerLocation([
      scan("first", "2026-10-02T09:00:00+00:00"),
      scan("second", "2026-10-01T09:00:00+00:00"),
    ]);
    expect(recent.map((entry) => entry.id)).toEqual(["first", "second"]);
  });
});
