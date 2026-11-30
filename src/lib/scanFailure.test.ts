import { describe, expect, it } from "vitest";
import i18n from "@/i18n";
import { scanFailureKey } from "./scanFailure";

describe("scanFailureKey", () => {
  it("words each known failure kind and falls back for the rest", () => {
    expect(scanFailureKey("permission_denied")).toBe(
      "scan.failure.permission_denied",
    );
    expect(scanFailureKey("internal")).toBe("scan.failure.generic");
    expect(scanFailureKey(undefined)).toBe("scan.failure.generic");
  });

  it("has a sentence for every key it can return", async () => {
    await i18n.changeLanguage("en");
    for (const code of [
      "permission_denied",
      "not_found",
      "invalid_path",
      "io",
      "busy",
      "remote",
      "ssh",
      "data_corrupt",
      "unsupported_format",
      null,
    ]) {
      const key = scanFailureKey(code);
      expect(i18n.exists(key), key).toBe(true);
    }
  });
});
