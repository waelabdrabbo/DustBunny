import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import type { ScanProgress } from "@/lib/types";
import ScanHeadProgress from "./ScanHeadProgress";

function progress(overrides: Partial<ScanProgress> = {}): ScanProgress {
  return {
    status: "scanning",
    errors: 0,
    current_path: "/fixture/media/clips",
    elapsed_ms: 1500,
    files_per_sec: 1200,
    ...overrides,
  } as ScanProgress;
}

const bar = () => screen.queryByRole("progressbar", { name: "Scan progress" });

describe("ScanHeadProgress", () => {
  afterEach(() => vi.useRealTimers());

  it("mentions issues only when there are some", () => {
    const { rerender } = render(
      <ScanHeadProgress progress={progress()} share={0.5} />,
    );
    expect(screen.queryByText(/issues/)).toBeNull();

    rerender(
      <ScanHeadProgress progress={progress({ errors: 3 })} share={0.5} />,
    );
    expect(screen.getByText("3 issues")).toBeInTheDocument();
  });

  it("fades out with its last reading, then leaves", () => {
    vi.useFakeTimers();
    const { rerender } = render(
      <ScanHeadProgress progress={progress()} share={0.8} />,
    );
    rerender(<ScanHeadProgress progress={null} share={null} />);

    expect(bar()).toHaveAttribute("aria-valuenow", "80");
    expect(bar()!.closest(".scan-head-progress")).toHaveClass("is-leaving");

    act(() => vi.advanceTimersByTime(200));
    expect(bar()).toBeNull();
  });

  it("sweeps to 100% before fading out when the scan completes", () => {
    vi.useFakeTimers();
    const { rerender } = render(
      <ScanHeadProgress progress={progress()} share={0.55} />,
    );
    rerender(<ScanHeadProgress progress={null} share={null} completed />);

    expect(bar()).toHaveAttribute("aria-valuenow", "100");
    expect(bar()!.closest(".scan-head-progress")).toHaveClass("is-completing");
    expect(bar()!.closest(".scan-head-progress")).not.toHaveClass("is-leaving");

    act(() => vi.advanceTimersByTime(320));
    expect(bar()).toHaveAttribute("aria-valuenow", "100");
    expect(bar()!.closest(".scan-head-progress")).toHaveClass("is-leaving");

    act(() => vi.advanceTimersByTime(160));
    expect(bar()).toBeNull();
  });
});
