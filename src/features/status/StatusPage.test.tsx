import {
  onlineManager,
  QueryClient,
  QueryClientProvider,
} from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { LiveStatus, StorageStatus } from "@/lib/types";
import StatusPage from "./StatusPage";
import { liveInterval } from "./useSystemStatus";

const apiMock = vi.hoisted(() => ({
  systemStatusLive: vi.fn(),
  systemStatusStorage: vi.fn(),
  systemStatusRelease: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: { ...actual.api, ...apiMock },
  };
});

const live: LiveStatus = {
  processor: {
    state: "ready",
    value: { usage: 0.24, cores: 10, name: "Apple M1 Pro" },
  },
  memory: {
    state: "ready",
    value: {
      used_bytes: 12 * 1024 ** 3,
      total_bytes: 16 * 1024 ** 3,
      swap_used_bytes: 0,
    },
  },
  network: {
    state: "ready",
    value: { received_per_second: 2_000_000, sent_per_second: 40 },
  },
  uptime_seconds: 5 * 86_400 + 7 * 3_600,
  graphics: null,
  temperature: null,
  fans: null,
  processes: {
    state: "ready",
    value: {
      entries: [
        {
          name: "Google Chrome",
          usage: 0.178,
          memory_bytes: 2 * 1024 ** 3,
          process_count: 21,
        },
      ],
      partial: false,
    },
  },
  problems: [],
};

const storage: StorageStatus = {
  disk: {
    state: "ready",
    value: {
      volume_id: "home",
      name: "Macintosh HD",
      available_bytes: 200e9,
      total_bytes: 500e9,
    },
  },
  battery: null,
  problems: [],
};

