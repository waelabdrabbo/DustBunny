import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { useAppStore } from "@/lib/store";
import type { CleanupScan, HistoryEntry, VolumeInfo } from "@/lib/types";
import { GB, historyEntry, root } from "@/test/historyFixtures";
import HomePage from "./HomePage";

const feed = vi.hoisted(() => ({
  history: [] as HistoryEntry[],
  volumes: [] as VolumeInfo[],
  startScan: vi.fn(),
}));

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
      volumes: async () => feed.volumes,
      historyList: async () => feed.history,
      startScan: feed.startScan,
    },
  };
});

const scan = (id: string, created_at: string, path: string, allocated: number) =>
  historyEntry({ id, created_at, roots: [path], allocated, available: false });

const volume = (
  id: string,
  name: string,
  mount: string,
  total: number,
  used: number,
): VolumeInfo => ({
  id,
  name,
  mount,
  file_system: "apfs",
  total_bytes: total,
  available_bytes: total - used,
  used_bytes: used,
  removable: false,
  network: false,
  kind: "ssd",
  is_home: false,
});

/** Text with the bidi isolates formatBytes/formatCount add around figures. */
const plain = (element: HTMLElement) =>
  (element.textContent ?? "").replace(/[\u2066\u2069]/g, "");

function renderHome(cleanup?: CleanupScan) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  if (cleanup) client.setQueryData(["cleanupScan", cleanup.scan_id], cleanup);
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
async function renderRecentRows(cleanup?: CleanupScan) {
  const section = renderHome(cleanup);
  await waitFor(() => expect(recentRows(section).length).toBeGreaterThan(0));
  return recentRows(section);
}

describe("HomePage scan actions", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.volumes = [];
    feed.startScan.mockReset();
  });

  it("offers scan settings instead of a duplicate folder picker", async () => {
    renderHome();

    expect(
      screen.getByRole("button", { name: "Scan settings" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Scan a folder" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "New scan" }),
    ).not.toBeInTheDocument();
    expect(
      await screen.findByRole("button", { name: "Start scan" }),
    ).toBeInTheDocument();
  });

  it("starts a volume scan immediately instead of opening the wizard", async () => {
    feed.volumes = [
      {
        id: "disk",
        name: "Macintosh HD",
        mount: "/",
        file_system: "apfs",
        total_bytes: 460 * GB,
        available_bytes: 80 * GB,
        used_bytes: 380 * GB,
        removable: false,
        network: false,
        kind: "ssd",
        is_home: true,
      },
    ];
    feed.startScan.mockResolvedValue({ id: "volume-scan" });
    renderHome();

    await userEvent.click(
      await screen.findByRole("button", { name: "Scan this volume" }),
    );

    await waitFor(() =>
      expect(feed.startScan).toHaveBeenCalledWith(
        expect.objectContaining({ roots: ["/"], save: true }),
      ),
    );
    expect(useAppStore.getState().wizardOpen).toBe(false);
  });
});

