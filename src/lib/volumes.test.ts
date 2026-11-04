import { describe, expect, it } from "vitest";
import type { VolumeInfo } from "./types";
import {
  groupVolumes,
  usageLevel,
  volumeChangeLabels,
  volumeName,
  volumeTotals,
  volumeUsage,
} from "./volumes";

const GB = 1000 ** 3;

const volume = (
  overrides: Partial<VolumeInfo> & Pick<VolumeInfo, "id" | "name" | "mount">,
): VolumeInfo => ({
  file_system: "apfs",
  total_bytes: 100 * GB,
  available_bytes: 40 * GB,
  used_bytes: 60 * GB,
  removable: false,
  network: false,
  kind: "ssd",
  is_home: false,
  disk_id: "",
  disk_name: "",
  disk_index: null,
  ...overrides,
});

describe("volumeName", () => {
  const volumes = [
    { mount: "/", name: "Macintosh HD" },
    { mount: "/Volumes/Backup", name: "Backup" },
    { mount: "/Volumes/Unnamed", name: "" },
  ];

  it("names a mount point by its volume", () => {
    expect(volumeName(volumes, "/")).toBe("Macintosh HD");
    expect(volumeName(volumes, "/Volumes/Backup")).toBe("Backup");
  });

  it("leaves paths inside a volume alone", () => {
    expect(volumeName(volumes, "/Users/me/Downloads")).toBeUndefined();
    expect(volumeName(volumes, "/Volumes/Backup/photos")).toBeUndefined();
  });

  it("has no name for an unnamed volume or without a volume list", () => {
    expect(volumeName(volumes, "/Volumes/Unnamed")).toBeUndefined();
    expect(volumeName(undefined, "/")).toBeUndefined();
    expect(volumeName([], "/")).toBeUndefined();
  });
});

describe("volumeChangeLabels", () => {
  it("names the changed volumes for a notice", () => {
    expect(
      volumeChangeLabels([
        { name: "Stick", mount: "/Volumes/Stick" },
        { name: "", mount: "/Volumes/Unnamed" },
      ]),
    ).toBe("Stick, /Volumes/Unnamed");
  });

  it("is empty when nothing changed", () => {
    expect(volumeChangeLabels([])).toBe("");
  });
});

describe("volumeUsage", () => {
  it("splits a volume into used and free", () => {
    const usage = volumeUsage({ total_bytes: 460 * GB, used_bytes: 380 * GB });
    expect(usage.totalBytes).toBe(460 * GB);
    expect(usage.usedBytes).toBe(380 * GB);
    expect(usage.freeBytes).toBe(80 * GB);
    expect(usage.usedFraction).toBeCloseTo(0.8261, 3);
  });

  it("clamps a volume that reports more used than total", () => {
    const usage = volumeUsage({ total_bytes: 100 * GB, used_bytes: 130 * GB });
    expect(usage.usedBytes).toBe(100 * GB);
    expect(usage.freeBytes).toBe(0);
    expect(usage.usedFraction).toBe(1);
  });

  it("reports no usage for a volume without a total", () => {
    const usage = volumeUsage({ total_bytes: 0, used_bytes: 5 * GB });
    expect(usage.usedBytes).toBe(0);
    expect(usage.freeBytes).toBe(0);
    expect(usage.usedFraction).toBe(0);
  });
});

describe("usageLevel", () => {
  it("reads the remaining share", () => {
    expect(usageLevel({ totalBytes: 100, freeBytes: 100 })).toBe("ok");
    expect(usageLevel({ totalBytes: 100, freeBytes: 20 })).toBe("ok");
    expect(usageLevel({ totalBytes: 100, freeBytes: 19 })).toBe("low");
    expect(usageLevel({ totalBytes: 100, freeBytes: 10 })).toBe("low");
    expect(usageLevel({ totalBytes: 100, freeBytes: 9 })).toBe("critical");
    expect(usageLevel({ totalBytes: 100, freeBytes: 0 })).toBe("critical");
  });

  it("has no level without a total", () => {
    expect(usageLevel({ totalBytes: 0, freeBytes: 0 })).toBe("ok");
  });
});

