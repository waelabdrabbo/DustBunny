import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import "@/i18n";
import type { DebloatProgressEvent } from "@/lib/types";
import DebloatProgress from "./DebloatProgress";
import DebloatReviewDialog from "./DebloatReviewDialog";

function step(overrides: Partial<DebloatProgressEvent>): DebloatProgressEvent {
  return {
    run_id: "run-1",
    kind: "apply",
    index: 1,
    total: 4,
    tweak_id: "mac.telemetry.diagnosticd",
    name: "Diagnostics reporting",
    status: "starting",
    message: "",
    ...overrides,
  };
}

function renderDialog(progress: DebloatProgressEvent | null) {
  return render(
    <DebloatReviewDialog
      open
      plan={null}
      consent={false}
      busy
      progress={progress}
      error={null}
      onConsentChange={vi.fn()}
      onClose={vi.fn()}
      onApply={vi.fn()}
    />,
  );
}

describe("DebloatReviewDialog progress", () => {
  it("shows no progress until the run reports its first step", () => {
    renderDialog(null);
    expect(screen.queryByRole("progressbar")).toBeNull();
    expect(screen.queryByText(/administrator approval/i)).toBeNull();
  });

  it("waits on the system prompt without advancing a bar", () => {
    renderDialog(step({ status: "authorizing", index: 3 }));
    expect(
      screen.getByText("Waiting for administrator approval…"),
    ).toBeInTheDocument();
    expect(screen.queryByRole("progressbar")).toBeNull();
  });

  it("counts the step being applied", () => {
    renderDialog(step({ status: "changed" }));
    expect(screen.getByText("Diagnostics reporting")).toBeInTheDocument();
    expect(screen.getByText("2 of 4")).toBeInTheDocument();
    expect(screen.getByRole("progressbar")).toHaveAttribute(
      "aria-valuenow",
      "50",
    );
  });
});

describe("DebloatProgress", () => {
  it("names a restore as restoring", () => {
    render(<DebloatProgress progress={step({ kind: "restore" })} />);
    expect(
      screen.getByRole("progressbar", { name: "Restoring…" }),
    ).toBeInTheDocument();
  });
});
