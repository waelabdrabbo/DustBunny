import { describe, expect, it } from "vitest";
import { labelRoom } from "./labels";

describe("labelRoom", () => {
  it("leaves thin wedges unlabelled", () => {
    expect(labelRoom(0.1, 60, 120)).toBe(0);
    expect(labelRoom(0.3, 20, 120)).toBe(0);
  });

  it("gives a wide wedge room for a real word", () => {
    expect(labelRoom(0.8, 60, 120)).toBeGreaterThan(60);
  });

  it("caps the room so a label cannot run across branches", () => {
    expect(labelRoom(Math.PI, 400, 500)).toBeLessThanOrEqual(110);
  });

  it("returns no room when there is no wedge", () => {
    expect(labelRoom(0, 0, 0)).toBe(0);
  });
});
