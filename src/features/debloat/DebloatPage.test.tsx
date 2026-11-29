import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import DebloatPage from "./DebloatPage";
import type {
  DebloatHistoryRecord,
  DebloatOverview,
  DebloatPlan,
  DebloatTweak,
} from "@/lib/types";

const feed = vi.hoisted(() => ({
  isTauri: true,
  overview: null as DebloatOverview | null,
  plan: null as DebloatPlan | null,
  apply: vi.fn(),
  debloatPlan: vi.fn(),
  debloatApply: vi.fn(),
  debloatRestore: vi.fn(),
  debloatRestoreAll: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => feed.isTauri,
    onDebloatProgress: async () => () => {},
    api: {
      ...actual.api,
      debloatOverview: async () => feed.overview,
      debloatPlan: feed.debloatPlan,
      debloatApply: feed.debloatApply,
      debloatRestore: feed.debloatRestore,
      debloatRestoreAll: feed.debloatRestoreAll,
      startupList: async () => [],
    },
  };
});

const tweak = (overrides: Partial<DebloatTweak>): DebloatTweak => ({
  id: "tweak",
  category: "telemetry",
  name: "Tweak",
  summary: "Summary",
  description: "Description",
  benefit: "Benefit",
  side_effect: "Trade-off",
  risk: "low",
  preset: "essential",
  consent_required: false,
  requires_admin: false,
  restart: "none",
  available: true,
  unavailable_reason: null,
  enabled: true,
  partial: false,
  state_label: "Enabled",
  can_enable: true,
  can_disable: true,
  enable_blocked_reason: null,
  managed: false,
  ...overrides,
});

const diagnostic = tweak({
  id: "mac.telemetry.diagnosticd",
  name: "Diagnostic reporting",
  summary: "Stops the diagnostics daemon.",
  description:
    "The diagnostics daemon collects crash and system reports for Apple.",
  side_effect:
    "Apple support cannot pull recent diagnostic reports automatically.",
});
const siri = tweak({
  id: "mac.ai.siri-agent",
  category: "siri_ai",
  name: "Siri agent",
  summary: "Stops the per-user Siri agent.",
  preset: "balanced",
  risk: "medium",
  requires_admin: true,
  restart: "log_out",
});
const spotlight = tweak({
  id: "mac.system.spotlight-index",
  category: "system_features",
  name: "Spotlight file index",
  summary: "Stops Spotlight indexing on every volume.",
  preset: null,
  risk: "high",
  consent_required: true,
  requires_admin: true,
});
const unavailable = tweak({
  id: "mac.ai.absent",
  category: "siri_ai",
  name: "Absent service",
  available: false,
  unavailable_reason: "This service is not present on this macOS build.",
  enabled: null,
  can_enable: false,
  can_disable: false,
});

const historyCatalogTweak = {
  id: diagnostic.id,
  platform: "macos" as const,
  category: diagnostic.category,
  name: diagnostic.name,
  summary: diagnostic.summary,
  description: diagnostic.description,
  benefit: diagnostic.benefit,
  side_effect: diagnostic.side_effect,
  risk: diagnostic.risk,
  preset: diagnostic.preset,
  consent_required: diagnostic.consent_required,
  requires_admin: diagnostic.requires_admin,
  restart: diagnostic.restart,
  min_version: null,
  max_version: null,
  operation: {},
};

const historyItem = {
  tweak_id: diagnostic.id,
  name: diagnostic.name,
  category: diagnostic.category,
  risk: diagnostic.risk,
  before_label: "Enabled",
  after_label: "Disabled",
  status: "changed" as const,
  message: "",
  tweak: historyCatalogTweak,
  before_state: {},
  after_state: null,
};

const record: DebloatHistoryRecord = {
  id: "run-1",
  kind: "apply",
  started_at: "2026-01-01T10:00:00Z",
  finished_at: "2026-01-01T10:00:05Z",
  platform: "macos",
  os_name: "macOS 27.2",
  dry_run: false,
  status: "completed",
  items: [historyItem],
  warnings: [],
  requires_restart: "none",
  requested: 1,
};

