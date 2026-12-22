import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { useConfirmStore } from "@/lib/confirm";
import type { HistoryEntry, LocationGrowth, VolumeInfo } from "@/lib/types";
import { GB, historyEntry } from "@/test/historyFixtures";
import ConfirmDialog from "@/components/ConfirmDialog";
import HistoryDialog from "./HistoryDialog";

const feed = vi.hoisted(() => ({
  history: [] as HistoryEntry[],
  volumes: [] as VolumeInfo[],
  growthLocations: [] as import("@/lib/types").LocationGrowth[],
  newBaselines: [] as import("@/lib/types").NewBaseline[],
  growthWait: null as Promise<void> | null,
  historyError: null as Error | null,
  running: [] as HistoryEntry[],
  deleteLocation: vi.fn(),
  revealPath: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: {
      ...actual.api,
      historyList: async () => {
        if (feed.historyError) throw feed.historyError;
        return feed.history;
      },
      volumes: async () => feed.volumes,
      growthReport: async (windowDays = 7) => {
        if (windowDays === 30 && feed.growthWait) await feed.growthWait;
        return {
          window_days: windowDays,
          locations: feed.growthLocations,
          new_baselines: feed.newBaselines,
        };
      },
      scansRunning: async () => feed.running,
      historyDeleteLocation: feed.deleteLocation,
      revealPath: feed.revealPath,
    },
  };
});

function volume(
  name: string,
  mount: string,
  total: number,
  used: number,
): VolumeInfo {
  return {
    id: mount,
    name,
    mount,
    file_system: "apfs",
    total_bytes: total,
    available_bytes: total - used,
    used_bytes: used,
    removable: false,
    network: false,
    kind: "ssd",
    is_home: mount === "/",
  };
}

function renderHistory() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <HistoryDialog open onOpenChange={() => {}} />
        <ConfirmDialog />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

