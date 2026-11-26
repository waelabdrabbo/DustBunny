import { renderHook } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { useHeldValue } from "./useHeldValue";

describe("useHeldValue", () => {
  it("keeps the last value while the dialog closes", () => {
    const { result, rerender } = renderHook(
      ({ open, value }: { open: boolean; value: string | null }) =>
        useHeldValue(open, value),
      { initialProps: { open: true, value: "General" as string | null } },
    );

    expect(result.current).toBe("General");

    rerender({ open: false, value: null });
    expect(result.current).toBe("General");
  });

  it("follows the live value whenever the dialog is open", () => {
    const { result, rerender } = renderHook(
      ({ open, value }: { open: boolean; value: string | null }) =>
        useHeldValue(open, value),
      { initialProps: { open: true, value: "General" as string | null } },
    );

    rerender({ open: true, value: "About" });
    expect(result.current).toBe("About");

    rerender({ open: true, value: null });
    expect(result.current).toBeNull();
  });
});