const overview: DebloatOverview = {
  os: {
    platform: "macos",
    supported: true,
    name: "macOS 27.2",
    version: "27.2",
    build: "26B123",
    arch: "arm64",
    note: null,
    capabilities: [
      {
        id: "launchd",
        label: "Background service control",
        available: true,
        detail: "launchd is the system service manager on this Mac.",
        protected: false,
      },
      {
        id: "sip",
        label: "System Integrity Protection",
        available: true,
        detail: "Enabled. DustBunny never changes SIP.",
        protected: true,
      },
    ],
  },
  categories: [
    {
      id: "telemetry",
      label: "Telemetry and diagnostics",
      description: "Reports and diagnostics.",
      total: 1,
      available: 1,
      disabled: 0,
    },
    {
      id: "siri_ai",
      label: "Siri and Apple Intelligence",
      description: "Siri services.",
      total: 2,
      available: 1,
      disabled: 0,
    },
    {
      id: "system_features",
      label: "Unwanted system features and integrations",
      description: "Optional features.",
      total: 1,
      available: 1,
      disabled: 0,
    },
  ],
  tweaks: [diagnostic, siri, spotlight, unavailable],
  presets: [
    {
      id: "essential",
      label: "Essential",
      description: "Low risk",
      tweak_ids: [diagnostic.id],
      available_count: 1,
    },
    {
      id: "balanced",
      label: "Balanced",
      description: "Medium risk",
      tweak_ids: [diagnostic.id, siri.id],
      available_count: 2,
    },
    {
      id: "aggressive",
      label: "Aggressive",
      description: "More",
      tweak_ids: [diagnostic.id, siri.id],
      available_count: 2,
    },
  ],
  counts: {
    total: 4,
    available: 3,
    enabled: 3,
    disabled: 0,
    disabled_managed: 0,
    disabled_preexisting: 0,
    recommended: 1,
    high_risk: 1,
    requires_admin: 2,
    restart_required: 1,
    managed: 0,
  },
  baseline: [
    {
      tweak_id: diagnostic.id,
      name: diagnostic.name,
      captured_at: "2026-01-01T10:00:00Z",
    },
  ],
  history: [record],
  generated_at: "2026-01-01T10:00:00Z",
};

const plan = (overrides: Partial<DebloatPlan> = {}): DebloatPlan => ({
  token: "token-1",
  platform: "macos",
  os_name: "macOS 27.2",
  changes: [
    {
      tweak: diagnostic,
      from_enabled: true,
      to_enabled: false,
      before_label: "Enabled",
      after_label: "Disabled",
      skipped: false,
      blocked_reason: null,
    },
  ],
  skipped: [],
  requires_admin: false,
  requires_consent: false,
  restart: "none",
  warnings: [],
  dry_run: true,
  generated_at: "2026-01-01T10:00:00Z",
  ...overrides,
});

function renderPage() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <DebloatPage />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(async () => {
  await i18n.changeLanguage("en");
  feed.isTauri = true;
  feed.overview = overview;
  feed.plan = plan();
  feed.debloatPlan.mockReset().mockImplementation(async () => feed.plan);
  feed.debloatApply.mockReset().mockResolvedValue(record);
  feed.apply.mockReset();
});

