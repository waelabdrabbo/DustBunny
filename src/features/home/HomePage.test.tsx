import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MemoryRouter, useLocation } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type {
  CleanupActivity,
  CleanupScan,
  CleanupSummaryRecord,
  HistoryEntry,
  VolumeInfo,
} from "@/lib/types";
import { GB, historyEntry, root } from "@/test/historyFixtures";
import HomePage from "./HomePage";

const feed = vi.hoisted(() => ({
  history: [] as HistoryEntry[],
  volumes: [] as VolumeInfo[],
  cleanup: null as CleanupSummaryRecord | null,
  activity: null as CleanupActivity | null,
  startScan: vi.fn(),
  pickFolder: vi.fn(),
  isTauri: true,
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => feed.isTauri,
    api: {
      ...actual.api,
      appInfo: async () => ({
        name: "DustBunny",
        version: "test",
        data_dir: "/tmp",
        home_dir: "/Users/me",
        common_dirs: [{ kind: "downloads", path: "/Users/me/Downloads" }],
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
      cleanupLastSummary: async () => feed.cleanup,
      cleanupActivity: async () => feed.activity,
      startScan: feed.startScan,
      pickFolder: feed.pickFolder,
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
  disk: { id: string; name: string; index: number } = { id: "", name: "", index: 0 },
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
  disk_id: disk.id,
  disk_name: disk.name,
  disk_index: disk.index,
});

/** Text with the bidi isolates formatBytes/formatCount add around figures. */
const plain = (element: HTMLElement) =>
  (element.textContent ?? "").replace(/[\u2066\u2069]/g, "");

function LocationProbe() {
  const location = useLocation();
  return <span data-testid="location">{location.pathname + location.search}</span>;
}

function renderHome(cleanup?: CleanupScan) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  if (cleanup) client.setQueryData(["cleanupScan", cleanup.scan_id], cleanup);
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <HomePage />
        <LocationProbe />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  return document.body;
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
    feed.cleanup = null;
    feed.activity = null;
    feed.isTauri = true;
    feed.startScan.mockReset();
    feed.pickFolder.mockReset();
  });

  it("offers one folder picker beside scan settings", async () => {
    renderHome();

    expect(
      screen.getByRole("button", { name: "Scan settings" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Scan a folder" }),
    ).not.toBeInTheDocument();
    await waitFor(() =>
      expect(
        screen.getAllByRole("button", { name: "Choose a folder" }),
      ).toHaveLength(1),
    );
  });

  it("starts a scan with the folder the picker returns", async () => {
    feed.pickFolder.mockResolvedValue("/tmp/picked");
    feed.startScan.mockResolvedValue({ id: "picked-scan" });
    renderHome();

    await screen.findByRole("button", { name: /Home folder/ });
    await userEvent.click(
      screen.getByRole("button", { name: "Choose a folder" }),
    );

    await waitFor(() =>
      expect(feed.pickFolder).toHaveBeenCalledWith("Choose a folder"),
    );
    await waitFor(() =>
      expect(feed.startScan).toHaveBeenCalledWith(
        expect.objectContaining({ roots: ["/tmp/picked"], save: true }),
      ),
    );
  });

  it("starts a volume scan immediately", async () => {
    feed.volumes = [
      { ...volume("disk", "Macintosh HD", "/", 460 * GB, 380 * GB), is_home: true },
    ];
    feed.startScan.mockResolvedValue({ id: "volume-scan" });
    renderHome();

    await userEvent.click(
      await screen.findByRole("button", { name: "Scan Macintosh HD" }),
    );

    await waitFor(() =>
      expect(feed.startScan).toHaveBeenCalledWith(
        expect.objectContaining({ roots: ["/"], save: true }),
      ),
    );
  });
});

describe("HomePage drop hint", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.volumes = [];
    feed.isTauri = true;
  });

  it("points out folder drops below the recent scans", async () => {
    renderHome();

    const hint = await screen.findByText(/Drag a folder onto this window/i);
    const start = await screen.findByRole("region", { name: "Start with a scan" });
    expect(
      start.compareDocumentPosition(hint) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
  });

  it("stays out of the browser preview, where drops cannot work", async () => {
    feed.isTauri = false;
    renderHome();

    expect(
      screen.queryByText(/Drag a folder onto this window/i),
    ).not.toBeInTheDocument();
  });
});

