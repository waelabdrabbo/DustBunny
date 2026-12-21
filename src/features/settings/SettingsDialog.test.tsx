import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { settingsSectionFromHash, useAppStore } from "@/lib/store";
import { useUpdateStore } from "@/lib/updates";
import type {
  AccessStatus,
  AppInfo,
  IndexStatus,
  NotificationStatus,
  Settings,
  ShortcutStatus,
} from "@/lib/types";
import SettingsDialog from "./SettingsDialog";

const feed = vi.hoisted(() => ({
  settingsFails: true,
  settingsSetFails: false,
  savedSettings: [] as Settings[],
  openedUrls: [] as string[],
  shortcut: {
    supported: true,
    registered: false,
    chord: null,
    error: null,
  } as ShortcutStatus,
  shortcutChords: [] as (string | null)[],
  tray: true,
  trayStatusCalls: 0,
  notifications: "prompt" as NotificationStatus,
  notificationStatusCalls: 0,
  notificationRequests: 0,
  notificationTests: 0,
  autostart: false,
  autostartSetCalls: [] as boolean[],
  autostartStatusCalls: 0,
  access: {
    platform: "macos",
    full_disk_access: true,
    checked_at: "2026-11-11T10:00:00Z",
    probes: [],
  } as AccessStatus,
  index: {
    state: "ready",
    enabled: true,
    built_at: null,
    roots: [],
    totals: { logical: 4096, allocated: 4096, files: 3, dirs: 1 },
    progress: null,
    error: null,
  } as IndexStatus,
}));

const settings: Settings = {
  format: 1,
  theme: "system",
  locale: "en",
  chart: "sunburst",
  chart_depth: 4,
  chart_max_children: 12,
  chart_metric: "allocated",
  include_hidden: true,
  cross_filesystems: false,
  exclude_patterns: [],
  live_updates: true,
  auto_update_check: true,
  delete_mode: "trash",
  protect_user_paths: [],
  index_enabled: false,
  index_auto_sync: true,
  index_roots: [],
  index_exclude_patterns: [],
  last_scan_root: null,
  max_snapshots: 25,
  max_snapshot_age_days: 365,
  tray_enabled: false,
  launch_at_login: false,
  low_disk_alert_enabled: false,
  low_disk_threshold_pct: 10,
  low_disk_threshold_gb: 15,
  maintenance_reminder_days: 0,
};

const appInfo: AppInfo = {
  name: "DustBunny",
  version: "test",
  data_dir: "/tmp",
  home_dir: "/Users/me",
  common_dirs: [],
  snapshot_count: 0,
  snapshot_bytes: 0,
  platform: "macos",
  arch: "aarch64",
  debug: false,
  window_material: "solid",
};

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: {
      ...actual.api,
      settingsGet: async () => {
        if (feed.settingsFails) throw new Error("settings unreadable");
        return settings;
      },
      settingsSet: async (next: Settings) => {
        if (feed.settingsSetFails) throw new Error("disk full");
        feed.savedSettings.push(next);
        return next;
      },
      appInfo: async () => appInfo,
      accessStatus: async () => feed.access,
      indexStatus: async () => feed.index,
      shortcutStatus: async () => feed.shortcut,
      shortcutSet: async (chord: string | null) => {
        feed.shortcutChords.push(chord);
        feed.shortcut = {
          supported: true,
          registered: chord !== null,
          chord,
          error: null,
        };
        return feed.shortcut;
      },
      trayStatus: async () => {
        feed.trayStatusCalls += 1;
        return feed.tray;
      },
      notificationsStatus: async () => {
        feed.notificationStatusCalls += 1;
        return feed.notifications;
      },
      notificationRequestPermission: async () => {
        feed.notificationRequests += 1;
        feed.notifications = "granted";
        return feed.notifications;
      },
      notificationTest: async () => {
        feed.notificationTests += 1;
      },
      autostartStatus: async () => {
        feed.autostartStatusCalls += 1;
        return feed.autostart;
      },
      autostartSet: async (enabled: boolean) => {
        feed.autostartSetCalls.push(enabled);
        feed.autostart = enabled;
        return enabled;
      },
      openUrl: async (url: string) => {
        feed.openedUrls.push(url);
      },
    },
  };
});

