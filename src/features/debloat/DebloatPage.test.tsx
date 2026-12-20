import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { useConfirmStore } from "@/lib/confirm";
import DebloatPage from "./DebloatPage";
import type {
  DebloatHistoryRecord,
  DebloatOverview,
  DebloatPlan,
  DebloatProgressEvent,
  DebloatTweak,
} from "@/lib/types";

const feed = vi.hoisted(() => ({
  isTauri: true,
  listenerFails: false,
  overview: null as DebloatOverview | null,
  overviewGate: null as Promise<void> | null,
  refreshes: [] as string[][],
  plan: null as DebloatPlan | null,
  apply: vi.fn(),
  debloatPlan: vi.fn(),
  debloatApply: vi.fn(),
  debloatRestore: vi.fn(),
  debloatRestoreAll: vi.fn(),
  debloatRelaunchShell: vi.fn(),
  onProgress: null as ((event: DebloatProgressEvent) => void) | null,
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => feed.isTauri,
    onDebloatProgress: async (
      callback: (event: DebloatProgressEvent) => void,
    ) => {
      if (feed.listenerFails) throw new Error("event bridge unavailable");
      feed.onProgress = callback;
      return () => {};
    },
    api: {
      ...actual.api,
      debloatOverview: async (refresh?: string[]) => {
        if (refresh) feed.refreshes.push(refresh);
        if (refresh && feed.overviewGate) await feed.overviewGate;
        return feed.overview;
      },
      debloatPlan: feed.debloatPlan,
      debloatApply: feed.debloatApply,
      debloatRestore: feed.debloatRestore,
      debloatRestoreAll: feed.debloatRestoreAll,
      debloatRelaunchShell: feed.debloatRelaunchShell,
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
  feed.listenerFails = false;
  feed.isTauri = true;
  feed.overview = overview;
  feed.overviewGate = null;
  feed.refreshes = [];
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

  it("draws the page's shape while a slow system read finishes", async () => {
    let finish: (value: DebloatOverview) => void = () => {};
    feed.overview = new Promise<DebloatOverview>((resolve) => {
      finish = resolve;
    }) as unknown as DebloatOverview;
    const { container } = renderPage();

    expect(container.querySelector(".debloat-skeleton")).not.toBeNull();
    expect(screen.getAllByRole("status").length).toBeGreaterThan(0);
    expect(screen.queryAllByRole("switch")).toHaveLength(0);

    await act(async () => finish(overview));
    expect(
      await screen.findByText("macOS 27.2", undefined, { timeout: 1500 }),
    ).toBeInTheDocument();
    expect(container.querySelector(".debloat-skeleton")).toBeNull();
  });

  it("states what stays on inside the detected system popover", async () => {
    const user = userEvent.setup();
    renderPage();
    const bar = await screen.findByLabelText("Detected system");
    expect(bar).not.toHaveTextContent(
      "Security, updates, and networking stay on",
    );

    await user.click(
      within(bar).getByRole("button", { name: "System capabilities" }),
    );
    const popover = await screen.findByRole("dialog", {
      name: "System capabilities",
    });
    expect(popover).toHaveTextContent(
      "Security, updates, and networking stay on",
    );
  });

  it("keeps system capabilities behind one info button", async () => {
    const user = userEvent.setup();
    renderPage();
    const bar = await screen.findByLabelText("Detected system");
    expect(bar).not.toHaveTextContent("System Integrity Protection");

    await user.click(
      within(bar).getByRole("button", { name: "System capabilities" }),
    );
    const popover = await screen.findByRole("dialog", {
      name: "System capabilities",
    });
    expect(
      within(popover).getByText("System Integrity Protection"),
    ).toBeInTheDocument();
    expect(
      within(popover).getByText("Background service control"),
    ).toBeInTheDocument();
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

    feed.plan = plan({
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
        {
          tweak: siri,
          from_enabled: true,
          to_enabled: false,
          before_label: "Enabled",
          after_label: "Disabled",
          skipped: false,
          blocked_reason: null,
        },
      ],
    });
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
    const review = screen.getByRole("dialog");
    expect(
      within(review).getByText("Telemetry and diagnostics"),
    ).toBeInTheDocument();
    expect(
      within(review).getByText("Siri and Apple Intelligence"),
    ).toBeInTheDocument();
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

  it("clears the pending selection from the bottom bar", async () => {
    const user = userEvent.setup();
    renderPage();
    await screen.findByText("Diagnostic reporting");
    await user.click(
      screen.getByRole("switch", { name: "Toggle Diagnostic reporting" }),
    );

    const bar = screen
      .getByText("1 pending change")
      .closest(".selection-bar") as HTMLElement;
    expect(
      screen.queryByRole("button", { name: "Clear selection" }),
    ).toBeNull();
    await user.click(within(bar).getByRole("button", { name: "Clear" }));

    expect(screen.queryByText("1 pending change")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Review changes" })).toBeNull();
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

  it("keeps a fast run's progress in the button row long enough to read", async () => {
    const user = userEvent.setup();
    let finish: (value: DebloatHistoryRecord) => void = () => {};
    feed.debloatApply.mockImplementation(
      () => new Promise<DebloatHistoryRecord>((resolve) => (finish = resolve)),
    );
    renderPage();
    await screen.findByText("Diagnostic reporting");
    await user.click(
      screen.getByRole("switch", { name: "Toggle Diagnostic reporting" }),
    );
    await user.click(screen.getByRole("button", { name: "Review changes" }));
    await user.click(
      await screen.findByRole("button", { name: "Apply changes" }),
    );
    const review = await screen.findByRole("dialog");
    await waitFor(() => expect(feed.onProgress).not.toBeNull());

    act(() =>
      feed.onProgress?.({
        run_id: "run-1",
        kind: "apply",
        index: 0,
        total: 2,
        tweak_id: diagnostic.id,
        name: diagnostic.name,
        status: "starting",
        message: "",
      }),
    );
    const bar = await within(review).findByRole("progressbar");
    expect(bar.closest(".dialog-actions")).not.toBeNull();
    expect(bar).toHaveAttribute("aria-valuenow", "50");

    await act(async () => finish(record));
    await waitFor(() => expect(bar).toHaveAttribute("aria-valuenow", "100"));
    expect(
      screen.queryByRole("dialog", { name: "Changes applied" }),
    ).not.toBeInTheDocument();

    expect(
      await screen.findByRole(
        "dialog",
        { name: "Changes applied" },
        { timeout: 3000 },
      ),
    ).toBeInTheDocument();
  });

  it("re-reads only the applied tweaks before showing the result", async () => {
    const user = userEvent.setup();
    let finish: (value: DebloatHistoryRecord) => void = () => {};
    feed.debloatApply.mockImplementation(
      () => new Promise<DebloatHistoryRecord>((resolve) => (finish = resolve)),
    );
    renderPage();
    await screen.findByText("Diagnostic reporting");
    await user.click(
      screen.getByRole("switch", { name: "Toggle Diagnostic reporting" }),
    );
    await user.click(screen.getByRole("button", { name: "Review changes" }));
    await user.click(
      await screen.findByRole("button", { name: "Apply changes" }),
    );
    await waitFor(() => expect(feed.onProgress).not.toBeNull());
    let release: () => void = () => {};
    feed.overviewGate = new Promise<void>((resolve) => (release = resolve));
    act(() =>
      feed.onProgress?.({
        run_id: "run-1",
        kind: "apply",
        index: 0,
        total: 1,
        tweak_id: diagnostic.id,
        name: diagnostic.name,
        status: "starting",
        message: "",
      }),
    );
    await act(async () => finish(record));

    await waitFor(() => expect(feed.refreshes).toEqual([[diagnostic.id]]));
    const review = screen.getByRole("dialog", { name: "Review changes" });
    expect(within(review).getByRole("progressbar")).toBeInTheDocument();
    expect(screen.getAllByRole("progressbar")).toHaveLength(1);
    expect(
      screen.queryByRole("dialog", { name: "Changes applied" }),
    ).not.toBeInTheDocument();

    feed.overview = {
      ...overview,
      tweaks: overview.tweaks.map((item) =>
        item.id === diagnostic.id
          ? { ...item, enabled: false, state_label: "Disabled", managed: true }
          : item,
      ),
    };
    await act(async () => release());

    expect(
      await screen.findByRole(
        "dialog",
        { name: "Changes applied" },
        { timeout: 3000 },
      ),
    ).toBeInTheDocument();
    expect(screen.queryAllByRole("progressbar")).toHaveLength(0);
    await user.keyboard("{Escape}");
    const row = await screen.findByRole("switch", {
      name: "Toggle Diagnostic reporting",
    });
    expect(row).toBeEnabled();
    expect(row).not.toBeChecked();
  });

  it("reports applied changes in a result dialog and keeps the relaunch action", async () => {
    const user = userEvent.setup();
    feed.debloatApply.mockResolvedValue({
      ...record,
      requires_restart: "restart",
      items: [
        historyItem,
        {
          ...historyItem,
          tweak_id: siri.id,
          name: siri.name,
          category: siri.category,
          before_label: "Disabled",
          after_label: "Enabled",
        },
      ],
    });
    feed.debloatRelaunchShell.mockRejectedValueOnce(
      new Error("relaunch denied"),
    );
    renderPage();
    await screen.findByText("Diagnostic reporting");
    await user.click(
      screen.getByRole("switch", { name: "Toggle Diagnostic reporting" }),
    );
    await user.click(screen.getByRole("button", { name: "Review changes" }));
    await user.click(
      await screen.findByRole("button", { name: "Apply changes" }),
    );

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Changes applied")).toBeInTheDocument();
    expect(
      within(dialog).getByText(/2 changed, 0 failed\./),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("Applied changes")).toBeInTheDocument();
    expect(
      within(dialog).getByText("Telemetry and diagnostics"),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText("Siri and Apple Intelligence"),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText("Diagnostic reporting"),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("Siri agent")).toBeInTheDocument();
    expect(within(dialog).getAllByText("Enabled")).toHaveLength(2);
    expect(within(dialog).getAllByText("Disabled")).toHaveLength(2);
    expect(
      within(dialog).getByText(/to finish applying these changes/),
    ).toBeInTheDocument();
    expect(
      within(dialog)
        .getByText(/to finish applying these changes/)
        .closest(".dialog-body"),
    ).toBeNull();
    expect(dialog.querySelector(".result-icon")).not.toHaveClass("is-error");

    await user.click(
      within(dialog).getByRole("button", { name: "Relaunch Finder & Dock" }),
    );
    expect(
      await within(dialog).findByText("relaunch denied"),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("Changes applied")).toBeInTheDocument();
  });

  it("reports a failed apply in the result dialog with its failed changes", async () => {
    const user = userEvent.setup();
    feed.debloatApply.mockResolvedValue({
      ...record,
      status: "failed",
      items: [
        {
          ...historyItem,
          status: "failed",
          message: "Apple diagnostics daemon is protected",
        },
      ],
    });
    renderPage();
    await screen.findByText("Diagnostic reporting");
    await user.click(
      screen.getByRole("switch", { name: "Toggle Diagnostic reporting" }),
    );
    await user.click(screen.getByRole("button", { name: "Review changes" }));
    await user.click(
      await screen.findByRole("button", { name: "Apply changes" }),
    );

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Changes failed")).toBeInTheDocument();
    expect(
      within(dialog).getByText(/0 changed, 1 failed\./),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText("Apple diagnostics daemon is protected"),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText("1 change could not be applied."),
    ).toBeInTheDocument();
    expect(within(dialog).queryByText(/could not be removed/)).toBeNull();
    expect(dialog.querySelector(".result-icon")).toHaveClass("is-error");
    expect(within(dialog).queryByText("Applied changes")).toBeNull();
    expect(
      within(dialog).queryByText(/to finish applying these changes/),
    ).toBeNull();
    expect(
      within(dialog).queryByRole("button", { name: "Relaunch Finder & Dock" }),
    ).toBeNull();
  });

  it("reports a failed plan beside the pending action bar", async () => {
    const user = userEvent.setup();
    feed.debloatPlan.mockRejectedValueOnce(new Error("plan denied"));
    renderPage();
    await screen.findByText("Diagnostic reporting");
    await user.click(
      screen.getByRole("switch", { name: "Toggle Diagnostic reporting" }),
    );
    await user.click(screen.getByRole("button", { name: "Review changes" }));

    expect(
      await screen.findByText("Changes could not be reviewed"),
    ).toBeInTheDocument();
    expect(screen.getByText("plan denied")).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByText("1 pending change")).toBeInTheDocument();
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

  it("ends a run restore in the shared result dialog after closing history", async () => {
    const user = userEvent.setup();
    feed.debloatRestore.mockReset().mockResolvedValue({
      ...record,
      id: "run-restore",
      kind: "restore",
      items: [
        { ...historyItem, before_label: "Disabled", after_label: "Enabled" },
      ],
    });
    renderPage();
    await screen.findByText("Diagnostic reporting");
    await user.click(screen.getByRole("button", { name: /History \(1\)/ }));
    const history = await screen.findByRole("dialog", {
      name: "Change history",
    });
    await user.click(within(history).getByRole("button", { name: /Apply/i }));
    await user.click(
      within(history).getByRole("button", { name: "Restore this run" }),
    );
    await waitFor(() =>
      expect(useConfirmStore.getState().request).not.toBeNull(),
    );
    useConfirmStore.getState().settle(true);

    const result = await screen.findByRole("dialog", {
      name: "Restore finished",
    });
    expect(
      screen.queryByRole("dialog", { name: "Change history" }),
    ).not.toBeInTheDocument();
    expect(within(result).getByText("1 restored, 0 failed.")).toBeVisible();
    expect(within(result).getByText("Restored settings")).toBeVisible();
    expect(feed.debloatRestore).toHaveBeenCalledWith(
      "run-1",
      [historyItem.tweak_id],
      true,
    );
  });

  it("reports a single-item restore on that item's row and keeps history open", async () => {
    const user = userEvent.setup();
    feed.debloatRestore.mockReset().mockResolvedValue({
      ...record,
      id: "run-restore",
      kind: "restore",
      items: [
        { ...historyItem, before_label: "Disabled", after_label: "Enabled" },
      ],
    });
    renderPage();
    await screen.findByText("Diagnostic reporting");
    await user.click(screen.getByRole("button", { name: /History \(1\)/ }));
    const history = await screen.findByRole("dialog", {
      name: "Change history",
    });
    await user.click(within(history).getByRole("button", { name: /Apply/i }));
    await user.click(within(history).getByRole("button", { name: "Restore" }));
    await waitFor(() =>
      expect(useConfirmStore.getState().request).not.toBeNull(),
    );
    useConfirmStore.getState().settle(true);

    const callout = await waitFor(() => {
      const node = document.querySelector<HTMLElement>(".floating-callout");
      expect(node).not.toBeNull();
      return node!;
    });
    expect(callout).toHaveAttribute("role", "status");
    expect(callout).toHaveTextContent("Restored to Enabled.");
    expect(
      screen.queryByRole("dialog", { name: "Restore finished" }),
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

  it("renders when its progress listener cannot subscribe", async () => {
    feed.listenerFails = true;
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    try {
      renderPage();
      await waitFor(() => expect(warn).toHaveBeenCalled());
      expect(await screen.findByText("macOS 27.2")).toBeInTheDocument();
    } finally {
      warn.mockRestore();
    }
  });
});
