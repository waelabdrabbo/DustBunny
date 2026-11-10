import { describe, expect, it } from "vitest";
import { errorMessage } from "./errors";

describe("errorMessage", () => {
  it("keeps a thrown error's message", () => {
    expect(errorMessage(new Error("permission denied"))).toBe(
      "permission denied",
    );
  });

  it("reads the message out of a Tauri command rejection", () => {
    expect(
      errorMessage({
        code: "invalid_path",
        message: "cannot open scan root /tmp/nope",
      }),
    ).toBe("cannot open scan root /tmp/nope");
  });

  it("keeps a plain string rejection", () => {
    expect(errorMessage("the index is already building")).toBe(
      "the index is already building",
    );
  });

  it("falls back to the serialized object when it has no message", () => {
    expect(errorMessage({ code: "busy" })).toBe('{"code":"busy"}');
  });

  it("stringifies anything else", () => {
    expect(errorMessage(null)).toBe("null");
    expect(errorMessage(undefined)).toBe("undefined");
  });
});
