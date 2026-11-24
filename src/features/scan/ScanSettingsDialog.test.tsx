import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { Settings } from "@/lib/types";
import ScanSettingsDialog from "./ScanSettingsDialog";

const state = vi.hoisted(() => ({
  settings: null as unknown as Settings,
  saved: null as Settings | null,
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      settingsGet: async () => state.settings,
      settingsSet: async (next: Settings) => {
        state.saved = next;
        return next;
      },
    },
  };
});

const settings = (): Settings => ({
  format: 1,
  theme: "system",
  locale: null,
  chart: "sunburst",
  chart_depth: 4,
  chart_max_children: 12,
  chart_metric: "allocated",
  include_hidden: true,
  cross_filesystems: false,
  exclude_patterns: ["**/node_modules/**"],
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
});

function renderDialog() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <ScanSettingsDialog
        trigger={<button type="button">Open scan settings</button>}
      />
    </QueryClientProvider>,
  );
  return {
    trigger: screen.getByRole("button", { name: "Open scan settings" }),
  };
}

describe("ScanSettingsDialog", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    state.settings = settings();
    state.saved = null;
  });

  it("shows the scanning options from Settings", async () => {
    const { trigger } = renderDialog();
    await userEvent.click(trigger);

    expect(
      await screen.findByRole("dialog", { name: "Scan settings" }),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole("checkbox", { name: "Include hidden files" }),
    ).toBeChecked();
    expect(
      screen.getByRole("checkbox", { name: "Cross filesystem boundaries" }),
    ).not.toBeChecked();
    expect(
      screen.getByRole("checkbox", {
        name: "Keep scan results live after completion",
      }),
    ).toBeChecked();
    expect(screen.getByLabelText("Exclude patterns")).toHaveValue(
      "**/node_modules/**",
    );
    expect(screen.getByLabelText("Exclude patterns")).toHaveAttribute(
      "placeholder",
      "**/node_modules/**\n**/.git/objects/**",
    );
  });

  it("saves edits with the rest of the settings and closes", async () => {
    const { trigger } = renderDialog();
    await userEvent.click(trigger);
    await screen.findByRole("checkbox", { name: "Include hidden files" });

    await userEvent.click(
      screen.getByRole("checkbox", { name: "Include hidden files" }),
    );
    fireEvent.change(screen.getByLabelText("Exclude patterns"), {
      target: { value: "**/target/**\n\n  **/.git/**  " },
    });
    await userEvent.click(screen.getByRole("button", { name: "Save changes" }));

    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
    expect(state.saved).toMatchObject({
      include_hidden: false,
      cross_filesystems: false,
      live_updates: true,
      exclude_patterns: ["**/target/**", "**/.git/**"],
      theme: "system",
      max_snapshots: 25,
    });
  });

  it("returns focus to its trigger when dismissed", async () => {
    const { trigger } = renderDialog();
    await userEvent.click(trigger);
    await screen.findByRole("dialog", { name: "Scan settings" });

    await userEvent.keyboard("{Escape}");

    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
    expect(trigger).toHaveFocus();
  });
});
