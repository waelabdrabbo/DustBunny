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
import ConfirmDialog from "@/components/ConfirmDialog";
import type { LiveStatus, StorageStatus } from "@/lib/types";
import StatusPage from "./StatusPage";
import { liveInterval, mergeLiveStatus } from "./useSystemStatus";

const apiMock = vi.hoisted(() => ({
  systemStatusLive: vi.fn(),
  systemStatusStorage: vi.fn(),
  systemStatusRelease: vi.fn(),
  systemStatusAppIcon: vi.fn(),
  systemStatusTerminate: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: { ...actual.api, ...apiMock },
  };
});

const chromeEntry = {
  pid: 4120,
  name: "Google Chrome",
  app_path: "/Applications/Google Chrome.app",
  exe_path: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  usage: 0.178,
  memory_bytes: 2 * 1024 ** 3,
  power_impact: 42.5,
  disk_read_bytes_per_sec: 120_000,
  disk_write_bytes_per_sec: 45_000,
  process_count: 21,
  children: [
    {
      pid: 4120,
      name: "Google Chrome",
      usage: 0.1,
      memory_bytes: 1024 ** 3,
      exe_path: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    },
    {
      pid: 4128,
      name: "Google Chrome Helper",
      usage: 0.078,
      memory_bytes: 1024 ** 3,
      exe_path:
        "/Applications/Google Chrome.app/Contents/Frameworks/Helper.app/Contents/MacOS/Helper",
    },
  ],
};

const dockerEntry = {
  pid: 7801,
  name: "Docker Desktop",
  app_path: "/Applications/Docker.app",
  exe_path: "/Applications/Docker.app/Contents/MacOS/Docker",
  usage: 0.012,
  memory_bytes: 4 * 1024 ** 3,
  power_impact: 8.4,
  disk_read_bytes_per_sec: 0,
  disk_write_bytes_per_sec: 0,
  process_count: 6,
  children: [
    {
      pid: 7801,
      name: "Docker",
      usage: 0.012,
      memory_bytes: 4 * 1024 ** 3,
      exe_path: "/Applications/Docker.app/Contents/MacOS/Docker",
    },
  ],
};

