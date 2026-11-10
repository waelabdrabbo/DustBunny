import { describe, expect, it, vi } from "vitest";
import { isTauri, onScanProgress } from "./api";

describe("event subscriptions outside the desktop app", () => {
  it("resolve to a no-op instead of throwing", async () => {
    expect(isTauri()).toBe(false);
    const handler = vi.fn();

    const unlisten = await onScanProgress(handler);
    expect(typeof unlisten).toBe("function");
    unlisten();
    expect(handler).not.toHaveBeenCalled();
  });
});