describe("DebloatPage", () => {
  it("identifies the OS and scopes to the first category by default", async () => {
    renderPage();
    expect(await screen.findByText("macOS 27.2")).toBeInTheDocument();
    expect(screen.getByText("Diagnostic reporting")).toBeInTheDocument();
    expect(screen.queryByText("Siri agent")).not.toBeInTheDocument();
    expect(screen.getAllByRole("switch")).toHaveLength(1);
    expect(screen.getByText("Nothing is off")).toBeInTheDocument();
  });

  it("switches categories, searches across all categories, and collapses unavailable items", async () => {
    const user = userEvent.setup();
    renderPage();
    await screen.findByText("Diagnostic reporting");

    const search = screen.getByRole("textbox", { name: /search changes/i });
    await user.type(search, "Siri");
    expect(screen.queryByText("Diagnostic reporting")).not.toBeInTheDocument();
    expect(screen.getByText("Siri agent")).toBeInTheDocument();
    await user.clear(search);

    const rail = screen.getByRole("complementary", { name: /system posture/i });
    await user.click(
      within(rail).getByRole("button", {
        name: /Siri and Apple Intelligence/,
      }),
    );
    expect(screen.getByText("Siri agent")).toBeInTheDocument();
    expect(screen.queryByText("Diagnostic reporting")).not.toBeInTheDocument();
    const unavailableToggle = screen.getByRole("button", {
      name: /Unavailable on this system \(1\)/i,
    });
    expect(unavailableToggle).toHaveAttribute("aria-expanded", "false");
    await user.click(unavailableToggle);
    expect(unavailableToggle).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("Absent service")).toBeInTheDocument();

    await user.click(
      within(rail).getByRole("button", { name: /All categories/i }),
    );
    expect(screen.getByText("Diagnostic reporting")).toBeInTheDocument();
    expect(screen.getByText("Siri agent")).toBeInTheDocument();
    expect(screen.getByText("Spotlight file index")).toBeInTheDocument();
  });

  it("selects a preset, filters to pending changes, and reviews them", async () => {
    const user = userEvent.setup();
    renderPage();
    await screen.findByText("Diagnostic reporting");
    await user.click(screen.getByRole("button", { name: /Balanced/ }));
    expect(screen.getByText("2 pending changes")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /Pending \(2\)/ }));
    expect(screen.getByText("Diagnostic reporting")).toBeInTheDocument();
    expect(screen.getByText("Siri agent")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Review changes" }));
    await waitFor(() =>
      expect(feed.debloatPlan).toHaveBeenCalledWith([
        { id: diagnostic.id, enabled: false },
        { id: siri.id, enabled: false },
      ]),
    );
    expect(await screen.findByText("Apply changes")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /preview only/i }),
    ).not.toBeInTheDocument();
  });

  it("requires consent before applying a high-risk change", async () => {
    const user = userEvent.setup();
    feed.plan = plan({
      changes: [
        {
          tweak: spotlight,
          from_enabled: true,
          to_enabled: false,
          before_label: "Indexing on",
          after_label: "Indexing off",
          skipped: false,
          blocked_reason: null,
        },
      ],
      requires_consent: true,
      requires_admin: true,
    });
    renderPage();
    await screen.findByText("Diagnostic reporting");
    const rail = screen.getByRole("complementary", { name: /system posture/i });
    await user.click(
      within(rail).getByRole("button", {
        name: /Unwanted system features and integrations/,
      }),
    );
    await screen.findByText("Spotlight file index");
    await user.click(
      screen.getByRole("switch", { name: "Toggle Spotlight file index" }),
    );
    await user.click(screen.getByRole("button", { name: "Review changes" }));
    const applyButton = await screen.findByRole("button", {
      name: "Apply changes",
    });
    expect(applyButton).toBeDisabled();
    await user.click(screen.getByRole("checkbox"));
    expect(applyButton).toBeEnabled();
  });

  it("applies a reviewed plan and clears the pending selection", async () => {
    const user = userEvent.setup();
    renderPage();
    await screen.findByText("Diagnostic reporting");
    await user.click(
      screen.getByRole("switch", { name: "Toggle Diagnostic reporting" }),
    );
    await user.click(screen.getByRole("button", { name: "Review changes" }));
    const applyButton = await screen.findByRole("button", {
      name: "Apply changes",
    });
    await user.click(applyButton);
    await waitFor(() =>
      expect(feed.debloatApply).toHaveBeenCalledWith("token-1", false, false),
    );
    await waitFor(() =>
      expect(screen.queryByText("Apply changes")).not.toBeInTheDocument(),
    );
    expect(screen.queryByText("1 pending changes")).not.toBeInTheDocument();
  });

  it("opens the change history dialog from the header and shows saved baseline", async () => {
    const user = userEvent.setup();
    renderPage();
    await screen.findByText("Diagnostic reporting");
    const restoreAll = screen.getAllByRole("button", {
      name: /Restore all \(1\)/,
    });
    expect(restoreAll.length).toBeGreaterThan(0);
    expect(restoreAll[0]).toBeEnabled();

    await user.click(screen.getByRole("button", { name: /History \(1\)/ }));
    const dialog = await screen.findByRole("dialog", {
      name: "Change history",
    });
    expect(
      within(dialog).getByRole("button", { name: /Apply/i }),
    ).toBeInTheDocument();
  });

  it("hides restore actions on history items that have already been restored", async () => {
    const user = userEvent.setup();
    const restoreRun: DebloatHistoryRecord = {
      ...record,
      id: "run-2",
      kind: "restore",
      started_at: "2026-01-01T11:00:00Z",
      finished_at: "2026-01-01T11:00:05Z",
      items: [
        {
          ...historyItem,
          before_label: "Disabled",
          after_label: "Enabled",
        },
      ],
    };
    feed.overview = {
      ...overview,
      baseline: [],
      history: [restoreRun, record],
    };
    renderPage();
    await screen.findByText("Diagnostic reporting");
    await user.click(screen.getByRole("button", { name: /History \(2\)/ }));
    const historyDialog = await screen.findByRole("dialog", {
      name: "Change history",
    });
    const applyRow = within(historyDialog).getByRole("button", {
      name: /Apply/i,
    });
    expect(within(applyRow).getByText("Restored")).toBeInTheDocument();
    await user.click(applyRow);
    expect(
      within(historyDialog).queryByRole("button", { name: "Restore this run" }),
    ).not.toBeInTheDocument();
    expect(
      within(historyDialog).queryByRole("button", { name: "Restore" }),
    ).not.toBeInTheDocument();
  });

  it("separates features DustBunny turned off from those already off", async () => {
    const alreadyOff = tweak({
      id: "mac.ai.off",
      name: "Service already off",
      enabled: false,
      managed: false,
      can_enable: false,
      state_label: "Disabled",
    });
    feed.overview = {
      ...overview,
      tweaks: [...overview.tweaks, alreadyOff],
      counts: {
        ...overview.counts,
        total: 5,
        available: 4,
        enabled: 2,
        disabled: 2,
        disabled_managed: 1,
        disabled_preexisting: 1,
        managed: 1,
      },
    };
    renderPage();
    await screen.findByText("Service already off");
    expect(
      screen.getByText("1 by DustBunny · 1 already off"),
    ).toBeInTheDocument();
    expect(screen.getAllByText("Off before DustBunny")).toHaveLength(1);
  });

  it("explains an unsupported system without offering changes", async () => {
    feed.overview = {
      ...overview,
      os: {
        ...overview.os,
        supported: false,
        name: "Windows 10",
        note: "Windows build 19045 is not Windows 11.",
      },
      tweaks: [],
      counts: { ...overview.counts, total: 0, available: 0 },
    };
    renderPage();
    expect(
      await screen.findByText("This system is not supported"),
    ).toBeInTheDocument();
    expect(
      screen.getAllByText("Windows build 19045 is not Windows 11."),
    ).toHaveLength(1);
    expect(screen.queryAllByRole("switch")).toHaveLength(0);
  });

  it("shows the desktop requirement outside Tauri", async () => {
    feed.isTauri = false;
    renderPage();
    expect(
      await screen.findByText(/needs the DustBunny desktop app/i),
    ).toBeInTheDocument();
    expect(feed.debloatPlan).not.toHaveBeenCalled();
  });
});
