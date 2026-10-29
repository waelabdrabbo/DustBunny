import { render, screen, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { HistoryEntry } from "@/lib/types";
import { GB, historyEntry } from "@/test/historyFixtures";
import HistoryPage from "./HistoryPage";

const feed = vi.hoisted(() => ({ history: [] as HistoryEntry[] }));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    api: { ...actual.api, historyList: async () => feed.history },
  };
});

function renderHistory() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <HistoryPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

/** Card buttons in render order; the actions and chrome carry no path. */
async function historyCards() {
  return screen.findAllByRole("button", { name: /\/Users\/me\// });
}

/** Deltas render through formatBytes, which wraps numbers in bidi isolates. */
const plain = (element: HTMLElement) =>
  (element.textContent ?? "").replace(/[\u2066\u2069]/g, "");

describe("HistoryPage", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
  });

  it("shows one card per location with its latest run and no compare bar", async () => {
    feed.history = [
      historyEntry({
        id: "downloads-new",
        created_at: "2026-10-29T12:00:00+00:00",
        roots: ["/Users/me/Downloads"],
        allocated: 3 * GB,
      }),
      historyEntry({
        id: "pictures",
        created_at: "2026-10-29T11:00:00+00:00",
        roots: ["/Users/me/Pictures"],
        allocated: 5 * GB,
      }),
      historyEntry({
        id: "downloads-old",
        created_at: "2026-10-20T09:00:00+00:00",
        roots: ["/Users/me/Downloads"],
        allocated: 2 * GB,
      }),
    ];
    renderHistory();
    const cards = await historyCards();

    expect(cards).toHaveLength(2);
    expect(cards[0]).toHaveTextContent("/Users/me/Downloads");
    expect(cards[0]).toHaveTextContent("3 GB");
    // The delta is against this location's previous run, not another location.
    expect(plain(cards[0]!)).toContain("+1 GB");
    expect(cards[1]).toHaveTextContent("/Users/me/Pictures");
    expect(cards[1]).not.toHaveTextContent("+");

    const chip = screen.getByText("locations").parentElement!;
    expect(within(chip).getByText("2")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Compare" }),
    ).not.toBeInTheDocument();
  });

  it("compares each card with its own location's previous run", async () => {
    feed.history = [
      historyEntry({
        id: "notes-new",
        created_at: "2026-10-29T12:00:00+00:00",
        roots: ["/Users/me/Notes"],
        allocated: 3 * GB,
      }),
      historyEntry({
        id: "media",
        created_at: "2026-10-28T12:00:00+00:00",
        roots: ["/Users/me/Media"],
        allocated: 10 * GB,
      }),
      historyEntry({
        id: "notes-old",
        created_at: "2026-10-20T12:00:00+00:00",
        roots: ["/Users/me/Notes"],
        allocated: GB,
      }),
    ];
    renderHistory();
    const cards = await historyCards();

    expect(cards).toHaveLength(2);
    expect(cards[0]).toHaveTextContent("/Users/me/Notes");
    expect(plain(cards[0]!)).toContain("+2 GB");
    expect(cards[1]).toHaveTextContent("/Users/me/Media");
    expect(cards[1]).not.toHaveTextContent("+");
  });
});
