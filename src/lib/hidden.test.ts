import { describe, expect, it } from "vitest";
import { buildHiddenNode, HIDDEN_NODE_ID, hiddenKindLabelKey } from "./hidden";

describe("hidden space chart node", () => {
  it("sizes the slice by its rows and carries them as children", () => {
    const node = buildHiddenNode("Hidden space", [
      { name: "Preboot (system volume)", bytes: 20 },
      { name: "Unreadable folders and file system data", bytes: 60 },
    ]);
    expect(node).not.toBeNull();
    expect(node!.id).toBe(HIDDEN_NODE_ID);
    expect(node!.allocated).toBe(80);
    expect(node!.is_dir).toBe(true);
    expect(node!.children.map((child) => child.name)).toEqual([
      "Preboot (system volume)",
      "Unreadable folders and file system data",
    ]);
    expect(node!.children.every((child) => !child.is_dir)).toBe(true);
  });

  it("carries the refined categories as drillable hidden rows", () => {
    const node = buildHiddenNode("Hidden space", [
      { name: "Local snapshots", bytes: 30, kind: "local_snapshots" },
      { name: "Purgeable space", bytes: 12, kind: "purgeable" },
      { name: "System reserve", bytes: 8, kind: "system_reserve" },
      { name: "VM (system volume)", bytes: 5, kind: "system_volume" },
    ]);
    expect(node!.id).toBe(HIDDEN_NODE_ID);
    expect(node!.is_dir).toBe(true);
    expect(node!.size).toBe(55);
    expect(node!.children.map((child) => child.name)).toEqual([
      "Local snapshots",
      "Purgeable space",
      "System reserve",
      "VM (system volume)",
    ]);
    expect(node!.children.every((child) => !child.is_dir)).toBe(true);
  });

  it("drops rows that hold nothing and keeps the rest", () => {
    const node = buildHiddenNode("Hidden space", [
      { name: "Empty", bytes: 0, kind: "purgeable" },
      { name: "VM (system volume)", bytes: 5 },
    ]);
    expect(node!.children).toHaveLength(1);
    expect(node!.allocated).toBe(5);
  });

  it("has no slice when the scan accounts for everything", () => {
    expect(buildHiddenNode("Hidden space", [])).toBeNull();
    expect(
      buildHiddenNode("Hidden space", [{ name: "x", bytes: 0 }]),
    ).toBeNull();
  });
});

describe("hidden category labels", () => {
  it("names every kind with its own catalog key", () => {
    expect(hiddenKindLabelKey("system_volume")).toBe(
      "coverage.hiddenSystemVolume",
    );
    expect(hiddenKindLabelKey("local_snapshots")).toBe(
      "coverage.hiddenLocalSnapshots",
    );
    expect(hiddenKindLabelKey("purgeable")).toBe("coverage.hiddenPurgeable");
    expect(hiddenKindLabelKey("system_reserve")).toBe(
      "coverage.hiddenSystemReserve",
    );
    expect(hiddenKindLabelKey("unreadable")).toBe("coverage.hiddenUnreadable");
  });
});
