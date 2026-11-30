import { renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { FeedbackNotice } from "@/lib/feedback";
import { useRescan } from "./useRescan";

const apiMock = vi.hoisted(() => ({ startScan: vi.fn() }));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return { ...actual, api: { ...actual.api, startScan: apiMock.startScan } };
});

const wrapper = ({ children }: { children: ReactNode }) => (
  <MemoryRouter>{children}</MemoryRouter>
);

describe("useRescan", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    apiMock.startScan.mockReset();
  });

  it("reports a start failure to the caller's sink", async () => {
    const onError = vi.fn<(notice: FeedbackNotice) => void>();
    apiMock.startScan.mockRejectedValue(new Error("denied"));
    const { result } = renderHook(() => useRescan({ onError }), { wrapper });

    result.current({ roots: ["/Users/me/Downloads"] });

    await waitFor(() =>
      expect(onError).toHaveBeenCalledWith({
        tone: "error",
        title: i18n.t("errors.scanStart"),
        message: "denied",
      }),
    );
  });

  it("names the missing path when a record has no root", () => {
    const onError = vi.fn();
    const { result } = renderHook(() => useRescan({ onError }), { wrapper });

    result.current({ roots: [""] });

    expect(onError).toHaveBeenCalledWith({
      tone: "error",
      title: i18n.t("errors.scanStart"),
      message: i18n.t("history.noPath"),
    });
    expect(apiMock.startScan).not.toHaveBeenCalled();
  });
});