function renderPage(
  nextLive: LiveStatus | null = live,
  nextStorage: StorageStatus | null = storage,
) {
  apiMock.systemStatusLive.mockResolvedValue(nextLive);
  apiMock.systemStatusStorage.mockResolvedValue(nextStorage);
  return render(
    <QueryClientProvider client={new QueryClient()}>
      <MemoryRouter initialEntries={["/status"]}>
        <Routes>
          <Route path="/status" element={<StatusPage />} />
          <Route path="/cleanup" element={<p>cleanup page</p>} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

const card = (name: string) => screen.findByRole("region", { name });

describe("StatusPage", () => {
  beforeEach(async () => {
    vi.clearAllMocks();
    apiMock.systemStatusRelease.mockResolvedValue(undefined);
    await i18n.changeLanguage("en");
  });

  afterEach(() => onlineManager.setOnline(true));

  it("keeps measuring while the computer is offline", async () => {
    onlineManager.setOnline(false);
    renderPage();
    expect(await card("Processor")).toHaveTextContent("24%");
    expect(await card("Disk space")).toHaveTextContent("200 GB");
  });

  it("keeps the disk card while its reading is pending or failed", async () => {
    const first = renderPage(live, null);
    expect(await card("Disk space")).toHaveTextContent("Measuring…");
    first.unmount();

    apiMock.systemStatusStorage.mockRejectedValue(new Error("no access"));
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter>
          <StatusPage />
        </MemoryRouter>
      </QueryClientProvider>,
    );
    await waitFor(() =>
      expect(
        screen.getByRole("region", { name: "Disk space" }),
      ).toHaveTextContent("Unavailable"),
    );
  });

  it("marks only the volume that is low, not one with the same name", async () => {
    const low = (volume_id: string): StorageStatus => ({
      ...storage,
      problems: [
        {
          kind: "low_disk",
          volume_id,
          name: "Macintosh HD",
          available_bytes: 5e9,
        },
      ],
    });
    const other = renderPage(live, low("external"));
    const meter = async () =>
      (await within(await card("Disk space")).findByRole("meter")).outerHTML;
    const normal = await meter();
    other.unmount();
    renderPage(live, low("home"));
    expect(await meter()).not.toBe(normal);
  });

  it("closes the sensors when the page is left or hidden", async () => {
    const page = renderPage();
    await card("Processor");
    const session = apiMock.systemStatusLive.mock.calls[0]![0] as string;
    const visibility = vi
      .spyOn(document, "visibilityState", "get")
      .mockReturnValue("hidden");
    document.dispatchEvent(new Event("visibilitychange"));
    expect(apiMock.systemStatusRelease).toHaveBeenCalledTimes(1);
    visibility.mockRestore();
    page.unmount();
    expect(apiMock.systemStatusRelease).toHaveBeenCalledTimes(2);
    expect(apiMock.systemStatusRelease).toHaveBeenLastCalledWith(session);
  });

  it("shows the core readings and leaves out hardware that is absent", async () => {
    renderPage();
    expect(await card("Processor")).toHaveTextContent("24%");
    expect(await card("Memory")).toHaveTextContent("12 GB");
    expect(await card("Disk space")).toHaveTextContent("200 GB");
    expect(await card("Network activity")).toHaveTextContent("<1 KB/s");
    for (const name of ["Battery", "Graphics", "Fans"]) {
      expect(screen.queryByRole("region", { name })).toBeNull();
    }
    expect(screen.getByText(/Running for 5 days, 7 hours/)).toBeVisible();
    expect(
      screen.getByText("No problems found in these readings."),
    ).toBeVisible();
  });

  it("keeps a card whose reading failed and never shows a false zero", async () => {
    renderPage({
      ...live,
      processor: { state: "measuring" },
      memory: { state: "unavailable" },
      graphics: { state: "unavailable" },
    });
    const processor = await card("Processor");
    expect(processor).toHaveTextContent("Measuring…");
    expect(processor).not.toHaveTextContent("0%");
    expect(within(processor).queryByRole("meter")).toBeNull();
    expect(await card("Memory")).toHaveTextContent("Unavailable");
    expect(await card("Graphics")).toHaveTextContent("Unavailable");
    expect(screen.queryByText(/No problems found/)).toBeNull();
  });

  it("shows a stopped fan as a reading", async () => {
    renderPage({
      ...live,
      fans: {
        state: "ready",
        value: [
          { rpm: 0, max_rpm: 4296 },
          { rpm: 0, max_rpm: null },
        ],
      },
    });
    const fans = await card("Fans");
    expect(fans).toHaveTextContent(/0.* RPM/);
    expect(fans).toHaveTextContent(/All .*2.* fans are stopped/);
  });

  it("names the graphics temperature when the processor has none", async () => {
    renderPage({
      ...live,
      temperature: {
        processor: null,
        graphics: { state: "ready", value: 51.6 },
      },
    });
    expect(await card("Graphics temperature")).toHaveTextContent("52°C");
    expect(
      screen.queryByRole("region", { name: "Processor temperature" }),
    ).toBeNull();
  });

  it("puts a low disk first and leads to Cleanup", async () => {
    renderPage(
      { ...live, problems: [{ kind: "busy_processor", usage: 0.97 }] },
      {
        ...storage,
        problems: [
          {
            kind: "low_disk",
            volume_id: "home",
            name: "Macintosh HD",
            available_bytes: 15e9,
          },
        ],
      },
    );
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Macintosh HD is low on space. 1 more problem.",
    );
    expect(
      screen.getByText(/Only .*15 GB.* left on Macintosh HD/),
    ).toBeVisible();
    await userEvent.click(screen.getByRole("button", { name: "Open Cleanup" }));
    expect(screen.getByText("cleanup page")).toBeVisible();
  });

  it("lists apps in a table that is not clickable", async () => {
    renderPage();
    const table = await screen.findByRole("table", { name: "Busiest apps" });
    const row = within(table).getByRole("row", { name: /Google Chrome/ });
    expect(row).toHaveTextContent(/21.* processes/);
    expect(row).toHaveTextContent("17.8%");
    expect(within(table).queryByRole("button")).toBeNull();
  });

  it("offers a retry when the first reading fails", async () => {
    apiMock.systemStatusLive.mockRejectedValueOnce(new Error("no access"));
    apiMock.systemStatusStorage.mockResolvedValue(storage);
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter>
          <StatusPage />
        </MemoryRouter>
      </QueryClientProvider>,
    );
    const retry = await screen.findByRole("button", { name: "Try again" });
    apiMock.systemStatusLive.mockResolvedValue(live);
    await userEvent.click(retry);
    await waitFor(() =>
      expect(screen.getByRole("region", { name: "Processor" })).toBeVisible(),
    );
  });

  it("asks again soon only while rates wait for a second sample", () => {
    expect(liveInterval({ ...live, processor: { state: "measuring" } })).toBe(
      500,
    );
    expect(liveInterval(live)).toBe(2_000);
    expect(liveInterval(null)).toBe(2_000);
  });
});
