import { render, screen, waitFor, within } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { HistoryEntry } from "@/lib/types";
import { GB, historyEntry, root } from "@/test/historyFixtures";
import HomePage from "./HomePage";

const feed = vi.hoisted(() => ({ history: [] as HistoryEntry[] }));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: {
      ...actual.api,
      appInfo: async () => ({
        name: "DustBunny",
        version: "test",
        data_dir: "/tmp",
        home_dir: "/Users/me",
        startup_scan: null,
        startup_path: null,
        startup_tab: null,
        startup_search: false,
        startup_search_query: null,
        startup_route: null,
        snapshot_count: 0,
        snapshot_bytes: 0,
        platform: "macos",
        arch: "aarch64",
        debug: false,
        window_material: "solid",
      }),
      volumes: async () => [],
      historyList: async () => feed.history,
    },
  };
});

const scan = (id: string, created_at: string, path: string, allocated: number) =>
  historyEntry({ id, created_at, roots: [path], allocated, available: false });

function renderHome() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <HomePage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  const section = screen
    .getByRole("heading", { name: /Recent scans/i })
    .closest("section");
  if (!section) throw new Error("recent section not found");
  return section;
}

/** Recent rows in render order; the section also holds its "History" link. */
function recentRows(section: HTMLElement) {
  return within(section)
    .getAllByRole("button")
    .filter((button) => button.textContent?.includes("/Users/me/"));
}

/** The history query resolves after the first paint, so wait for its rows. */
async function renderRecentRows() {
  const section = renderHome();
  await waitFor(() => expect(recentRows(section).length).toBeGreaterThan(0));
  return recentRows(section);
}

describe("HomePage recent scans", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
  });

  it("shows one row per location and keeps the newest run of each", async () => {
    feed.history = [
      scan(
        "downloads-new",
        "2026-10-29T12:00:00+00:00",
        "/Users/me/Downloads",
        3 * GB,
      ),
      scan(
        "pictures",
        "2026-10-29T11:00:00+00:00",
        "/Users/me/Pictures",
        5 * GB,
      ),
      scan(
        "downloads-old",
        "2026-10-20T09:00:00+00:00",
        "/Users/me/Downloads",
        GB,
      ),
    ];
    const rows = await renderRecentRows();

    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent("/Users/me/Downloads");
    expect(rows[0]).toHaveTextContent("3 GB");
    expect(rows[0]).not.toHaveTextContent("1 GB");
    expect(rows[1]).toHaveTextContent("/Users/me/Pictures");
  });

  it("lists the newest locations first up to five of them", async () => {
    feed.history = Array.from({ length: 8 }, (_, index) =>
      scan(
        `s${index}`,
        `2026-10-${String(28 - index).padStart(2, "0")}T09:00:00+00:00`,
        `/Users/me/folder-${index}`,
        GB,
      ),
    );
    // Every location scanned twice, the older run interleaved at the bottom.
    feed.history = [
      ...feed.history,
      ...Array.from({ length: 8 }, (_, index) =>
        scan(
          `old-${index}`,
          `2026-09-${String(28 - index).padStart(2, "0")}T09:00:00+00:00`,
          `/Users/me/folder-${index}`,
          2 * GB,
        ),
      ),
    ];
    const rows = await renderRecentRows();

    expect(rows).toHaveLength(5);
    expect(
      rows.map((row) => row.textContent?.match(/folder-\d+/)?.[0]),
    ).toEqual(["folder-0", "folder-1", "folder-2", "folder-3", "folder-4"]);
    // The latest run of each location is the one on screen.
    expect(rows[0]).toHaveTextContent("1 GB");
  });

  it("keeps a folder scanned alone separate from one scanned with another", async () => {
    const mixed = scan(
      "mixed",
      "2026-10-29T12:00:00+00:00",
      "/Users/me/Downloads",
      3 * GB,
    );
    mixed.roots = [...mixed.roots, root("/Users/me/Documents")];
    feed.history = [
      mixed,
      scan("alone", "2026-10-28T12:00:00+00:00", "/Users/me/Downloads", GB),
    ];
    const rows = await renderRecentRows();

    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent(
      "/Users/me/Downloads, /Users/me/Documents",
    );
    expect(rows[1]).toHaveTextContent("/Users/me/Downloads");
  });
});