describe("HomePage disks", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.volumes = [];
    feed.cleanup = null;
    feed.activity = null;
    feed.isTauri = true;
    feed.startScan.mockReset();
  });

  it("splits the disks into one card each with usage and a scan action", async () => {
    feed.volumes = [
      {
        ...volume("disk", "Macintosh HD", "/", 494 * GB, 405 * GB, {
          id: "disk0",
          name: "APPLE SSD AP0512R",
          index: 0,
        }),
        is_home: true,
      },
      {
        ...volume("image", "Screen Studio", "/Volumes/Screen Studio", 1.26 * GB, 1.04 * GB, {
          id: "disk4",
          name: "Disk Image",
          index: 4,
        }),
        removable: true,
      },
    ];
    renderHome();

    const disks = await screen.findByRole("region", { name: "Disks" });
    expect(await within(disks).findByText("Macintosh HD")).toBeInTheDocument();
    expect(within(disks).getByText("Screen Studio")).toBeInTheDocument();
    expect(
      within(disks).getByRole("button", { name: "Scan Macintosh HD" }),
    ).toBeInTheDocument();
    expect(
      within(disks).getByRole("button", { name: "Scan Screen Studio" }),
    ).toBeInTheDocument();
    expect(within(disks).getAllByText("Removable")).toHaveLength(1);
    expect(plain(disks)).toContain("406 GB of 495 GB used");

    const bars = disks.querySelectorAll<HTMLElement>(".disk-usage-fill");
    expect(bars).toHaveLength(2);
    expect(parseFloat(bars[0]!.style.inlineSize)).toBeCloseTo(81.98, 1);
    expect(Array.from(bars).map((bar) => bar.dataset.level)).toEqual([
      "low",
      "low",
    ]);
    expect(plain(disks)).toContain("405 GB used");
    expect(plain(disks)).toContain("89 GB free");
  });

  it("groups partitions under their disk and scans the chosen one", async () => {
    feed.volumes = [
      {
        ...volume("system", "Macintosh HD", "/", 500 * GB, 300 * GB, {
          id: "disk0",
          name: "APPLE SSD AP0512R",
          index: 0,
        }),
        is_home: true,
      },
      volume("data", "Data", "/Volumes/Data", 300 * GB, 150 * GB, {
        id: "disk0",
        name: "APPLE SSD AP0512R",
        index: 0,
      }),
    ];
    feed.startScan.mockResolvedValue({ id: "partition-scan" });
    renderHome();

    const disks = await screen.findByRole("region", { name: "Disks" });
    expect(await within(disks).findByText("APPLE SSD AP0512R")).toBeInTheDocument();
    expect(disks.querySelectorAll(".disk-card")).toHaveLength(1);
    expect(disks.querySelectorAll(".disk-volume")).toHaveLength(2);
    expect(within(disks).getByText("APPLE SSD AP0512R")).toBeInTheDocument();
    const meta = disks.querySelector(".disk-head-meta");
    expect(plain(meta as HTMLElement)).toContain("2 volumes");

    await userEvent.click(within(disks).getByRole("button", { name: "Scan Data" }));
    await waitFor(() =>
      expect(feed.startScan).toHaveBeenCalledWith(
        expect.objectContaining({ roots: ["/Volumes/Data"], save: true }),
      ),
    );
  });

  it("marks the bar by the remaining capacity", async () => {
    feed.volumes = [
      volume("roomy", "Roomy", "/Volumes/Roomy", 100 * GB, 40 * GB, {
        id: "disk1",
        name: "Disk One",
        index: 1,
      }),
      volume("tight", "Tight", "/Volumes/Tight", 100 * GB, 85 * GB, {
        id: "disk2",
        name: "Disk Two",
        index: 2,
      }),
      volume("full", "Full", "/Volumes/Full", 100 * GB, 97 * GB, {
        id: "disk3",
        name: "Disk Three",
        index: 3,
      }),
    ];
    renderHome();

    const disks = await screen.findByRole("region", { name: "Disks" });
    await within(disks).findByText("Roomy");
    const levels = Object.fromEntries(
      Array.from(disks.querySelectorAll(".disk-volume")).map((row) => [
        row.querySelector(".disk-volume-name")?.textContent,
        row.querySelector(".disk-usage-fill")?.getAttribute("data-level"),
      ]),
    );
    expect(levels).toEqual({ Full: "critical", Roomy: "ok", Tight: "low" });
  });

  it("offers a refresh when no disks are mounted", async () => {
    renderHome();

    expect(await screen.findByText("No disks found")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Refresh" })).toBeInTheDocument();
  });
});

