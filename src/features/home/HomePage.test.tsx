import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MemoryRouter, useLocation } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup } from "@testing-library/react";
import i18n from "@/i18n";
import type {
  CleanupScan,
  CleanupSummaryRecord,
  DiskHealth,
  HistoryEntry,
  ScanSummary,
  SpaceForecast,
  VolumeInfo,
} from "@/lib/types";
import { GB, historyEntry, root } from "@/test/historyFixtures";
import { useAppStore } from "@/lib/store";
import HomePage from "./HomePage";

const feed = vi.hoisted(() => ({
  history: [] as HistoryEntry[],
  volumes: [] as VolumeInfo[],
  disksHealth: [] as DiskHealth[],
  forecasts: [] as SpaceForecast[],
  cleanup: null as CleanupSummaryRecord | null,
  running: [] as ScanSummary[],
  startScan: vi.fn(),
  pickFolder: vi.fn(),
  accessStatus: vi.fn(),
  revealPath: vi.fn(),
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
        snapshot_count: 0,
        snapshot_bytes: 0,
        platform: "macos",
        arch: "aarch64",
        debug: false,
        window_material: "solid",
      }),
      volumes: async () => feed.volumes,
      spaceForecasts: async () => feed.forecasts,
      disksHealth: async () => feed.disksHealth,
      historyList: async () => feed.history,
      cleanupLastSummary: async () => feed.cleanup,
      scansRunning: async () => feed.running,
      startScan: feed.startScan,
      pickFolder: feed.pickFolder,
      accessStatus: feed.accessStatus,
      revealPath: feed.revealPath,
    },
  };
});

const scan = (
  id: string,
  created_at: string,
  path: string,
  allocated: number,
) =>
  historyEntry({ id, created_at, roots: [path], allocated, available: false });

