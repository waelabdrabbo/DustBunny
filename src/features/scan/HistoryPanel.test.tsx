import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { HistoryEntry, RootCoverage } from "@/lib/types";
import {
  GB,
  historyComparison,
  historyEntry,
  root,
} from "@/test/historyFixtures";
import HistoryPanel from "./HistoryPanel";

const feed = vi.hoisted(() => ({
  history: [] as HistoryEntry[],
  compare: vi.fn(),
  gate: null as Promise<void> | null,
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      historyList: async () => {
        if (feed.gate) await feed.gate;
        return feed.history;
      },
      historyCompare: async (baseId: string, targetId: string) =>
        feed.compare(baseId, targetId),
    },
  };
});

function renderPanel({
  currentId,
  roots = [root("/Users/me/Downloads")],
}: {
  currentId: string;
  roots?: RootCoverage[];
}) {
  feed.compare = vi.fn(async (baseId: string, targetId: string) => {
    const base = feed.history.find((entry) => entry.id === baseId);
    const target = feed.history.find((entry) => entry.id === targetId);
    if (!base || !target) throw new Error(`no such run ${baseId}/${targetId}`);
    return historyComparison(base, target);
  });
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <HistoryPanel currentId={currentId} roots={roots} locale="en" />
    </QueryClientProvider>,
  );
}

const downloads = (id: string, created_at: string, gb: number) =>
  historyEntry({
    id,
    created_at,
    roots: ["/Users/me/Downloads"],
    allocated: gb * GB,
  });

const plain = (element: HTMLElement) =>
  (element.textContent ?? "").replace(/[\u2066\u2069]/g, "");

const downloadsRuns = () => [
  downloads("run-3", "2026-10-29T12:00:00+00:00", 3),
  downloads("run-2", "2026-10-28T12:00:00+00:00", 2),
  downloads("run-1", "2026-10-27T12:00:00+00:00", 1),
];

describe("HistoryPanel", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.gate = null;
  });

  it("shows loading rather than a verdict while the runs arrive", async () => {
    let release!: () => void;
    feed.gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    feed.history = downloadsRuns();
    renderPanel({ currentId: "run-3" });

    expect(screen.getAllByText(/Loading/).length).toBeGreaterThan(0);
    expect(
      screen.queryByText(/has not been recorded yet/),
    ).not.toBeInTheDocument();

    release();
    await waitFor(() =>
      expect(screen.getAllByRole("button", { name: /GB/ })).toHaveLength(2),
    );
  });

  it("lists the location's runs and compares the previous one by default", async () => {
    feed.history = [
      ...downloadsRuns(),
      historyEntry({
        id: "pictures",
        created_at: "2026-10-26T12:00:00+00:00",
        roots: ["/Users/me/Pictures"],
        allocated: 5 * GB,
      }),
    ];
    // A live, pinned, or low-confidence run stays quiet here: no badges in this list.
    feed.history[1]!.live.enabled = true;
    feed.history[1]!.pinned = true;
    feed.history[1]!.coverage.confidence = "low";
    renderPanel({ currentId: "run-3" });

    const rows = await screen.findAllByRole("button", { name: /GB/ });
    expect(rows).toHaveLength(2);
    // The current run is marked for assistive tech, not by a visible tag.
    expect(
      document.querySelector('[aria-current="true"]')?.textContent,
    ).toContain("3 GB");
    expect(screen.queryByText("Live")).not.toBeInTheDocument();
    expect(screen.queryByText("Pinned")).not.toBeInTheDocument();
    expect(screen.queryByText("Low")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /2 GB/ })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    expect(screen.getByRole("button", { name: /1 GB/ })).toHaveAttribute(
      "aria-pressed",
      "false",
    );

    const pane = await screen.findByRole("region", { name: "Compare" });
    await waitFor(() => expect(plain(pane)).toContain("+1 GB"));
    expect(feed.compare).toHaveBeenCalledWith("run-2", "run-3");
    // No second dropdown and no compare button: the list is the control.
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Compare" }),
    ).not.toBeInTheDocument();
    expect(screen.queryByText(/\/Users\/me\/Pictures/)).not.toBeInTheDocument();
  });

  it("compares the run the user picks", async () => {
    feed.history = downloadsRuns();
    renderPanel({ currentId: "run-3" });

    const older = await screen.findByRole("button", { name: /1 GB/ });
    fireEvent.click(older);

    expect(older).toHaveAttribute("aria-pressed", "true");
    await waitFor(() =>
      expect(feed.compare).toHaveBeenLastCalledWith("run-1", "run-3"),
    );
    const pane = await screen.findByRole("region", { name: "Compare" });
    await waitFor(() => expect(plain(pane)).toContain("+2 GB"));
  });

  it("compares older to newer when the current run is the oldest", async () => {
    feed.history = downloadsRuns();
    renderPanel({ currentId: "run-1" });

    const newest = await screen.findByRole("button", { name: /3 GB/ });
    expect(newest).toHaveAttribute("aria-pressed", "true");
    await waitFor(() =>
      expect(feed.compare).toHaveBeenLastCalledWith("run-1", "run-3"),
    );
  });

  it("says nothing changed when the runs match", async () => {
    // Different timestamps, identical content totals.
    feed.history = [
      downloads("run-2", "2026-10-28T12:00:00+00:00", 3),
      downloads("run-3", "2026-10-29T12:00:00+00:00", 3),
    ];
    renderPanel({ currentId: "run-3" });

    expect(
      await screen.findByText(/No changes found between these scans/),
    ).toBeInTheDocument();
    // The zero-delta table is not shown at all.
    expect(screen.queryByText("Space over time")).not.toBeInTheDocument();
    expect(screen.queryByText("Recorded totals")).not.toBeInTheDocument();
  });

  it("says when there is no other run to compare", async () => {
    feed.history = [downloads("run-1", "2026-10-27T12:00:00+00:00", 1)];
    renderPanel({ currentId: "run-1" });

    expect(
      await screen.findByText(i18n.t("history.noOtherRuns")),
    ).toBeInTheDocument();
    expect(screen.queryAllByRole("button", { name: /GB/ })).toHaveLength(0);
    expect(feed.compare).not.toHaveBeenCalled();
  });

  it("says when the current run has not been recorded yet", async () => {
    feed.history = downloadsRuns().slice(0, 2);
    renderPanel({ currentId: "live-run" });

    await screen.findAllByRole("button", { name: /GB/ });
    expect(
      await screen.findByText(/has not been recorded yet/),
    ).toBeInTheDocument();
    expect(feed.compare).not.toHaveBeenCalled();
  });

  it("marks an exact tree diff beside the compared dates", async () => {
    feed.history = downloadsRuns();
    renderPanel({ currentId: "run-3" });
    const compare = feed.compare;
    feed.compare = vi.fn(async (baseId: string, targetId: string) => ({
      ...(await compare(baseId, targetId)),
      exact_tree_diff: true,
    }));

    const tag = await screen.findByText("Exact tree diff");
    expect(tag.closest(".history-compare-head")).not.toBeNull();
  });
});