function renderPage(initialEntry = "/settings") {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const hash = initialEntry.includes("#")
    ? initialEntry.slice(initialEntry.indexOf("#"))
    : "";
  useAppStore.getState().openSettings(settingsSectionFromHash(hash));
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <SettingsDialog />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

const daysAgo = (days: number) =>
  new Date(Date.now() - days * 24 * 60 * 60 * 1000).toISOString();

describe("SettingsDialog", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.settingsFails = true;
    feed.settingsSetFails = false;
    feed.savedSettings = [];
    feed.shortcut = {
      supported: true,
      registered: false,
      chord: null,
      error: null,
    };
    feed.shortcutChords = [];
    feed.tray = true;
    feed.trayStatusCalls = 0;
    feed.notifications = "prompt";
    feed.notificationStatusCalls = 0;
    feed.notificationRequests = 0;
    feed.notificationTests = 0;
    feed.autostart = false;
    feed.autostartSetCalls = [];
    feed.autostartStatusCalls = 0;
    useAppStore.setState({ platform: "macos" });
    useAppStore.getState().setChart("sunburst");
    feed.access = {
      platform: "macos",
      full_disk_access: true,
      checked_at: "2026-11-11T10:00:00Z",
      probes: [],
    };
    feed.index = {
      state: "ready",
      enabled: true,
      built_at: null,
      roots: [],
      totals: { logical: 4096, allocated: 4096, files: 3, dirs: 1 },
      progress: null,
      error: null,
    };
  });

  it("replaces an endless loading state with a retryable error", async () => {
    renderPage();

    expect(
      await screen.findByText("Settings could not be loaded."),
    ).toBeInTheDocument();
    expect(screen.getByText("settings unreadable")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Try again" }),
    ).toBeInTheDocument();
  });

  it("organizes settings into five category tabs and switches panels", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    renderPage();

    const tabs = await screen.findAllByRole("tab");
    expect(tabs.map((tab) => tab.textContent?.trim())).toEqual([
      "General",
      "Scanning",
      "Cleanup & data",
      "Dust Index",
      "About",
    ]);
    expect(screen.getByRole("tab", { name: "General" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    expect(
      screen.getByRole("heading", { name: "Appearance" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("heading", { name: "Dust Index" }),
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole("tab", { name: "Cleanup & data" }));
    expect(
      screen.getByRole("heading", { name: "Cleanup safety" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("heading", { name: "History & storage" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Clear history…" }),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("tab", { name: "About" }));
    expect(screen.getByRole("tab", { name: "About" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    expect(
      screen.getByRole("button", { name: "Check for updates" }),
    ).toBeInTheDocument();
  });

  it("shows an update the app already found without a new check", async () => {
    feed.settingsFails = false;
    useAppStore.getState().setAvailableUpdate("0.1.1");
    useUpdateStore.setState({ status: "available", version: "0.1.1" });
    renderPage("/settings#about");

    expect(
      await screen.findByText("DustBunny 0.1.1 is available"),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Check for updates" }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Update to 0.1.1" }),
    ).toBeInTheDocument();

    useAppStore.getState().setAvailableUpdate(null);
    useUpdateStore.getState().reset();
  });

  it("says the app is up to date beside the check button", async () => {
    feed.settingsFails = false;
    useUpdateStore.setState({ status: "upToDate" });
    renderPage("/settings#about");

    const button = await screen.findByRole("button", {
      name: "Check for updates",
    });
    const note = screen.getByText("You are up to date");
    expect(note).toHaveAttribute("role", "status");
    expect(note.parentElement).toBe(button.parentElement);

    useUpdateStore.getState().reset();
  });

  it("keeps showing a download that outlived a closed dialog", async () => {
    feed.settingsFails = false;
    useUpdateStore.setState({
      status: "downloading",
      version: "0.1.1",
      progress: { downloaded: 50, total: 100 },
    });
    renderPage("/settings#about");

    expect(
      await screen.findByText("Downloading DustBunny 0.1.1"),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Check for updates" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Update to 0.1.1" }),
    ).not.toBeInTheDocument();

    useUpdateStore.getState().reset();
  });

  it("opens as a dialog with a vertical section list and closes from the store", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    renderPage();

    const dialog = await screen.findByRole("dialog", { name: "Settings" });
    const list = await within(dialog).findByRole("tablist", {
      name: "Settings",
    });
    expect(list).toHaveAttribute("aria-orientation", "vertical");

    const general = within(dialog).getByRole("tab", { name: "General" });
    general.focus();
    await user.keyboard("{ArrowDown}");
    expect(useAppStore.getState().settingsSection).toBe("scanning");
    expect(within(dialog).getByRole("tab", { name: "Scanning" })).toHaveFocus();

    await user.click(within(dialog).getByRole("button", { name: "Close" }));
    expect(useAppStore.getState().settingsSection).toBeNull();
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
  });

  it("flags denied Full Disk Access on the Scanning tab", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    feed.access = { ...feed.access, full_disk_access: false };
    renderPage();

    const scanningTab = await screen.findByRole("tab", { name: "Scanning" });
    await waitFor(() =>
      expect(scanningTab.querySelector(".tab-dot.is-warning")).not.toBeNull(),
    );

    await user.click(scanningTab);
    expect(await screen.findByText("Not granted")).toBeInTheDocument();
  });

  it("marks a ready index older than a week as stale", async () => {
    feed.settingsFails = false;
    feed.index = { ...feed.index, built_at: daysAgo(8) };
    renderPage("/settings#index");

    expect(
      await screen.findByText(
        "The index was built 8 days ago. New files may be missing.",
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Last built/)).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Rebuild index" }),
    ).toBeInTheDocument();
  });

  it("keeps a fresh index quiet", async () => {
    feed.settingsFails = false;
    feed.index = { ...feed.index, built_at: daysAgo(2) };
    renderPage("/settings#index");

    await screen.findByRole("heading", { name: "Dust Index" });
    await waitFor(() =>
      expect(
        screen.queryByText(/New files may be missing/),
      ).not.toBeInTheDocument(),
    );
  });

  it("saves the default chart immediately and updates the store", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    renderPage();

    const group = await screen.findByRole("group", { name: "Default chart" });
    const sunburst = within(group).getByRole("button", { name: "Sunburst" });
    const treemap = within(group).getByRole("button", { name: "Treemap" });
    expect(sunburst).toHaveAttribute("aria-pressed", "true");
    expect(treemap).toHaveAttribute("aria-pressed", "false");

    await user.click(treemap);

    expect(treemap).toHaveAttribute("aria-pressed", "true");
    expect(sunburst).toHaveAttribute("aria-pressed", "false");
    expect(useAppStore.getState().chart).toBe("treemap");
    expect(localStorage.getItem("dustbunny.chart")).toBe("treemap");
    await waitFor(() => expect(feed.savedSettings).toHaveLength(1));
    expect(feed.savedSettings[0]?.chart).toBe("treemap");
  });

  it("offers the table and columns views as the default", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    renderPage();

    const group = await screen.findByRole("group", { name: "Default chart" });
    const columns = within(group).getByRole("button", { name: "Columns" });
    expect(
      within(group).getByRole("button", { name: "Table" }),
    ).toBeInTheDocument();

    await user.click(columns);

    expect(columns).toHaveAttribute("aria-pressed", "true");
    expect(useAppStore.getState().chart).toBe("columns");
    await waitFor(() => expect(feed.savedSettings).toHaveLength(1));
    expect(feed.savedSettings[0]?.chart).toBe("columns");
  });

  it("captures a shortcut chord while the recorder is not focused", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    renderPage();

    const recorder = await screen.findByRole("button", {
      name: "Click to record shortcut…",
    });
    // WebKit on macOS never focuses a button from a click, so a real click
    // leaves focus on the document and the chord must be captured from there.
    fireEvent.click(recorder);
    expect(recorder).toHaveTextContent(
      "Press a modifier + key… (Esc to cancel)",
    );
    recorder.blur();
    expect(recorder).not.toHaveFocus();

    await user.keyboard("{Meta>}k{/Meta}");

    await waitFor(() =>
      expect(feed.shortcutChords).toEqual(["CommandOrControl+K"]),
    );
    expect(screen.getByRole("button", { name: "⌘K" })).toBeInTheDocument();
  });

  it("cancels recording on Escape without registering a chord", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    renderPage();

    const recorder = await screen.findByRole("button", {
      name: "Click to record shortcut…",
    });
    fireEvent.click(recorder);
    await user.keyboard("{Escape}");

    expect(recorder).toHaveTextContent("Click to record shortcut…");
    expect(feed.shortcutChords).toEqual([]);
  });

  it("cancels recording when the pointer lands elsewhere", async () => {
    feed.settingsFails = false;
    renderPage();

    const recorder = await screen.findByRole("button", {
      name: "Click to record shortcut…",
    });
    fireEvent.click(recorder);
    expect(recorder).toHaveTextContent(
      "Press a modifier + key… (Esc to cancel)",
    );

    fireEvent.pointerDown(screen.getByRole("heading", { name: "Appearance" }));

    expect(recorder).toHaveTextContent("Click to record shortcut…");
    expect(feed.shortcutChords).toEqual([]);
  });

  it("hides the build progress bar once the index is ready", async () => {
    feed.settingsFails = false;
    feed.index = {
      ...feed.index,
      state: "ready",
      built_at: daysAgo(0),
      progress: {
        status: "complete",
        dirs_visited: 1,
        dirs_denied: 0,
        dirs_errored: 0,
        files: 3,
        symlinks: 0,
        special: 0,
        hardlinks: 0,
        placeholders: 0,
        excluded_entries: 0,
        skipped_mounts: 0,
        errors: 0,
        total_files: 3,
        total_dirs: 1,
        logical: 4096,
        allocated: 4096,
        elapsed_ms: 500,
        files_per_sec: 6,
        current_path: "/Users/me",
      },
    };
    renderPage("/settings#index");

    await screen.findByRole("heading", { name: "Dust Index" });
    expect(document.querySelector(".index-build-status")).toBeNull();
  });

  it("shows the build progress bar while indexing", async () => {
    feed.settingsFails = false;
    feed.index = {
      ...feed.index,
      state: "building",
      totals: null,
      progress: {
        status: "scanning",
        dirs_visited: 10,
        dirs_denied: 0,
        dirs_errored: 0,
        files: 120,
        symlinks: 0,
        special: 0,
        hardlinks: 0,
        placeholders: 0,
        excluded_entries: 0,
        skipped_mounts: 0,
        errors: 0,
        total_files: 120,
        total_dirs: 10,
        logical: 8192,
        allocated: 8192,
        elapsed_ms: 500,
        files_per_sec: 240,
        current_path: "/Users/me",
      },
    };
    renderPage("/settings#index");

    await screen.findByRole("heading", { name: "Dust Index" });
    expect(document.querySelector(".index-build-status")).not.toBeNull();
  });

  it("keeps a live-synced index quiet and persists the auto-sync toggle", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    feed.index = {
      ...feed.index,
      built_at: daysAgo(12),
      live_state: "watching",
    };
    renderPage("/settings#index");

    expect(await screen.findByText("Live")).toBeInTheDocument();
    expect(
      screen.queryByText(/New files may be missing/),
    ).not.toBeInTheDocument();

    const toggle = screen.getByRole("switch", {
      name: "Keep index synced automatically",
    });
    expect(toggle).toBeChecked();
    await user.click(toggle);

    await waitFor(() => expect(feed.savedSettings).toHaveLength(1));
    expect(feed.savedSettings[0]?.index_auto_sync).toBe(false);
  });

  it("shows developer attribution and opens the GitHub profile in About", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    feed.openedUrls = [];
    renderPage("/settings#about");

    expect(
      await screen.findByText("Developed by Wael Abdrabbo"),
    ).toBeInTheDocument();
    expect(screen.getByText("github.com/waelabdrabbo")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "GitHub" }));
    expect(feed.openedUrls).toEqual(["https://github.com/waelabdrabbo"]);
  });

  it("persists the menu bar toggle and refreshes the tray status", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    renderPage();

    const toggle = await screen.findByRole("switch", { name: /menu bar/i });
    expect(toggle).not.toBeChecked();
    const callsBefore = feed.trayStatusCalls;

    await user.click(toggle);
    expect(toggle).toBeChecked();

    await waitFor(() =>
      expect(feed.savedSettings.at(-1)?.tray_enabled).toBe(true),
    );
    await waitFor(() =>
      expect(feed.trayStatusCalls).toBeGreaterThan(callsBefore),
    );
  });

  it("keeps the login item disabled until the tray is on, then applies it", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    renderPage();

    const autostart = await screen.findByRole("switch", {
      name: "Start DustBunny at login",
    });
    expect(autostart).toBeDisabled();
    expect(
      screen.getByText(
        "Requires Show DustBunny in the menu bar / system tray.",
      ),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("switch", { name: /menu bar/i }));
    await waitFor(() => expect(autostart).not.toBeDisabled());
    expect(
      screen.getByText("Opens DustBunny in the background when you sign in."),
    ).toBeInTheDocument();
    const statusCallsBefore = feed.autostartStatusCalls;

    await user.click(autostart);
    expect(feed.autostartSetCalls).toEqual([true]);

    await waitFor(() =>
      expect(feed.savedSettings.at(-1)?.launch_at_login).toBe(true),
    );
    expect(autostart).toBeChecked();
    await waitFor(() =>
      expect(feed.autostartStatusCalls).toBeGreaterThan(statusCallsBefore),
    );
  });

  it("clamps out-of-range disk thresholds before saving them", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    renderPage();

    await user.click(
      await screen.findByRole("switch", { name: "Low disk space alerts" }),
    );
    const pct = screen.getByRole("spinbutton", { name: "% free" });
    const gb = screen.getByRole("spinbutton", { name: "GB free" });
    await waitFor(() => expect(pct).not.toBeDisabled());

    fireEvent.change(pct, { target: { value: "999" } });
    fireEvent.blur(pct);
    fireEvent.change(gb, { target: { value: "999" } });
    fireEvent.blur(gb);

    expect(pct).toHaveValue(40);
    expect(gb).toHaveValue(500);
    await waitFor(() =>
      expect(feed.savedSettings.at(-1)?.low_disk_threshold_pct).toBe(40),
    );
    expect(feed.savedSettings.at(-1)?.low_disk_threshold_gb).toBe(500);
    for (const saved of feed.savedSettings) {
      expect(saved.low_disk_threshold_pct ?? 10).toBeLessThanOrEqual(40);
      expect(saved.low_disk_threshold_gb ?? 15).toBeLessThanOrEqual(500);
    }
  });

  it("offers the notifications permission action once alerts need it", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    feed.notifications = "prompt";
    renderPage();

    expect(
      screen.queryByRole("button", { name: "Allow notifications" }),
    ).not.toBeInTheDocument();
    await user.click(
      await screen.findByRole("switch", { name: "Low disk space alerts" }),
    );

    const allow = await screen.findByRole("button", {
      name: "Allow notifications",
    });
    await user.click(allow);

    expect(feed.notificationRequests).toBe(1);
    expect(feed.notifications).toBe("granted");
    await waitFor(() =>
      expect(
        screen.queryByRole("button", { name: "Allow notifications" }),
      ).not.toBeInTheDocument(),
    );
  });

  it("sends a test notification from the alerts row", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    feed.notifications = "granted";
    renderPage();

    await user.click(
      await screen.findByRole("switch", { name: "Low disk space alerts" }),
    );
    await user.click(
      await screen.findByRole("button", { name: "Send test notification" }),
    );

    expect(feed.notificationTests).toBe(1);
    expect(
      await screen.findByText("Test notification sent"),
    ).toBeInTheDocument();
  });

  it("enables growth alerts with a clamped threshold", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    renderPage();

    await user.click(
      await screen.findByRole("switch", { name: "Growth alerts" }),
    );
    const threshold = screen.getByRole("spinbutton", {
      name: "Growth threshold (GB)",
    });
    await waitFor(() => expect(threshold).not.toBeDisabled());

    fireEvent.change(threshold, { target: { value: "9999" } });
    fireEvent.blur(threshold);

    expect(threshold).toHaveValue(1000);
    await waitFor(() =>
      expect(feed.savedSettings.at(-1)?.growth_alert_gb).toBe(1000),
    );
    expect(feed.savedSettings.at(-1)?.growth_alert_enabled).toBe(true);
  });

  it("keeps a save failure in the head and shows its detail inline", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    feed.settingsSetFails = true;
    renderPage();

    const group = await screen.findByRole("group", { name: "Theme" });
    await user.click(within(group).getByRole("button", { name: "Dark" }));

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Could not save settings.");
    expect(alert).toHaveTextContent("disk full");
  });

  it("maps every cleanup reminder choice to its day count", async () => {
    const user = userEvent.setup();
    feed.settingsFails = false;
    renderPage();

    const select = await screen.findByRole("combobox", {
      name: "Cleanup reminder",
    });
    expect(select).toHaveTextContent("Off");

    const cases = [
      { label: "Every 14 days", days: 14 },
      { label: "Every 7 days", days: 7 },
      { label: "Every 30 days", days: 30 },
      { label: "Off", days: 0 },
    ];
    for (const { label, days } of cases) {
      await waitFor(() => expect(select).not.toBeDisabled());
      await user.click(select);
      await user.click(screen.getByRole("option", { name: label }));
      await waitFor(() =>
        expect(feed.savedSettings.at(-1)?.maintenance_reminder_days).toBe(days),
      );
    }
  });
});