const volume = (
  id: string,
  name: string,
  mount: string,
  total: number,
  used: number,
  disk: { id: string; name: string; index: number } = {
    id: "",
    name: "",
    index: 0,
  },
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

afterEach(() => {
  useAppStore.setState({ startupPath: null });
  feed.revealPath.mockReset();
});

function LocationProbe() {
  const location = useLocation();
  return (
    <span data-testid="location">{location.pathname + location.search}</span>
  );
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
    feed.disksHealth = [];
    feed.forecasts = [];
    feed.cleanup = null;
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

  it("reports a startup scan failure on the page", async () => {
    useAppStore.setState({ startupPath: "/Users/me/Downloads" });
    feed.startScan.mockRejectedValue(new Error("denied"));
    renderHome();

    const alert = await screen.findByRole("alert", undefined, {
      timeout: 3000,
    });
    expect(alert).toHaveTextContent("The scan could not be started.");
    expect(alert).toHaveTextContent("denied");
    expect(alert.closest(".page-feedback")).not.toBeNull();
  });

  it("does not start the startup scan again after a revisit", async () => {
    useAppStore.setState({ startupPath: "/Users/me/Downloads" });
    feed.startScan.mockResolvedValue({ id: "startup-scan" });
    renderHome();
    await waitFor(() => expect(feed.startScan).toHaveBeenCalledTimes(1), {
      timeout: 3000,
    });
    expect(useAppStore.getState().startupPath).toBeNull();

    cleanup();
    renderHome();
    await act(() => new Promise((resolve) => setTimeout(resolve, 900)));

    expect(feed.startScan).toHaveBeenCalledTimes(1);
  });

  it("starts a volume scan immediately", async () => {
    feed.volumes = [
      {
        ...volume("disk", "Macintosh HD", "/", 460 * GB, 380 * GB),
        is_home: true,
      },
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

  it("shows a volume that is being scanned and opens that run", async () => {
    feed.volumes = [
      {
        ...volume("disk", "Macintosh HD", "/", 460 * GB, 380 * GB),
        is_home: true,
      },
    ];
    feed.running = [
      {
        id: "running-scan",
        status: "scanning",
        roots: [{ display_path: "/" }],
        progress: { allocated: 12 * GB },
        totals: { logical: 0, allocated: 0, files: 0, dirs: 0 },
      } as unknown as ScanSummary,
    ];
    feed.startScan.mockReset();
    try {
      renderHome();
      const text = await screen.findByText(/^Scanning ·/);
      expect(text.closest("[role='status']")).not.toBeNull();
      expect(plain(text)).toContain("12 GB so far");

      await userEvent.click(
        screen.getByRole("button", {
          name: "Open the scan of Macintosh HD in progress",
        }),
      );
      expect(screen.getByTestId("location").textContent).toBe(
        "/scan/running-scan",
      );
      expect(feed.startScan).not.toHaveBeenCalled();
    } finally {
      feed.running = [];
    }
  });
});

describe("HomePage access notice", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    localStorage.clear();
    feed.history = [];
    feed.volumes = [];
    feed.disksHealth = [];
    feed.cleanup = null;
    feed.isTauri = true;
    feed.accessStatus.mockResolvedValue({
      platform: "macos",
      full_disk_access: false,
      checked_at: "2026-11-11T10:00:00Z",
      probes: [],
    });
    useAppStore.setState({ platform: "macos" });
  });

  afterEach(() => {
    useAppStore.setState({ platform: "other" });
  });

  it("warns above the start panel when macOS hides protected folders", async () => {
    renderHome();

    const banner = await screen.findByRole("region", {
      name: "DustBunny can see only part of this computer",
    });
    const start = screen.getByRole("region", { name: "Places to scan" });
    expect(
      banner.compareDocumentPosition(start) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(
      within(banner).getByRole("button", { name: "Open System Settings" }),
    ).toBeInTheDocument();
  });

  it("stays quiet when Full Disk Access is already granted", async () => {
    feed.accessStatus.mockResolvedValue({
      platform: "macos",
      full_disk_access: true,
      checked_at: "2026-11-11T10:00:00Z",
      probes: [],
    });
    renderHome();

    await screen.findByRole("region", { name: "Places to scan" });
    expect(
      screen.queryByRole("region", {
        name: "DustBunny can see only part of this computer",
      }),
    ).not.toBeInTheDocument();
  });

  it("keeps the notice off other platforms", async () => {
    useAppStore.setState({ platform: "linux" });
    renderHome();

    await screen.findByRole("region", { name: "Places to scan" });
    expect(
      screen.queryByRole("region", {
        name: "DustBunny can see only part of this computer",
      }),
    ).not.toBeInTheDocument();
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
    const start = await screen.findByRole("region", {
      name: "Places to scan",
    });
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
    feed.disksHealth = [];
    feed.forecasts = [];
    feed.cleanup = null;
    feed.isTauri = true;
    feed.startScan.mockReset();
  });

  it("shows the disk-full forecast for a filling volume", async () => {
    feed.volumes = [
      {
        ...volume("disk", "Macintosh HD", "/", 494 * GB, 405 * GB, {
          id: "disk0",
          name: "APPLE SSD AP0512R",
          index: 0,
        }),
        is_home: true,
      },
    ];
    feed.forecasts = [
      {
        volume_id: "disk",
        name: "Macintosh HD",
        mount: "/",
        total_bytes: 494 * GB,
        available_bytes: 89 * GB,
        trend: "filling",
        bytes_per_day: 2 * GB,
        days_until_full: 23,
        projected_full_at: 1_800_000_000,
        confidence: "high",
        sample_count: 168,
        span_hours: 168,
      },
    ];
    renderHome();
    const disks = await screen.findByRole("region", { name: "Disks" });
    await waitFor(() => expect(plain(disks)).toContain("Fills in ~23 days"));
    expect(disks.querySelector(".disk-forecast.is-soon")).not.toBeNull();
  });

  it("hides low-confidence forecasts", async () => {
    feed.volumes = [
      {
        ...volume("disk", "Macintosh HD", "/", 494 * GB, 405 * GB, {
          id: "disk0",
          name: "APPLE SSD AP0512R",
          index: 0,
        }),
        is_home: true,
      },
    ];
    feed.forecasts = [
      {
        volume_id: "disk",
        name: "Macintosh HD",
        mount: "/",
        total_bytes: 494 * GB,
        available_bytes: 89 * GB,
        trend: "filling",
        bytes_per_day: 2 * GB,
        days_until_full: 5,
        projected_full_at: 1_800_000_000,
        confidence: "low",
        sample_count: 2,
        span_hours: 24,
      },
    ];
    renderHome();
    const disks = await screen.findByRole("region", { name: "Disks" });
    expect(disks.querySelector(".disk-forecast")).toBeNull();
  });

  it("formats a 1-day forecast singularly", async () => {
    feed.volumes = [
      {
        ...volume("disk", "Macintosh HD", "/", 494 * GB, 405 * GB, {
          id: "disk0",
          name: "APPLE SSD AP0512R",
          index: 0,
        }),
        is_home: true,
      },
    ];
    feed.forecasts = [
      {
        volume_id: "disk",
        name: "Macintosh HD",
        mount: "/",
        total_bytes: 494 * GB,
        available_bytes: 89 * GB,
        trend: "filling",
        bytes_per_day: 2 * GB,
        days_until_full: 1,
        projected_full_at: 1_800_000_000,
        confidence: "medium",
        sample_count: 24,
        span_hours: 72,
      },
    ];
    renderHome();
    const disks = await screen.findByRole("region", { name: "Disks" });
    await waitFor(() => expect(plain(disks)).toContain("Fills in ~1 day"));
    expect(plain(disks)).not.toContain("1 days");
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
        ...volume(
          "image",
          "Screen Studio",
          "/Volumes/Screen Studio",
          1.26 * GB,
          1.04 * GB,
          {
            id: "disk4",
            name: "Disk Image",
            index: 4,
          },
        ),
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

  it("names the startup disk in words only when it has to be told apart", async () => {
    const startup = {
      ...volume("disk", "Macintosh HD", "/", 494 * GB, 405 * GB, {
        id: "disk0",
        name: "APPLE SSD AP0512R",
        index: 0,
      }),
      is_home: true,
    };
    feed.volumes = [startup];
    renderHome();
    const alone = await screen.findByRole("region", { name: "Disks" });
    await within(alone).findByText("Macintosh HD");
    expect(within(alone).queryByText("Home")).toBeNull();
    expect(plain(alone)).not.toContain("Startup disk");
    cleanup();

    feed.volumes = [
      startup,
      volume("backup", "Backup", "/Volumes/Backup", 2000 * GB, 900 * GB, {
        id: "disk2",
        name: "External SSD",
        index: 2,
      }),
    ];
    renderHome();
    const disks = await screen.findByRole("region", { name: "Disks" });
    await within(disks).findByText("Backup");
    const meta = [
      ...disks.querySelectorAll<HTMLElement>(".disk-volume-meta"),
    ].map(plain);
    expect(meta.filter((line) => line.includes("Startup disk"))).toHaveLength(
      1,
    );
    expect(meta[0]).toContain("Startup disk");
  });

  it("shows the type legend under the primary disk bar and keeps secondary rows tooltip-only", async () => {
    feed.volumes = [
      {
        ...volume("system", "Macintosh HD", "/", 500 * GB, 300 * GB, {
          id: "disk0",
          name: "APPLE SSD AP0512R",
          index: 0,
        }),
        is_home: true,
      },
      volume("backup", "Backup", "/Volumes/Backup", 500 * GB, 300 * GB, {
        id: "disk1",
        name: "External SSD",
        index: 1,
      }),
    ];
    feed.history = [
      historyEntry({
        id: "typed-run",
        created_at: "2026-11-05T10:34:00+00:00",
        roots: ["/"],
        allocated: 200 * GB,
        available: false,
        catalog: {
          dirs: [],
          files: [],
          types: [
            { file_type: "binary", bytes: 78.5 * GB, files: 4 },
            { file_type: "archive", bytes: 42.9 * GB, files: 2 },
            { file_type: "code", bytes: 28.8 * GB, files: 9 },
          ],
        },
      }),
      historyEntry({
        id: "backup-run",
        created_at: "2026-11-05T10:30:00+00:00",
        roots: ["/Volumes/Backup"],
        allocated: 200 * GB,
        available: false,
        catalog: {
          dirs: [],
          files: [],
          types: [{ file_type: "binary", bytes: 100 * GB, files: 2 }],
        },
      }),
    ];
    renderHome();

    const disks = await screen.findByRole("region", { name: "Disks" });
    await within(disks).findByText("Macintosh HD");

    const inlineLegend = disks.querySelector(
      ".disk-volume.is-primary .disk-usage-types",
    );
    expect(inlineLegend).not.toBeNull();
    const inlineLabels = Array.from(
      inlineLegend!.querySelectorAll(".disk-usage-type-label"),
    ).map((el) => el.textContent);
    expect(inlineLabels).toEqual(["Programs", "Archives", "Code", "Other"]);
    const inlineSizes = Array.from(
      inlineLegend!.querySelectorAll(".disk-usage-type-size"),
    ).map((el) => plain(el as HTMLElement));
    expect(inlineSizes).toEqual(["78.5 GB", "42.9 GB", "28.8 GB", "150 GB"]);

    const primaryTrack = disks.querySelector<HTMLElement>(
      ".disk-volume.is-primary .disk-usage-track",
    );
    expect(primaryTrack).not.toBeNull();
    expect(primaryTrack!.hasAttribute("tabindex")).toBe(false);

    const secondaryRow = disks.querySelector(".disk-volume:not(.is-primary)");
    expect(secondaryRow?.querySelector(".disk-usage-types")).toBeNull();

    const secondaryTrack =
      secondaryRow?.querySelector<HTMLElement>(".disk-usage-track");
    expect(secondaryTrack).not.toBeNull();
    fireEvent.focus(secondaryTrack as HTMLElement);

    const tip = await screen.findByRole("tooltip");
    const rows = Array.from(tip.querySelectorAll(".tooltip-legend-row"));
    const labels = rows.map(
      (row) => row.querySelector(".tooltip-legend-label")?.textContent,
    );
    const sizes = rows.map((row) =>
      plain(row.querySelector(".tooltip-legend-size") as HTMLElement),
    );
    expect(labels).toEqual(["Programs", "Other"]);
    expect(sizes).toEqual(["100 GB", "200 GB"]);
  });

  it("ignores clicks on the card body and scans only from the action button", async () => {
    feed.volumes = [
      volume("system", "Macintosh HD", "/", 500 * GB, 300 * GB, {
        id: "disk0",
        name: "APPLE SSD AP0512R",
        index: 0,
      }),
    ];
    feed.startScan.mockResolvedValue({ id: "body-scan" });
    renderHome();

    const disks = await screen.findByRole("region", { name: "Disks" });
    await userEvent.click(await within(disks).findByText("Macintosh HD"));
    expect(feed.startScan).not.toHaveBeenCalled();

    await userEvent.click(
      within(disks).getByRole("button", { name: "Scan Macintosh HD" }),
    );
    await waitFor(() =>
      expect(feed.startScan).toHaveBeenCalledWith(
        expect.objectContaining({ roots: ["/"], save: true }),
      ),
    );
    expect(feed.startScan).toHaveBeenCalledTimes(1);
  });

  it("ignores clicks on the card body and opens a recorded run from the action button", async () => {
    feed.volumes = [
      volume("system", "Macintosh HD", "/", 500 * GB, 300 * GB, {
        id: "disk0",
        name: "APPLE SSD AP0512R",
        index: 0,
      }),
    ];
    feed.history = [
      historyEntry({
        id: "volume-run",
        created_at: "2026-11-05T10:34:00+00:00",
        roots: ["/"],
        allocated: 427 * GB,
      }),
    ];
    renderHome();

    const disks = await screen.findByRole("region", { name: "Disks" });
    await userEvent.click(await within(disks).findByText("Macintosh HD"));
    expect(screen.getByTestId("location")).toHaveTextContent("/");

    await userEvent.click(
      within(disks).getByRole("button", { name: "Open Macintosh HD" }),
    );
    await waitFor(() =>
      expect(screen.getByTestId("location")).toHaveTextContent(
        "/scan/volume-run",
      ),
    );
    expect(feed.startScan).not.toHaveBeenCalled();
  });

  it("scans once when the row's own button is used", async () => {
    feed.volumes = [
      volume("system", "Macintosh HD", "/", 500 * GB, 300 * GB, {
        id: "disk0",
        name: "APPLE SSD AP0512R",
        index: 0,
      }),
    ];
    feed.startScan.mockResolvedValue({ id: "button-scan" });
    renderHome();

    const disks = await screen.findByRole("region", { name: "Disks" });
    await userEvent.click(
      await within(disks).findByRole("button", {
        name: "Scan Macintosh HD",
      }),
    );

    await waitFor(() => expect(feed.startScan).toHaveBeenCalledTimes(1));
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
    expect(
      await within(disks).findByText("APPLE SSD AP0512R"),
    ).toBeInTheDocument();
    expect(disks.querySelectorAll(".disk-card")).toHaveLength(1);
    expect(disks.querySelectorAll(".disk-volume")).toHaveLength(2);
    expect(within(disks).getByText("APPLE SSD AP0512R")).toBeInTheDocument();
    const meta = disks.querySelector(".disk-head-meta");
    expect(plain(meta as HTMLElement)).toContain("2 volumes");

    await userEvent.click(
      within(disks).getByRole("button", { name: "Scan Data" }),
    );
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

describe("HomePage disk runs", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.volumes = [
      {
        ...volume("disk", "Macintosh HD", "/", 494 * GB, 405 * GB),
        is_home: true,
      },
    ];
    feed.cleanup = null;
    feed.isTauri = true;
    feed.startScan.mockReset();
    feed.pickFolder.mockReset();
  });

  const volumeRun = (
    id: string,
    created_at: string,
    allocated: number,
    available = true,
  ) => historyEntry({ id, created_at, roots: ["/"], allocated, available });

  it("opens the volume scan already loaded instead of scanning it again", async () => {
    feed.history = [
      volumeRun("volume-run", "2026-11-05T10:34:00+00:00", 427 * GB),
    ];
    renderHome();

    await userEvent.click(
      await screen.findByRole("button", { name: "Open Macintosh HD" }),
    );

    await waitFor(() =>
      expect(screen.getByTestId("location")).toHaveTextContent(
        "/scan/volume-run",
      ),
    );
    expect(feed.startScan).not.toHaveBeenCalled();
  });

  it("scans again when the record outlived the app", async () => {
    feed.history = [
      volumeRun("volume-run", "2026-11-05T10:34:00+00:00", 427 * GB, false),
    ];
    feed.startScan.mockResolvedValue({ id: "new-run" });
    renderHome();

    await userEvent.click(
      await screen.findByRole("button", { name: "Scan Macintosh HD again" }),
    );

    await waitFor(() =>
      expect(feed.startScan).toHaveBeenCalledWith(
        expect.objectContaining({ roots: ["/"], save: true }),
      ),
    );
  });

  it("names a paused volume run but not a watcher that is off", async () => {
    feed.volumes = [
      {
        ...volume("disk", "Macintosh HD", "/", 494 * GB, 405 * GB),
        is_home: true,
      },
      volume("backup", "Backup", "/Volumes/Backup", 100 * GB, 40 * GB, {
        id: "disk9",
        name: "Backup Drive",
        index: 9,
      }),
    ];
    const paused = volumeRun("paused", "2026-11-05T10:34:00+00:00", 427 * GB);
    paused.live = { ...paused.live, enabled: true, state: "paused" };
    feed.history = [
      paused,
      historyEntry({
        id: "quiet",
        created_at: "2026-11-04T09:00:00+00:00",
        roots: ["/Volumes/Backup"],
        allocated: 40 * GB,
      }),
    ];
    renderHome();

    const rowFor = (name: string) =>
      Array.from(document.querySelectorAll<HTMLElement>(".disk-volume")).find(
        (row) => row.querySelector(".disk-volume-name")?.textContent === name,
      );
    await waitFor(() => expect(rowFor("Backup")).toBeDefined());

    expect(
      rowFor("Macintosh HD")?.querySelector(".disk-volume-run"),
    ).toHaveTextContent("Paused");
    expect(
      rowFor("Backup")?.querySelector(".disk-volume-run"),
    ).not.toHaveTextContent(/\boff\b/i);
  });

  it("keeps a volume's run off the recent list and on its disk row", async () => {
    feed.history = [
      volumeRun("volume-new", "2026-11-05T10:34:00+00:00", 427 * GB),
      volumeRun("volume-old", "2026-11-04T09:00:00+00:00", 400 * GB, false),
      scan("downloads", "2026-11-02T12:00:00+00:00", "/Users/me/Downloads", GB),
    ];
    renderHome();

    const run = await waitFor(() => {
      const line = document.querySelector(".disk-volume-run");
      expect(line).not.toBeNull();
      return line as HTMLElement;
    });
    expect(plain(run)).toMatch(/^Scanned\b/);
    // The run sits on the title line, so a scanned disk keeps an unscanned
    // disk's row height.
    expect(
      document.querySelector(".disk-volume-title .disk-volume-run"),
    ).not.toBeNull();
    expect(
      document.querySelector(".disk-volume-meta .disk-volume-run"),
    ).toBeNull();
    expect(
      document.querySelector(".disk-volume-main > .disk-volume-run"),
    ).toBeNull();

    await waitFor(() =>
      expect(document.querySelectorAll(".recent-row")).toHaveLength(1),
    );
    expect(document.querySelector(".recent-row")).toHaveTextContent(
      "/Users/me/Downloads",
    );
    expect(document.querySelector(".recent-empty")).toBeNull();
  });

  it("leaves a run of an ejected volume in recent scans", async () => {
    feed.history = [
      historyEntry({
        id: "installer",
        created_at: "2026-11-05T10:34:00+00:00",
        roots: ["/Volumes/Macky Installer"],
        allocated: 47.6 * 1000 ** 2,
        available: false,
      }),
    ];
    renderHome();

    await waitFor(() =>
      expect(document.querySelectorAll(".recent-row")).toHaveLength(1),
    );
    expect(document.querySelector(".recent-row")).toHaveTextContent(
      "/Volumes/Macky Installer",
    );
    expect(document.querySelector(".disk-volume-run")).toBeNull();
  });

  it("says where volume scans went when no folder runs exist", async () => {
    feed.history = [
      volumeRun("volume-run", "2026-11-05T10:34:00+00:00", 427 * GB),
    ];
    renderHome();

    expect(
      await screen.findByText("Drive scans show on their disk above."),
    ).toBeInTheDocument();
    expect(document.querySelectorAll(".recent-row")).toHaveLength(0);
    expect(screen.getByRole("button", { name: "History" })).toBeInTheDocument();
  });

  it("keeps the reclaimable figure on the newest run's own row", async () => {
    feed.history = [
      volumeRun("volume-new", "2026-11-05T10:34:00+00:00", 427 * GB),
      scan(
        "downloads",
        "2026-11-04T12:00:00+00:00",
        "/Users/me/Downloads",
        3 * GB,
      ),
    ];
    const cleanup: CleanupScan = {
      scan_id: "volume-new",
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
      truncated_categories: [],
    };
    const rows = await renderRecentRows(cleanup);

    expect(rows).toHaveLength(1);
    expect(plain(rows[0]!)).not.toContain("reclaimable");
  });
});

describe("HomePage recent scans", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.volumes = [];
    feed.isTauri = true;
  });

  it("titles the page Scan with no subtitle and keeps the drop hint once scans exist", async () => {
    feed.volumes = [volume("disk", "Macintosh HD", "/", 494 * GB, 403 * GB)];
    feed.history = [
      scan("downloads", "2026-10-29T12:00:00+00:00", "/Users/me/Downloads", GB),
    ];
    const section = renderHome();

    expect(
      await screen.findByRole("heading", { level: 1, name: "Scan" }),
    ).toBeInTheDocument();
    expect(section.querySelector(".page-head p")).toBeNull();
    expect(section.querySelector("footer")).toBeNull();
    expect(
      await screen.findByText(i18n.t("home.dropHint")),
    ).toBeInTheDocument();
  });

  it("names a volume inside a wider run by its volume instead of the mount path", async () => {
    feed.volumes = [volume("disk", "Macintosh HD", "/", 494 * GB, 403 * GB)];
    feed.history = [
      historyEntry({
        id: "mixed",
        created_at: "2026-11-02T21:13:00+00:00",
        roots: ["/", "/Users/me/Downloads"],
        allocated: 338 * GB,
        available: false,
      }),
    ];
    const section = renderHome();

    await waitFor(() =>
      expect(section.querySelector(".recent-root")).toHaveTextContent(
        "Macintosh HD, /Users/me/Downloads",
      ),
    );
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

  it("keeps a failed reveal on the recent row", async () => {
    feed.history = [
      scan("downloads", "2026-10-29T12:00:00+00:00", "/Users/me/Downloads", GB),
    ];
    feed.revealPath.mockRejectedValue(new Error("gone"));
    const rows = await renderRecentRows();

    fireEvent.contextMenu(rows[0]!);
    const items = await screen.findAllByRole("menuitem");
    fireEvent.click(items[1]!);

    const feedback = (await screen.findByRole("alert")).closest(
      ".row-feedback",
    );
    expect(feedback).not.toBeNull();
    expect(feedback).toHaveTextContent("That path no longer exists.");
    expect(feedback).toHaveTextContent("gone");
    expect(feedback?.previousElementSibling).toBe(rows[0]);
  });

  it("omits previous-scan deltas, issue counts, and reclaimable figures from recent rows", async () => {
    const newest = historyEntry({
      id: "newest",
      created_at: "2026-10-29T12:00:00+00:00",
      roots: ["/Users/me/Downloads"],
      allocated: 3 * GB,
      available: true,
    });
    feed.history = [
      { ...newest, coverage: { ...newest.coverage, issue_count: 2 } },
      historyEntry({
        id: "previous",
        created_at: "2026-10-28T12:00:00+00:00",
        roots: ["/Users/me/Downloads"],
        allocated: GB,
        available: false,
      }),
    ];
    feed.cleanup = {
      scan_id: "newest",
      scope: ["/Users/me/Downloads"],
      computed_at: "2026-10-29T12:00:00+00:00",
      bytes: 32 * GB,
      items: 1,
      categories: [],
      duplicates_included: false,
    };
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
      truncated_categories: [],
    };
    const rows = await renderRecentRows(cleanup);

    expect(rows).toHaveLength(1);
    expect(plain(rows[0]!)).not.toContain("previous");
    expect(plain(rows[0]!)).not.toContain("issues");
    expect(plain(rows[0]!)).not.toContain("reclaimable");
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

  it("titles a folder run by its name and keeps the path beside it", async () => {
    feed.history = [
      scan("pictures", "2026-10-29T11:00:00+00:00", "/Users/me/Pictures", GB),
    ];
    const [row] = await renderRecentRows();

    expect(row!.querySelector(".recent-root")).toHaveTextContent(/^Pictures$/);
    expect(row!.querySelector(".recent-path")).toHaveTextContent(
      "/Users/me/Pictures",
    );
    expect(row).toHaveAccessibleName(/\/Users\/me\/Pictures/);
  });

  it("lists the newest locations first up to three of them", async () => {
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

    expect(rows).toHaveLength(3);
    expect(
      rows.map((row) => row.textContent?.match(/folder-\d+/)?.[0]),
    ).toEqual(["folder-0", "folder-1", "folder-2"]);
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

describe("HomePage start panel", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.volumes = [];
    feed.disksHealth = [];
    feed.forecasts = [];
    feed.cleanup = null;
    feed.isTauri = true;
    feed.startScan.mockReset();
    feed.pickFolder.mockReset();
  });

  it("starts a scan from the home folder without opening a picker", async () => {
    feed.startScan.mockResolvedValue({ id: "home-scan" });
    renderHome();

    await userEvent.click(
      await screen.findByRole("button", { name: /Home folder/ }),
    );

    await waitFor(() =>
      expect(feed.startScan).toHaveBeenCalledWith(
        expect.objectContaining({ roots: ["/Users/me"], save: true }),
      ),
    );
    expect(feed.pickFolder).not.toHaveBeenCalled();
  });

  it("offers the folders it already knows above an empty recent list", async () => {
    renderHome();

    expect(
      await screen.findByRole("button", { name: /Downloads/ }),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole("heading", { name: /Recent folders/i }),
    ).toBeInTheDocument();
    expect(
      await screen.findByText(i18n.t("home.noScansBody"), { exact: false }),
    ).toBeInTheDocument();
    expect(document.querySelectorAll(".button.primary")).toHaveLength(0);
  });

  it("keeps the quick starts beside earlier runs", async () => {
    feed.history = [
      scan("downloads", "2026-10-29T12:00:00+00:00", "/Users/me/Downloads", GB),
    ];
    renderHome();

    expect(
      await screen.findByRole("button", { name: /Home folder/ }),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole("heading", { level: 1, name: "Scan" }),
    ).toBeInTheDocument();
  });
});

describe("HomePage S.M.A.R.T. health badges", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.volumes = [];
    feed.disksHealth = [];
    feed.cleanup = null;
    feed.isTauri = true;
  });

  it("shows verified, warning, and failing badges and omits unavailable disks", async () => {
    feed.volumes = [
      volume("v1", "Macintosh HD", "/", 500 * GB, 200 * GB, {
        id: "disk0",
        name: "Apple SSD",
        index: 1,
      }),
      volume("v2", "Work SSD", "/Volumes/Work", 1000 * GB, 600 * GB, {
        id: "disk1",
        name: "NVMe Scratch",
        index: 2,
      }),
      volume("v3", "Archive", "/Volumes/Archive", 2000 * GB, 1200 * GB, {
        id: "disk2",
        name: "Old HDD",
        index: 3,
      }),
      volume("v4", "USB Stick", "/Volumes/USB", 64 * GB, 10 * GB, {
        id: "disk3",
        name: "USB Drive",
        index: 4,
      }),
    ];
    feed.disksHealth = [
      {
        disk_id: "disk0",
        status: "verified",
        temperature_c: 36,
        wear_used_pct: 5,
        available_spare_pct: 100,
        data_written_bytes: 12_000_000_000_000,
        power_on_hours: 800,
        critical_warning: false,
        source: "iokit",
        checked_at: "2026-11-29T00:00:00Z",
      },
      {
        disk_id: "disk1",
        status: "warning",
        temperature_c: 68,
        wear_used_pct: 92,
        power_on_hours: 4200,
        critical_warning: false,
        source: "smartctl",
        checked_at: "2026-11-29T00:00:00Z",
      },
      {
        disk_id: "disk2",
        status: "failing",
        temperature_c: 55,
        wear_used_pct: 100,
        power_on_hours: 12000,
        critical_warning: true,
        source: "smartctl",
        checked_at: "2026-11-29T00:00:00Z",
      },
      {
        disk_id: "disk3",
        status: "unavailable",
        temperature_c: null,
        wear_used_pct: null,
        power_on_hours: null,
        critical_warning: false,
        source: "diskutil",
        checked_at: "2026-11-29T00:00:00Z",
      },
    ];

    renderHome();

    expect(await screen.findByText("Healthy")).toBeInTheDocument();
    expect(await screen.findByText("Health warning")).toBeInTheDocument();
    expect(await screen.findByText("Drive failing")).toBeInTheDocument();
    expect(screen.queryByText(/unavailable/i)).not.toBeInTheDocument();

    const user = userEvent.setup();
    await user.click(
      screen.getByRole("button", { name: "Healthy — view S.M.A.R.T. details" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "S.M.A.R.T. health",
    });
    expect(feed.startScan).not.toHaveBeenCalled();
    expect(within(dialog).getByText(/36.*°C/)).toBeInTheDocument();
    expect(within(dialog).getByText(/5.*% used/)).toBeInTheDocument();
    expect(within(dialog).getByText(/100%/)).toBeInTheDocument();
    expect(within(dialog).getByText(/12 TB/)).toBeInTheDocument();
    expect(within(dialog).getByText(/800.*h/)).toBeInTheDocument();
    expect(within(dialog).getByText("disk0")).toBeInTheDocument();

    const closeButtons = within(dialog).getAllByRole("button", {
      name: "Close",
    });
    await user.click(closeButtons[closeButtons.length - 1]!);
    expect(
      screen.queryByRole("dialog", { name: "S.M.A.R.T. health" }),
    ).not.toBeInTheDocument();
  });
});

describe("HomePage fill layout", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.history = [];
    feed.volumes = [];
    feed.disksHealth = [];
    feed.cleanup = null;
    feed.isTauri = true;
  });

  it("uses fill mode and keeps quick scan enriched with last-run size", async () => {
    feed.volumes = [
      {
        ...volume("disk", "Macintosh HD", "/", 500 * GB, 300 * GB),
        is_home: true,
      },
    ];
    feed.history = [
      scan("dl", "2026-11-05T10:34:00+00:00", "/Users/me/Downloads", 18 * GB),
    ];
    renderHome();

    expect(document.querySelector(".home-page.page-mode-fill")).not.toBeNull();
    expect(document.querySelector(".home-overview")).toBeNull();
    expect(document.querySelector(".home-largest")).toBeNull();
    expect(document.querySelector(".home-index-card")).toBeNull();

    const start = await screen.findByRole("region", {
      name: "Places to scan",
    });
    await waitFor(() => expect(plain(start)).toContain("18 GB"));
  });

  it("merges catalog other bytes with unaccounted space into one Other segment", async () => {
    feed.volumes = [
      {
        ...volume("system", "Macintosh HD", "/", 500 * GB, 428 * GB, {
          id: "disk0",
          name: "APPLE SSD",
          index: 0,
        }),
        is_home: true,
      },
    ];
    feed.history = [
      historyEntry({
        id: "other-run",
        created_at: "2026-11-05T10:34:00+00:00",
        roots: ["/"],
        allocated: 374 * GB,
        available: false,
        catalog: {
          dirs: [],
          files: [],
          types: [
            { file_type: "other", bytes: 213 * GB, files: 100 },
            { file_type: "binary", bytes: 94.5 * GB, files: 40 },
            { file_type: "archive", bytes: 43 * GB, files: 10 },
            { file_type: "code", bytes: 24 * GB, files: 50 },
          ],
        },
      }),
    ];
    renderHome();

    const disks = await screen.findByRole("region", { name: "Disks" });
    await within(disks).findByText("Macintosh HD");
    const labels = Array.from(
      disks.querySelectorAll(".disk-usage-type-label"),
    ).map((el) => el.textContent);
    expect(labels).toEqual(["Programs", "Archives", "Code", "Other"]);
  });
});
