import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useEffect } from "react";
import "@/i18n";
import { FeedbackProvider, useFeedback, type FeedbackApi } from "./feedback";
import {
  SUCCESS_MAX_MS,
  SUCCESS_MIN_MS,
  successDuration,
} from "./feedbackTimer";
import InlineFeedback from "@/components/InlineFeedback";
import SectionFeedback from "@/components/SectionFeedback";

let api: FeedbackApi;

function Probe() {
  const value = useFeedback();
  useEffect(() => {
    api = value;
  });
  return <span>{value.feedback ? value.feedback.message : "idle"}</span>;
}

function renderProbe() {
  return render(
    <FeedbackProvider>
      <Probe />
    </FeedbackProvider>,
  );
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("feedback scope", () => {
  it("announces a success and clears it after its own delay", () => {
    renderProbe();
    act(() => api.notify({ tone: "success", message: "Copied" }));
    expect(screen.getByText("Copied")).toBeInTheDocument();

    act(() => vi.advanceTimersByTime(SUCCESS_MIN_MS - 100));
    expect(screen.getByText("Copied")).toBeInTheDocument();
    act(() => vi.advanceTimersByTime(SUCCESS_MAX_MS));
    expect(screen.getByText("idle")).toBeInTheDocument();
  });

  it("keeps an error until it is dismissed", () => {
    renderProbe();
    act(() => api.notify({ tone: "error", message: "Could not save" }));
    act(() => vi.advanceTimersByTime(10_000));
    expect(screen.getByText("Could not save")).toBeInTheDocument();

    act(() => api.dismiss());
    expect(screen.getByText("idle")).toBeInTheDocument();
  });

  it("gives a success with an action the longest time, then clears it", () => {
    renderProbe();
    act(() =>
      api.notify({
        tone: "success",
        message: "Exported",
        action: { label: "Reveal", onClick: () => {} },
      }),
    );
    act(() => vi.advanceTimersByTime(SUCCESS_MAX_MS - 100));
    expect(screen.getByText("Exported")).toBeInTheDocument();
    act(() => vi.advanceTimersByTime(200));
    expect(screen.getByText("idle")).toBeInTheDocument();
  });

  it("replaces the surface message instead of stacking", () => {
    renderProbe();
    act(() => api.notify({ tone: "error", message: "First" }));
    act(() => api.notify({ tone: "error", message: "Second" }));
    expect(screen.queryByText("First")).toBeNull();
    expect(screen.getByText("Second")).toBeInTheDocument();
  });

  it("keeps each section slot independent and lets one expire", () => {
    renderProbe();
    act(() => api.notifySection("a", { tone: "error", message: "A failed" }));
    act(() => api.notifySection("b", { tone: "success", message: "B done" }));
    expect(api.section("a")?.message).toBe("A failed");
    expect(api.section("b")?.message).toBe("B done");

    act(() => vi.advanceTimersByTime(SUCCESS_MAX_MS));
    expect(api.section("a")?.message).toBe("A failed");
    expect(api.section("b")).toBeNull();

    act(() => api.dismissSection("a"));
    expect(api.section("a")).toBeNull();
  });

  it("draws a section's notice through its own slot", () => {
    render(
      <FeedbackProvider>
        <SectionFeedback anchor="row" />
        <Probe />
      </FeedbackProvider>,
    );
    act(() =>
      api.notifySection("row", { tone: "error", message: "Row failed" }),
    );
    expect(screen.getByRole("alert")).toHaveTextContent("Row failed");
    expect(screen.queryByText("idle")).toBeInTheDocument();
  });
});

function Drawn() {
  const value = useFeedback();
  useEffect(() => {
    api = value;
  });
  return (
    <>
      <InlineFeedback feedback={value.feedback} variant="page" />
      {value.feedback ? null : <span>idle</span>}
    </>
  );
}

describe("success timing", () => {
  it("gives longer messages more time, up to a ceiling", () => {
    expect(successDuration({ message: "Copied" })).toBeGreaterThanOrEqual(
      SUCCESS_MIN_MS,
    );
    expect(
      successDuration({ title: "Restored", message: "x".repeat(40) }),
    ).toBeGreaterThan(successDuration({ message: "Copied" }));
    expect(successDuration({ message: "x".repeat(1000) })).toBe(SUCCESS_MAX_MS);
  });

  it("pauses while the message is pointed at and resumes after", () => {
    render(
      <FeedbackProvider>
        <Drawn />
      </FeedbackProvider>,
    );
    act(() => api.notify({ tone: "success", message: "Copied" }));
    const message = screen.getByRole("status");

    fireEvent.pointerOver(message);
    act(() => vi.advanceTimersByTime(SUCCESS_MAX_MS * 2));
    expect(screen.getByText("Copied")).toBeInTheDocument();

    fireEvent.pointerOut(message, { relatedTarget: document.body });
    act(() => vi.advanceTimersByTime(SUCCESS_MAX_MS));
    expect(screen.getByText("idle")).toBeInTheDocument();
  });
});
