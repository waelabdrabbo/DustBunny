import { describe, expect, it } from "vitest";
import { isSearchHandoff } from "./searchHost";

describe("isSearchHandoff", () => {
  it("accepts the actions the panel hands over", () => {
    expect(isSearchHandoff({ kind: "navigate", to: "/cleanup" })).toBe(true);
    expect(isSearchHandoff({ kind: "choose-folder" })).toBe(true);
    expect(isSearchHandoff({ kind: "settings", section: "index" })).toBe(true);
  });

  it("rejects unknown kinds and routes outside the app", () => {
    expect(isSearchHandoff(null)).toBe(false);
    expect(isSearchHandoff({ kind: "delete" })).toBe(false);
    expect(
      isSearchHandoff({ kind: "navigate", to: "https://example.com" }),
    ).toBe(false);
    expect(isSearchHandoff({ kind: "navigate" })).toBe(false);
  });
});
