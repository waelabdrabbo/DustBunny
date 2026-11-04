import { describe, expect, it } from "vitest";
import { volumeName } from "./volumes";

const volumes = [
  { mount: "/", name: "Macintosh HD" },
  { mount: "/Volumes/Backup", name: "Backup" },
  { mount: "/Volumes/Unnamed", name: "" },
];

describe("volumeName", () => {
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