describe("HomePage recent scans", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.isTauri = true;
  });

  it("states the volume and run counts and when the last scan ran", async () => {
    feed.volumes = [volume("disk", "Macintosh HD", "/", 494 * GB, 403 * GB)];
    feed.history = [
      scan("downloads", "2026-10-29T12:00:00+00:00", "/Users/me/Downloads", GB),
    ];
    renderHome();

    const subtitle = await screen.findByText(/last scan/i);
    const text = plain(subtitle);
    expect(text).toMatch(/1\s+volume\b/);
    expect(text).toMatch(/1\s+run\b/);
    expect(text).not.toMatch(/disk, in focus/i);
  });

  it("names a whole-volume run by its volume instead of the mount path", async () => {
    feed.volumes = [volume("disk", "Macintosh HD", "/", 494 * GB, 403 * GB)];
    feed.history = [
      historyEntry({
        id: "disk",
        created_at: "2026-11-02T21:13:00+00:00",
        roots: ["/"],
        allocated: 338 * GB,
        available: false,
      }),
    ];
    const section = renderHome();

    expect(
      await within(section).findByText("Macintosh HD", { selector: ".recent-root" }),
    ).toBeInTheDocument();
    expect(section.querySelector(".recent-root")).toHaveTextContent("Macintosh HD");
  });

  it("keeps recorded folders and coverage out of the newest row", async () => {
    const newest = historyEntry({
      id: "newest",
      created_at: "2026-10-29T12:00:00+00:00",
      roots: ["/Users/me/Downloads"],
      available: true,
      volumeUsed: 420 * GB,
      catalog: {
        dirs: [
          { path: "/Users/me/Downloads/photos", allocated: 2 * GB },
          { path: "/Users/me/Downloads/videos", allocated: 3 * GB },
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
      within(rows[0]!).queryByText("Largest folders recorded"),
    ).not.toBeInTheDocument();
    expect(plain(rows[0]!)).not.toMatch(/accounted|coverage/i);
    expect(plain(rows[0]!)).not.toMatch(/videos|photos/);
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

const summaryRecord = (bytes: number, scanId = "newest"): CleanupSummaryRecord => ({
  scan_id: scanId,
  scope: ["/Users/me/Downloads"],
  computed_at: new Date().toISOString(),
  bytes,
  items: 3,
  categories: [{ category: "caches", bytes, items: 3 }],
  duplicates_included: true,
});

describe("HomePage first run", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.volumes = [];
    feed.cleanup = null;
    feed.activity = null;
    feed.isTauri = true;
    feed.startScan.mockReset();
    feed.pickFolder.mockReset();
  });

  it("starts a scan from the home folder without opening a picker", async () => {
    feed.startScan.mockResolvedValue({ id: "home-scan" });
    renderHome();

    await userEvent.click(await screen.findByRole("button", { name: /Home folder/ }));

    await waitFor(() =>
      expect(feed.startScan).toHaveBeenCalledWith(
        expect.objectContaining({ roots: ["/Users/me"], save: true }),
      ),
    );
    expect(feed.pickFolder).not.toHaveBeenCalled();
  });

  it("offers the folders it already knows and drops the empty recent list", async () => {
    renderHome();

    expect(
      await screen.findByRole("button", { name: /Downloads/ }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("heading", { name: /Recent scans/i }),
    ).not.toBeInTheDocument();
    expect(screen.queryByText(/Nothing scanned yet/i)).not.toBeInTheDocument();
    expect(document.querySelectorAll(".button.primary")).toHaveLength(0);
  });
});

describe("HomePage payoff", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.volumes = [];
    feed.cleanup = null;
    feed.activity = null;
    feed.isTauri = true;
    feed.startScan.mockReset();
    feed.pickFolder.mockReset();
  });

  it("leads with the measured total and the run it came from", async () => {
    feed.history = [
      historyEntry({
        id: "newest",
        created_at: "2026-10-29T12:00:00+00:00",
        roots: ["/Users/me/Downloads"],
        available: false,
      }),
    ];
    feed.cleanup = summaryRecord(32 * GB);
    renderHome();

    const heading = await screen.findByRole("heading", {
      level: 2,
      name: /Ready to reclaim/i,
    });
    const panel = heading.closest("section") as HTMLElement;
    expect(plain(panel)).toContain("32 GB");
    expect(plain(panel)).toContain("Application caches");
    expect(plain(panel)).toMatch(/Last run: ~\/Downloads/);
  });

  it("keeps one primary action", async () => {
    feed.history = [
      historyEntry({
        id: "newest",
        created_at: "2026-10-29T12:00:00+00:00",
        roots: ["/Users/me/Downloads"],
        available: false,
      }),
    ];
    feed.cleanup = summaryRecord(32 * GB);
    renderHome();

    await screen.findByRole("button", { name: "Review cleanup" });
    expect(document.querySelectorAll(".button.primary")).toHaveLength(1);
  });

  it("opens the newest run's cleanup tab instead of the standalone page", async () => {
    feed.history = [
      historyEntry({
        id: "newest",
        created_at: "2026-10-29T12:00:00+00:00",
        roots: ["/Users/me/Downloads"],
        available: true,
      }),
    ];
    feed.cleanup = summaryRecord(32 * GB);
    renderHome();

    await userEvent.click(
      await screen.findByRole("button", { name: "Review cleanup" }),
    );

    expect(screen.getByTestId("location")).toHaveTextContent(
      "/scan/newest?tab=cleanup",
    );
  });

  it("falls back to the cleanup page when the run is no longer open", async () => {
    feed.history = [
      historyEntry({
        id: "newest",
        created_at: "2026-10-29T12:00:00+00:00",
        roots: ["/Users/me/Downloads"],
        available: false,
      }),
    ];
    feed.cleanup = summaryRecord(32 * GB);
    renderHome();

    await userEvent.click(
      await screen.findByRole("button", { name: "Review cleanup" }),
    );

    expect(screen.getByTestId("location")).toHaveTextContent("/cleanup");
  });

  it("asks for a scan when nothing was measured yet", async () => {
    feed.history = [
      scan("newest", "2026-10-29T12:00:00+00:00", "/Users/me/Downloads", 3 * GB),
    ];
    renderHome();

    expect(
      await screen.findByText(/Find what is safe to clean/i),
    ).toBeInTheDocument();
  });

  it("says how much the newest location grew since its previous run", async () => {
    feed.history = [
      scan("newest", "2026-10-29T12:00:00+00:00", "/Users/me/Downloads", 3 * GB),
      scan("older", "2026-10-20T12:00:00+00:00", "/Users/me/Downloads", GB),
    ];
    renderHome();

    await waitFor(() =>
      expect(plain(document.body)).toMatch(/2 GB more since your last scan/),
    );
  });
});

