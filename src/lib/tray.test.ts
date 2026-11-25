import { describe, expect, it } from "vitest";
import { trayActionTarget } from "./tray";

describe("trayActionTarget", () => {
  it("maps the three menu actions", () => {
    expect(trayActionTarget("scan-home")).toEqual({ kind: "scan-home" });
    expect(trayActionTarget("open-cleanup")).toEqual({ kind: "open-cleanup" });
    expect(trayActionTarget("open-search")).toEqual({ kind: "open-search" });
  });

  it("carries the mount of a volume scan", () => {
    expect(trayActionTarget("scan-volume:/Volumes/Backup")).toEqual({
      kind: "scan-volume",
      mount: "/Volumes/Backup",
    });
    expect(trayActionTarget("scan-volume:/Volumes/My Backup")).toEqual({
      kind: "scan-volume",
      mount: "/Volumes/My Backup",
    });
    expect(trayActionTarget("scan-volume:C:\\")).toEqual({
      kind: "scan-volume",
      mount: "C:\\",
    });
  });

  it("ignores payloads the tray does not emit", () => {
    for (const payload of [
      "",
      "   ",
      "Scan-Home",
      "scan-home:now",
      "scan-volume:",
      "scan-volume:   ",
      "open-trash",
    ]) {
      expect(trayActionTarget(payload)).toBeNull();
    }
  });

  it("ignores payloads that are not strings", () => {
    expect(trayActionTarget(null)).toBeNull();
    expect(trayActionTarget(undefined)).toBeNull();
    expect(trayActionTarget(42)).toBeNull();
    expect(trayActionTarget({ action: "scan-home" })).toBeNull();
  });
});