/** Row links in render order; the action buttons carry no path. */
async function historyRows() {
  const links = await screen.findAllByRole("button", { name: /\/Users\/me\// });
  return links.map((link) => {
    const row = link.closest(".history-table-row");
    if (!row) throw new Error("row link outside a row");
    return row as HTMLElement;
  });
}

function twoLocations(): HistoryEntry[] {
  return [
    historyEntry({
      id: "downloads",
      created_at: "2026-10-29T12:00:00+00:00",
      roots: ["/Users/me/Downloads"],
      allocated: 3 * GB,
    }),
    historyEntry({
      id: "pictures",
      created_at: "2026-10-29T12:00:00+00:00",
      roots: ["/Users/me/Pictures"],
      allocated: 5 * GB,
    }),
  ];
}

function moreButton(row: HTMLElement): HTMLElement {
  const button = row.querySelector<HTMLElement>(
    ".history-table-actions .icon-button",
  );
  if (!button) throw new Error("row has no action menu button");
  return button;
}

/** Deltas render through formatBytes, which wraps numbers in bidi isolates. */
const plain = (element: HTMLElement) =>
  (element.textContent ?? "").replace(/[\u2066\u2069]/g, "");

describe("HistoryDialog", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    useConfirmStore.setState({ request: null, resolve: null });
    feed.history = [];
    feed.volumes = [];
    feed.growthLocations = [];
    feed.newBaselines = [];
    feed.growthWait = null;
    feed.historyError = null;
    feed.running = [];
    feed.deleteLocation.mockReset();
    feed.revealPath.mockReset();
  });

  it("shows what grew with its top folder and child", async () => {
    const growth: LocationGrowth = {
      location_key: "/Users/me",
      roots: ["/Users/me"],
      span_days: 7,
      base_scan_id: "previous",
      target_scan_id: "latest",
      base_at: "2026-12-01T00:00:00Z",
      target_at: "2026-12-08T00:00:00Z",
      base_allocated: 2 * GB,
      target_allocated: 10 * GB,
      delta: 8 * GB,
      folders_recorded: true,
      folders: [
        {
          path: "/Users/me/Library/Caches",
          name: "Caches",
          base_allocated: GB,
          target_allocated: 7 * GB,
          delta: 6 * GB,
          at_least: false,
          points: [
            { at: "2026-12-01T00:00:00Z", allocated: GB },
            { at: "2026-12-08T00:00:00Z", allocated: 7 * GB },
          ],
          top_child: {
            path: "/Users/me/Library/Caches/com.foo.app",
            name: "com.foo.app",
            delta: 5 * GB,
            allocated: 6 * GB,
            at_least: true,
          },
        },
      ],
    };
    feed.history = [
      historyEntry({
        id: "latest",
        created_at: "2026-12-08T00:00:00Z",
        roots: ["/Users/me"],
        allocated: 10 * GB,
      }),
    ];
    feed.growthLocations = [growth];
    renderHistory();

    fireEvent.click(await screen.findByRole("button", { name: "What grew?" }));
    expect(
      await screen.findByRole("region", { name: "What grew?" }),
    ).toBeInTheDocument();
    expect(
      await screen.findByText("/Users/me/Library/Caches"),
    ).toBeInTheDocument();
    const body = plain(document.body);
    expect(body).toContain("including com.foo.app (at least +5 GB)");
    expect(body).toContain("+8 GB");
    expect(body).toContain("over 7 days");
  });

  it("keeps the current list on screen while another window loads", async () => {
    const growth: LocationGrowth = {
      location_key: "/Users/me",
      roots: ["/Users/me"],
      span_days: 7,
      base_scan_id: "previous",
      target_scan_id: "latest",
      base_at: "2026-12-01T00:00:00Z",
      target_at: "2026-12-08T00:00:00Z",
      base_allocated: 2 * GB,
      target_allocated: 10 * GB,
      delta: 8 * GB,
      folders_recorded: true,
      folders: [
        {
          path: "/Users/me/Library/Caches",
          name: "Caches",
          base_allocated: GB,
          target_allocated: 7 * GB,
          delta: 6 * GB,
          at_least: false,
          points: [],
          top_child: null,
        },
      ],
    };
    feed.history = [
      historyEntry({
        id: "latest",
        created_at: "2026-12-08T00:00:00Z",
        roots: ["/Users/me"],
        allocated: 10 * GB,
      }),
    ];
    feed.growthLocations = [growth];
    renderHistory();
    fireEvent.click(await screen.findByRole("button", { name: "What grew?" }));
    expect(
      await screen.findByText("/Users/me/Library/Caches"),
    ).toBeInTheDocument();

    let release: () => void = () => {};
    feed.growthWait = new Promise<void>((resolve) => {
      release = resolve;
    });
    feed.growthLocations = [];
    fireEvent.click(screen.getByRole("button", { name: "30 days" }));
    expect(screen.getByText("/Users/me/Library/Caches")).toBeInTheDocument();
    expect(
      screen.queryByText("No location grew in the last 30 days."),
    ).not.toBeInTheDocument();

    release();
    expect(
      await screen.findByText("No location grew in the last 30 days."),
    ).toBeInTheDocument();
  });

  it("explains a fresh start instead of claiming nothing grew", async () => {
    feed.history = twoLocations();
    feed.newBaselines = [
      {
        location_key: "/Users/me",
        roots: ["/Users/me"],
        at: "2026-12-08T00:00:00Z",
        reason: "access",
      },
    ];
    renderHistory();
    fireEvent.click(await screen.findByRole("button", { name: "What grew?" }));
    expect(
      await screen.findByText(/could read different folders than before/),
    ).toBeInTheDocument();
    expect(screen.queryByText(/No location grew/)).not.toBeInTheDocument();
  });

  it("says when no location grew in the window", async () => {
    feed.history = twoLocations();
    renderHistory();
    await screen.findAllByRole("button", { name: /\/Users\/me\// });

    fireEvent.click(screen.getByRole("button", { name: "What grew?" }));
    expect(
      await screen.findByText("No location grew in the last 7 days."),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "30 days" }));
    expect(
      await screen.findByText("No location grew in the last 30 days."),
    ).toBeInTheDocument();
  });

  it("names a whole-volume record by its volume instead of its mount", async () => {
    feed.volumes = [volume("Macintosh HD", "/", 494 * GB, 403 * GB)];
    feed.history = [
      historyEntry({
        id: "disk",
        created_at: "2026-11-02T21:13:00+00:00",
        roots: ["/"],
        allocated: 338 * GB,
        available: false,
      }),
    ];
    renderHistory();

    const shown = await screen.findByText("Macintosh HD");
    expect(shown.closest(".history-table-row")).not.toHaveTextContent("/");
  });

  it("leaves the table header out while no location has a saved run", async () => {
    renderHistory();

    expect(await screen.findByText("No saved scans yet.")).toBeInTheDocument();
    expect(screen.queryByText("Location")).not.toBeInTheDocument();
    expect(screen.queryByText("Size")).not.toBeInTheDocument();
    expect(screen.queryByText("Since last scan")).not.toBeInTheDocument();
    expect(screen.queryByText("State")).not.toBeInTheDocument();
  });

  it("shows one row per location with its latest run and no compare bar", async () => {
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
    const rows = await historyRows();

    expect(rows).toHaveLength(2);
    expect(screen.getByText("Location")).toBeInTheDocument();
    expect(rows[0]).toHaveTextContent("/Users/me/Downloads");
    expect(rows[0]).toHaveTextContent("3 GB");
    // The delta is against this location's previous run, not another location.
    expect(plain(rows[0]!)).toContain("+1 GB");
    expect(rows[1]).toHaveTextContent("/Users/me/Pictures");
    expect(rows[1]).not.toHaveTextContent("+");

    const counts = screen.getByText(/locations ·/);
    expect(plain(counts)).toContain(
      i18n.t("history.counts", { locations: "2", runs: "3" }),
    );
    expect(
      screen.queryByRole("button", { name: "Compare" }),
    ).not.toBeInTheDocument();
  });

  it("names the watcher's state and keeps one mark per row", async () => {
    const paused = historyEntry({
      id: "paused",
      created_at: "2026-10-29T12:00:00+00:00",
      roots: ["/Users/me/Downloads"],
    });
    paused.live = { ...paused.live, enabled: true, state: "paused" };
    const watching = historyEntry({
      id: "watching",
      created_at: "2026-10-29T11:00:00+00:00",
      roots: ["/Users/me/Pictures"],
    });
    watching.live = { ...watching.live, enabled: true, state: "watching" };
    const recordOnly = historyEntry({
      id: "record",
      created_at: "2026-10-29T10:00:00+00:00",
      roots: ["/Users/me/Documents"],
      available: false,
    });
    recordOnly.live = { ...recordOnly.live, enabled: true, state: "watching" };
    feed.history = [paused, watching, recordOnly];
    renderHistory();
    const rows = await historyRows();

    expect(within(rows[0]!).getByText("Paused")).toBeInTheDocument();
    expect(rows[0]!.querySelector(".live-dot")).toBeNull();
    expect(within(rows[1]!).getByText("Live")).toBeInTheDocument();
    expect(rows[1]!.querySelectorAll(".live-dot")).toHaveLength(1);
    expect(
      rows[2]!.querySelector(".history-table-state"),
    ).toBeEmptyDOMElement();
    expect(rows[2]).not.toHaveTextContent("Summary only");
    expect(
      within(rows[2]!).getAllByRole("button", { name: /^Scan again/ }).length,
    ).toBeGreaterThan(0);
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
    const rows = await historyRows();

    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent("/Users/me/Notes");
    expect(plain(rows[0]!)).toContain("+2 GB");
    expect(rows[1]).toHaveTextContent("/Users/me/Media");
    expect(rows[1]).not.toHaveTextContent("+");
  });

  it("gives the row menu and the context menu the same items", async () => {
    feed.history = twoLocations();
    renderHistory();
    const rows = await historyRows();

    fireEvent.contextMenu(rows[0]!);
    const contextItems = (await screen.findAllByRole("menuitem")).map(
      (item) => item.textContent,
    );
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() =>
      expect(screen.queryByRole("menu")).not.toBeInTheDocument(),
    );

    fireEvent.pointerDown(moreButton(rows[0]!), { button: 0 });
    const rowItems = (await screen.findAllByRole("menuitem")).map(
      (item) => item.textContent,
    );

    expect(rowItems.length).toBeGreaterThan(1);
    expect(rowItems).toEqual(contextItems);
  });

  it("closes the context menu when a row menu opens", async () => {
    feed.history = twoLocations();
    renderHistory();
    const rows = await historyRows();

    fireEvent.contextMenu(rows[0]!);
    await screen.findByRole("menu");
    fireEvent.pointerDown(moreButton(rows[1]!), { button: 0 });

    await waitFor(() => expect(screen.getAllByRole("menu")).toHaveLength(1));
    expect(rows[0]).toHaveAttribute("data-state", "closed");
  });

  it("closes a row menu when the context menu opens", async () => {
    feed.history = twoLocations();
    renderHistory();
    const rows = await historyRows();
    const more = moreButton(rows[1]!);

    fireEvent.pointerDown(more, { button: 0 });
    await screen.findByRole("menu");
    fireEvent.contextMenu(rows[0]!);

    await waitFor(() => expect(screen.getAllByRole("menu")).toHaveLength(1));
    expect(more).toHaveAttribute("data-state", "closed");
  });

  it("names a history load failure instead of showing an empty history", async () => {
    feed.historyError = new Error("disk offline");
    renderHistory();

    expect(
      await screen.findByText("History could not be loaded."),
    ).toBeInTheDocument();
    expect(screen.getByText("disk offline")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Try again" }),
    ).toBeInTheDocument();
  });

  it("offers location actions only, never one run's pin, tree or deletion", async () => {
    feed.history = twoLocations();
    renderHistory();
    const rows = await historyRows();

    fireEvent.pointerDown(moreButton(rows[0]!), { button: 0 });
    await screen.findByRole("menuitem", { name: "Delete location" });
    const labels = screen
      .getAllByRole("menuitem")
      .map((item) => item.textContent);
    expect(labels).not.toContain("Pin");
    expect(labels).not.toContain("Keep tree for exact diff");
    expect(labels).not.toContain("Delete scan");
  });

  it("deletes every run of a location after confirming, naming the count and pins", async () => {
    feed.history = [
      ...twoLocations(),
      {
        ...historyEntry({
          id: "downloads-old",
          created_at: "2026-10-20T12:00:00+00:00",
          roots: ["/Users/me/Downloads/"],
          allocated: 2 * GB,
        }),
        pinned: true,
      },
    ];
    feed.deleteLocation.mockResolvedValue(2);
    renderHistory();
    const rows = await historyRows();
    const downloads = rows.find((row) =>
      row.textContent?.includes("/Users/me/Downloads"),
    )!;
    const more = moreButton(downloads);
    more.focus();

    fireEvent.pointerDown(more, { button: 0 });
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Delete location" }),
    );
    const dialog = await screen.findByRole("alertdialog");
    expect(plain(dialog)).toContain(
      "This removes all 2 scans of /Users/me/Downloads from history. That includes 1 pinned scan. The files on disk are not affected.",
    );

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await waitFor(() =>
      expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument(),
    );
    expect(feed.deleteLocation).not.toHaveBeenCalled();
    expect(more).toHaveFocus();

    fireEvent.pointerDown(more, { button: 0 });
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Delete location" }),
    );
    await screen.findByRole("alertdialog");
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() =>
      expect(feed.deleteLocation).toHaveBeenCalledWith(["/Users/me/Downloads"]),
    );
  });

  it("keeps a location that is being scanned", async () => {
    feed.history = twoLocations();
    feed.running = [
      historyEntry({
        id: "scanning-now",
        created_at: "2026-10-30T12:00:00+00:00",
        roots: ["/Users/me/Pictures"],
      }),
    ];
    renderHistory();
    const rows = await historyRows();
    const pictures = rows.find((row) =>
      row.textContent?.includes("/Users/me/Pictures"),
    )!;

    await waitFor(async () => {
      fireEvent.contextMenu(pictures);
      const item = await screen.findByRole("menuitem", {
        name: "Delete location",
      });
      expect(item).toHaveAttribute("data-disabled");
    });
  });

  it("reports a failed reveal on the row's own line", async () => {
    feed.history = twoLocations();
    feed.revealPath.mockRejectedValue(new Error("gone"));
    renderHistory();
    const rows = await historyRows();

    fireEvent.contextMenu(rows[0]!);
    const items = await screen.findAllByRole("menuitem");
    fireEvent.click(items[1]!);

    const message = await screen.findByText("gone");
    const feedback = message.closest(".row-feedback");
    expect(feedback).not.toBeNull();
    expect(feedback?.previousElementSibling).toBe(rows[0]);
    expect(feedback).toHaveTextContent("That path no longer exists.");
  });
});