describe("volumeTotals", () => {
  it("sums the clamped usage of every volume", () => {
    const totals = volumeTotals([
      volume({
        id: "a",
        name: "A",
        mount: "/",
        total_bytes: 500 * GB,
        used_bytes: 100 * GB,
      }),
      volume({
        id: "b",
        name: "B",
        mount: "/Volumes/B",
        total_bytes: 300 * GB,
        used_bytes: 150 * GB,
      }),
    ]);
    expect(totals.totalBytes).toBe(800 * GB);
    expect(totals.usedBytes).toBe(250 * GB);
    expect(totals.freeBytes).toBe(550 * GB);
    expect(totals.usedFraction).toBeCloseTo(0.3125, 6);
  });

  it("has no totals without volumes", () => {
    expect(volumeTotals([])).toEqual({
      totalBytes: 0,
      usedBytes: 0,
      freeBytes: 0,
      usedFraction: 0,
    });
  });
});

describe("groupVolumes", () => {
  it("keeps the partitions of one disk together", () => {
    const groups = groupVolumes([
      volume({
        id: "data",
        name: "Data",
        mount: "/Volumes/Data",
        disk_id: "disk0",
        disk_name: "APPLE SSD AP0512R",
        disk_index: 0,
        total_bytes: 300 * GB,
        used_bytes: 150 * GB,
      }),
      volume({
        id: "system",
        name: "Macintosh HD",
        mount: "/",
        is_home: true,
        disk_id: "disk0",
        disk_name: "APPLE SSD AP0512R",
        disk_index: 0,
        total_bytes: 500 * GB,
        used_bytes: 100 * GB,
      }),
    ]);

    expect(groups).toHaveLength(1);
    expect(groups[0]!.id).toBe("disk0");
    expect(groups[0]!.name).toBe("APPLE SSD AP0512R");
    expect(groups[0]!.index).toBe(0);
    expect(groups[0]!.volumes.map((entry) => entry.id)).toEqual([
      "system",
      "data",
    ]);
  });

  it("orders the home disk, other local disks, removable disks, then network shares", () => {
    const groups = groupVolumes([
      volume({
        id: "share",
        name: "Share",
        mount: "/Volumes/Share",
        network: true,
      }),
      volume({
        id: "usb",
        name: "USB",
        mount: "/Volumes/USB",
        removable: true,
        disk_id: "disk4",
        disk_name: "Disk Image",
        disk_index: 4,
      }),
      volume({
        id: "system",
        name: "Macintosh HD",
        mount: "/",
        is_home: true,
        disk_id: "disk0",
        disk_name: "APPLE SSD AP0512R",
        disk_index: 0,
      }),
      volume({
        id: "backup",
        name: "Backup",
        mount: "/Volumes/Backup",
        disk_id: "disk2",
      }),
    ]);

    expect(groups.map((group) => group.id)).toEqual([
      "disk0",
      "disk2",
      "disk4",
      "network",
    ]);
    expect(groups[3]!.network).toBe(true);
    expect(groups[3]!.volumes.map((entry) => entry.id)).toEqual(["share"]);
  });

  it("keeps unidentified local volumes on their own", () => {
    const groups = groupVolumes([
      volume({ id: "one", name: "One", mount: "/Volumes/One" }),
      volume({ id: "two", name: "Two", mount: "/Volumes/Two" }),
      volume({ id: "net", name: "Net", mount: "/Volumes/Net", network: true }),
    ]);

    expect(groups.map((group) => group.id)).toEqual([
      "volume:one",
      "volume:two",
      "network",
    ]);
    expect(groups.every((group) => group.volumes.length === 1)).toBe(true);
  });

  it("groups network shares together", () => {
    const groups = groupVolumes([
      volume({ id: "a", name: "A", mount: "/Volumes/A", network: true }),
      volume({ id: "b", name: "B", mount: "/Volumes/B", network: true }),
    ]);

    expect(groups).toHaveLength(1);
    expect(groups[0]!.id).toBe("network");
    expect(groups[0]!.network).toBe(true);
    expect(groups[0]!.volumes.map((entry) => entry.id)).toEqual(["a", "b"]);
  });

  it("keeps a removable volume with the rest of its disk", () => {
    const groups = groupVolumes([
      volume({
        id: "a",
        name: "A",
        mount: "/Volumes/A",
        disk_id: "disk2",
        removable: false,
      }),
      volume({
        id: "b",
        name: "B",
        mount: "/Volumes/B",
        disk_id: "disk2",
        removable: true,
      }),
    ]);

    expect(groups).toHaveLength(1);
    expect(groups[0]!.volumes).toHaveLength(2);
  });
});