describe("HomePage reclaimed total", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.volumes = [];
    feed.cleanup = null;
    feed.activity = null;
    feed.isTauri = true;
  });

  it("reports what the app has reclaimed so far", async () => {
    feed.history = [
      historyEntry({
        id: "newest",
        created_at: "2026-10-29T12:00:00+00:00",
        roots: ["/Users/me/Downloads"],
        available: false,
      }),
    ];
    feed.cleanup = summaryRecord(32 * GB);
    feed.activity = {
      total_bytes: 34 * GB,
      total_removed: 120,
      session_count: 7,
      last_at: "2026-10-30T12:00:00+00:00",
    };
    renderHome();

    const total = await screen.findByText(/reclaimed in/i);
    expect(plain(total)).toContain("34 GB");
    expect(plain(total)).toContain("7 cleanups");
  });

  it("marks a figure measured before the newest scan", async () => {
    feed.history = [
      historyEntry({
        id: "newest",
        created_at: "2026-11-02T12:00:00+00:00",
        roots: ["/Users/me/Downloads"],
        available: false,
      }),
    ];
    feed.cleanup = {
      ...summaryRecord(32 * GB),
      computed_at: "2026-11-01T12:00:00+00:00",
    };
    renderHome();

    expect(
      await screen.findByText(/before your last scan/i),
    ).toBeInTheDocument();
  });
});