const live: LiveStatus = {
  processor: {
    state: "ready",
    value: {
      usage: 0.24,
      cores: 10,
      physical_cores: 10,
      per_core: [0.4, 0.3, 0.2, 0.2, 0.2, 0.2, 0.2, 0.2, 0.3, 0.2],
      frequency_mhz: 3228,
      load_average: [2.41, 1.85, 1.62],
      name: "Apple M1 Pro",
    },
  },
  memory: {
    state: "ready",
    value: {
      used_bytes: 12 * 1024 ** 3,
      available_bytes: 4 * 1024 ** 3,
      free_bytes: 2 * 1024 ** 3,
      total_bytes: 16 * 1024 ** 3,
      swap_used_bytes: 0,
      swap_total_bytes: 0,
      pressure: "normal",
    },
  },
  network: {
    state: "ready",
    value: {
      received_per_second: 2_000_000,
      sent_per_second: 40,
      total_received_bytes: 5 * 1024 ** 3,
      total_sent_bytes: 1 * 1024 ** 3,
      active_interface: "en0",
      connection_kind: "wifi",
      ipv4: "192.168.1.10",
      proxy: null,
    },
  },
  uptime_seconds: 5 * 86_400 + 7 * 3_600,
  system_info: {
    os_version: "macOS 27.2.1",
    model_identifier: "MacBookPro18,1",
    host_name: "MacBook-Pro.local",
    gpu_name: "Apple M1 Pro",
    gpu_cores: 16,
  },
  graphics: null,
  temperature: null,
  fans: null,
  processes: {
    state: "ready",
    value: {
      entries: [chromeEntry],
      by_memory: [dockerEntry],
      by_power: [chromeEntry, dockerEntry],
      total_apps: 2,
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
      mount: "/",
      file_system: "apfs",
      kind: "ssd",
      available_bytes: 200e9,
      total_bytes: 500e9,
      purgeable_bytes: 12e9,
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
        <ConfirmDialog />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

const card = (name: string) => screen.findByRole("region", { name });

describe("StatusPage", () => {
  beforeEach(async () => {
    vi.clearAllMocks();
    apiMock.systemStatusRelease.mockResolvedValue(undefined);
    apiMock.systemStatusAppIcon.mockResolvedValue(null);
    apiMock.systemStatusTerminate.mockResolvedValue(2);
    await i18n.changeLanguage("en");
  });

  afterEach(() => onlineManager.setOnline(true));

  it("shows a skeleton layout while the first sample is pending", () => {
    apiMock.systemStatusLive.mockReturnValue(new Promise(() => {}));
    apiMock.systemStatusStorage.mockReturnValue(new Promise(() => {}));
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter>
          <StatusPage />
        </MemoryRouter>
      </QueryClientProvider>,
    );
    expect(document.querySelector(".status-skeleton")).not.toBeNull();
    expect(
      document.querySelectorAll(".status-skeleton .status-card").length,
    ).toBe(8);
    expect(screen.getByRole("status")).toHaveTextContent("Measuring…");
  });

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
    expect(
      document.querySelector(".status-page.page-mode-fill"),
    ).not.toBeNull();
    expect(await card("Memory")).toHaveTextContent("12 GB");
    expect(await card("Disk space")).toHaveTextContent("200 GB");
    expect(await card("Network activity")).toHaveTextContent("<1 KB/s");
    for (const name of ["Battery", "Graphics", "Fans"]) {
      expect(screen.queryByRole("region", { name })).toBeNull();
    }
    expect(
      screen.getAllByText(/Running for 5 days, 7 hours/).length,
    ).toBeGreaterThan(0);
    expect(screen.queryByRole("button", { name: "Open Cleanup" })).toBeNull();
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

  it("shows a System health card instead of a standalone temperature card", async () => {
    renderPage({
      ...live,
      graphics: { state: "ready", value: 0.42 },
      temperature: {
        processor: { state: "ready", value: 47.2 },
        graphics: { state: "ready", value: 51.6 },
      },
    });
    const health = await card("System health");
    expect(health).toHaveTextContent(/100.*Excellent/);
    expect(health).toHaveTextContent("M1 Pro");
    expect(await card("Processor")).toHaveTextContent("47°C");
    const gpu = await card("Graphics");
    expect(gpu).toHaveTextContent("52°C");
    expect(gpu).toHaveTextContent(/Apple M1 Pro.*16.* cores/);
    expect(await card("Network activity")).toHaveTextContent("Wi-Fi");
    expect(
      screen.queryByRole("region", { name: "Processor temperature" }),
    ).toBeNull();
    expect(
      screen.queryByRole("region", { name: "Graphics temperature" }),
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
    const diskCard = await card("Disk space");
    expect(screen.getByRole("status")).toHaveTextContent(
      "Macintosh HD is low on space. 1 more problem.",
    );
    expect(
      screen.getAllByText(/Only .*15 GB.* left on Macintosh HD/).length,
    ).toBeGreaterThan(0);
    await userEvent.click(
      within(diskCard).getByRole("button", { name: "Open Cleanup" }),
    );
    expect(screen.getByText("cleanup page")).toBeVisible();
  });

  it("lists apps with PID and PWR and opens process details on click", async () => {
    renderPage();
    const table = await screen.findByRole("table", { name: "Busiest apps" });
    const row = within(table).getByRole("row", { name: /Google Chrome/ });
    expect(row).toHaveTextContent(/21.* processes/);
    expect(row).toHaveTextContent("4120");
    expect(row).toHaveTextContent("17.8%");
    expect(row).toHaveTextContent("42.5");

    await userEvent.click(
      within(row).getByRole("button", { name: /Google Chrome/ }),
    );
    const dialog = await screen.findByRole("dialog", { name: "Google Chrome" });
    expect(dialog).toHaveTextContent("/Applications/Google Chrome.app");
    expect(dialog).toHaveTextContent("Google Chrome Helper");
    expect(dialog).toHaveTextContent("4128");
  });

  it("terminates or force quits an app from its detail dialog", async () => {
    renderPage();
    const table = await screen.findByRole("table", { name: "Busiest apps" });
    await userEvent.click(
      within(table).getByRole("button", { name: /Google Chrome/ }),
    );
    const dialog = await screen.findByRole("dialog", { name: "Google Chrome" });
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Terminate" }),
    );
    await waitFor(() =>
      expect(apiMock.systemStatusTerminate).toHaveBeenCalledWith(
        [4120, 4128],
        false,
      ),
    );

    await userEvent.click(
      within(table).getByRole("button", { name: /Google Chrome/ }),
    );
    const reopened = await screen.findByRole("dialog", {
      name: "Google Chrome",
    });
    await userEvent.click(
      within(reopened).getByRole("button", { name: "Force quit" }),
    );
    const confirm = await screen.findByRole("alertdialog");
    await userEvent.click(
      within(confirm).getByRole("button", { name: "Force quit" }),
    );
    await waitFor(() =>
      expect(apiMock.systemStatusTerminate).toHaveBeenCalledWith(
        [4120, 4128],
        true,
      ),
    );
  });

  it("filters apps with the search field", async () => {
    renderPage({
      ...live,
      processes: {
        state: "ready",
        value: {
          entries: [chromeEntry, dockerEntry],
          by_memory: [dockerEntry, chromeEntry],
          by_power: [chromeEntry, dockerEntry],
          total_apps: 2,
          partial: false,
        },
      },
    });
    const search = await screen.findByRole("textbox", { name: "Search apps" });
    await userEvent.type(search, "docker");
    const table = screen.getByRole("table", { name: "Busiest apps" });
    expect(table).toHaveTextContent("Docker Desktop");
    expect(table).not.toHaveTextContent("Google Chrome");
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

  it("keeps the last ready readings instead of flashing Measuring during refresh", () => {
    const resetSample: LiveStatus = {
      ...live,
      processor: { state: "measuring" },
      network: { state: "measuring" },
      processes: { state: "measuring" },
    };
    const merged = mergeLiveStatus(live, resetSample);
    expect(merged.processor).toEqual(live.processor);
    expect(merged.network).toEqual(live.network);
    expect(merged.processes).toEqual(live.processes);
  });

  it("shows swap memory, volume name, battery health badge, and fan meter", async () => {
    renderPage(
      {
        ...live,
        memory: {
          state: "ready",
          value: {
            used_bytes: 12 * 1024 ** 3,
            available_bytes: 4 * 1024 ** 3,
            free_bytes: 2 * 1024 ** 3,
            total_bytes: 16 * 1024 ** 3,
            swap_used_bytes: 2 * 1024 ** 3,
            swap_total_bytes: 4 * 1024 ** 3,
            pressure: "elevated",
          },
        },
        fans: {
          state: "ready",
          value: [{ rpm: 2148, max_rpm: 4296 }],
        },
      },
      {
        ...storage,
        battery: {
          state: "ready",
          value: {
            level: 1,
            state: "plugged_in",
            cycle_count: 445,
            health: 0.84,
            full_charge_mah: 7241,
            design_capacity_mah: 8620,
            temperature_c: 32,
            voltage_v: 27.88,
            amperage_a: 0.5,
            power_watts: 15.7,
            adapter_watts: 140,
            time_remaining_minutes: null,
          },
        },
      },
    );
    expect(await card("Memory")).toHaveTextContent(/2 GB.* swap/);
    expect(await card("Disk space")).toHaveTextContent("Macintosh HD");
    const battery = await card("Battery");
    expect(battery).toHaveTextContent(/84%.* health/);
    expect(battery).toHaveTextContent(/140.* W/);
    const fanMeter = within(await card("Fans")).getByRole("meter");
    expect(fanMeter).toHaveAttribute("aria-valuenow", "50");
  });

  it("applies warning tone to busy processor, low memory, and low battery", async () => {
    renderPage(
      {
        ...live,
        problems: [
          { kind: "busy_processor", usage: 0.96 },
          { kind: "low_memory", available_bytes: 512 * 1024 ** 2 },
        ],
      },
      {
        ...storage,
        battery: {
          state: "ready",
          value: {
            level: 0.15,
            state: "discharging",
            cycle_count: 120,
            health: null,
            full_charge_mah: null,
            design_capacity_mah: null,
            temperature_c: null,
            voltage_v: null,
            amperage_a: null,
            power_watts: null,
            adapter_watts: null,
            time_remaining_minutes: 35,
          },
        },
      },
    );
    for (const name of ["Processor", "Memory", "Battery"]) {
      const meter = within(await card(name)).getByRole("meter");
      expect(meter.querySelector("[data-tone='warning']")).not.toBeNull();
    }
    expect(await card("System health")).toHaveTextContent(
      "The processor has been very busy for a while.",
    );
    expect(screen.getByRole("status")).toHaveTextContent(
      "The processor has been very busy for a while. 1 more problem.",
    );
  });

  it("switches busiest apps between processor, memory, and power rankings", async () => {
    renderPage();
    const table = await screen.findByRole("table", { name: "Busiest apps" });
    expect(table).toHaveTextContent("Google Chrome");
    expect(table).not.toHaveTextContent("Docker Desktop");

    const sortGroup = screen.getByRole("group", { name: "Sort busiest apps" });
    await userEvent.click(
      within(sortGroup).getByRole("button", { name: "Memory" }),
    );
    expect(table).toHaveTextContent("Docker Desktop");
    expect(table).not.toHaveTextContent("Google Chrome");

    await userEvent.click(
      within(sortGroup).getByRole("button", { name: "PWR" }),
    );
    expect(table).toHaveTextContent("Google Chrome");
    expect(table).toHaveTextContent("Docker Desktop");
  });

  it("pauses and resumes live updates and releases sensors while paused", async () => {
    renderPage();
    const toggle = await screen.findByRole("button", { name: "Live" });
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    const callsBeforePause = apiMock.systemStatusLive.mock.calls.length;

    await userEvent.click(toggle);
    expect(toggle).toHaveTextContent("Paused");
    expect(toggle).toHaveAttribute("aria-pressed", "true");
    expect(apiMock.systemStatusRelease).toHaveBeenCalledTimes(1);

    await userEvent.click(toggle);
    expect(toggle).toHaveTextContent("Live");
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    await waitFor(() =>
      expect(apiMock.systemStatusLive.mock.calls.length).toBeGreaterThan(
        callsBeforePause,
      ),
    );
  });
});