describe("HomePage recent scans", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
  });

  it("states the location and run counts and when the last scan ran", async () => {
    feed.volumes = [volume("disk", "Macintosh HD", "/", 494 * GB, 403 * GB)];
    feed.history = [
      scan("downloads", "2026-10-29T12:00:00+00:00", "/Users/me/Downloads", GB),
    ];
    renderHome();

    const subtitle = await screen.findByText(/last scan/i);
    const text = plain(subtitle);
    expect(text).toMatch(/1\s+location\b/);
    expect(text).toMatch(/1\s+run\b/);
    expect(text).not.toMatch(/disk, in focus/i);
  });

  it("previews the three largest recorded folders on the newest row only", async () => {
    const newest = historyEntry({
      id: "newest",
      created_at: "2026-10-29T12:00:00+00:00",
      roots: ["/Users/me/Downloads"],
      available: true,
      catalog: {
        dirs: [
          { path: "/Users/me/Downloads/empty", allocated: 0 },
          { path: "/Users/me/Downloads/photos", allocated: 2 * GB },
          { path: "/Users/me/Downloads/videos", allocated: 3 * GB },
          { path: "/Users/me/Downloads/archive", allocated: GB },
        ],
        files: [],
        types: [],
      },
    });
    feed.history = [
      newest,
      scan("older", "2026-10-28T12:00:00+00:00", "/Users/me/Pictures", GB),
    ];
    const rows = await renderRecentRows();

    expect(
      within(rows[0]!).getByText("Largest folders recorded"),
    ).toBeInTheDocument();
    const text = rows[0]!.textContent ?? "";
    expect(text).toContain("videos");
    expect(text).toContain("photos");
    expect(text).toContain("archive");
    expect(text).not.toContain("empty");
    expect(text.indexOf("videos")).toBeLessThan(text.indexOf("photos"));
    expect(
      within(rows[1]!).queryByText("Largest folders recorded"),
    ).not.toBeInTheDocument();
  });

  it("shows the cached reclaimable total for the newest in-memory run", async () => {
    feed.history = [
      historyEntry({
        id: "newest",
        created_at: "2026-10-29T12:00:00+00:00",
        roots: ["/Users/me/Downloads"],
        available: true,
      }),
      scan("older", "2026-10-28T12:00:00+00:00", "/Users/me/Pictures", GB),
    ];
    const cleanup: CleanupScan = {
      scan_id: "newest",
      categories: [
        {
          category: "caches",
          label: "Caches",
          count: 1,
          bytes: 32 * GB,
          safe_bytes: 32 * GB,
        },
      ],
      items: [],
      truncated: false,
      duplicates_truncated: false,
    };
    const rows = await renderRecentRows(cleanup);

    expect(plain(rows[0]!)).toContain("32 GB reclaimable");
    expect(plain(rows[1]!)).not.toContain("reclaimable");
  });

  it("marks the newest record-only run as summary only", async () => {
    feed.history = [
      scan("newest", "2026-10-29T12:00:00+00:00", "/Users/me/Downloads", GB),
      scan("older", "2026-10-28T12:00:00+00:00", "/Users/me/Pictures", GB),
    ];
    const rows = await renderRecentRows();

    expect(within(rows[0]!).getByText("Summary only")).toBeInTheDocument();
    expect(
      within(rows[1]!).queryByText("Summary only"),
    ).not.toBeInTheDocument();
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

  it("names the watcher's state and gives record-only runs no badge", async () => {
    const paused = scan(
      "paused",
      "2026-10-29T12:00:00+00:00",
      "/Users/me/Downloads",
      GB,
    );
    paused.available = true;
    paused.live = { ...paused.live, enabled: true, state: "paused" };
    const watching = scan(
      "watching",
      "2026-10-29T11:00:00+00:00",
      "/Users/me/Pictures",
      GB,
    );
    watching.available = true;
    watching.live = { ...watching.live, enabled: true, state: "watching" };
    const recordOnly = scan(
      "record",
      "2026-10-29T10:00:00+00:00",
      "/Users/me/Documents",
      GB,
    );
    recordOnly.live = { ...recordOnly.live, enabled: true, state: "watching" };
    feed.history = [paused, watching, recordOnly];
    const rows = await renderRecentRows();

    expect(rows[0]).toHaveTextContent("Paused");
    expect(rows[0]!.querySelector(".live-dot")).toBeNull();
    expect(rows[1]!.querySelector(".live-dot")).not.toBeNull();
    expect(rows[2]).not.toHaveTextContent(/paused|live|summary only/i);
  });

  it("reads a run against the used space its volume reported", async () => {
    feed.history = [
      historyEntry({
        id: "disk",
        created_at: "2026-11-02T21:13:00+00:00",
        roots: ["/Users/me"],
        allocated: 338 * GB,
        volumeUsed: 420 * GB,
        available: false,
      }),
    ];
    const rows = await renderRecentRows();

    expect(rows[0]).toHaveTextContent("338 GB");
    expect(rows[0]).toHaveTextContent(/80%/);
    expect(rows[0]).toHaveTextContent(/420 GB/);
    expect(rows[0]).toHaveTextContent(/accounted/);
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
