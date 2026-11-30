import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { Settings } from "@/lib/types";
import ScanSettingsDialog from "./ScanSettingsDialog";

const state = vi.hoisted(() => ({
  settings: null as unknown as Settings,
  saved: null as Settings | null,
  pickedFolder: null as string | null,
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
      pickFolder: async () => state.pickedFolder,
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
    state.pickedFolder = null;
  });

  it("shows the scanning options from Settings", async () => {
    const { trigger } = renderDialog();
    await userEvent.click(trigger);

    expect(
      await screen.findByRole("dialog", { name: "Scan settings" }),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole("switch", { name: "Include hidden files" }),
    ).toBeChecked();
    expect(
      screen.getByRole("switch", { name: "Cross filesystem boundaries" }),
    ).not.toBeChecked();
    expect(
      screen.getByRole("switch", {
        name: "Keep scan results live after completion",
      }),
    ).toBeChecked();
    expect(screen.getByText("**/node_modules/**")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "node_modules" }),
    ).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByRole("button", { name: ".git" })).toHaveAttribute(
      "aria-pressed",
      "false",
    );
  });

  it("toggles presets, adds folders and custom rules, validates globs, and saves", async () => {
    const user = userEvent.setup();
    state.pickedFolder = "/Users/demo/VMs";
    const { trigger } = renderDialog();
    await user.click(trigger);
    await screen.findByRole("switch", { name: "Include hidden files" });

    await user.click(
      screen.getByRole("switch", { name: "Include hidden files" }),
    );
    await user.click(screen.getByRole("button", { name: "node_modules" }));
    expect(screen.queryByText("**/node_modules/**")).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: ".git" }));
    await user.click(
      screen.getByRole("button", { name: "Choose folder to exclude" }),
    );

    const input = screen.getByLabelText("Exclude patterns");
    await user.type(input, "[[bad{Enter}");
    expect(screen.getByRole("alert")).toHaveTextContent(/unclosed/i);

    await user.clear(input);
    await user.type(input, "*.tmp{Enter}");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Save changes" }));

    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
    expect(state.saved).toMatchObject({
      include_hidden: false,
      cross_filesystems: false,
      live_updates: true,
      exclude_patterns: [".git", "/Users/demo/VMs", "*.tmp"],
      theme: "system",
      max_snapshots: 25,
    });
  });

  it("removes an individual exclude rule", async () => {
    const user = userEvent.setup();
    const { trigger } = renderDialog();
    await user.click(trigger);
    await screen.findByText("**/node_modules/**");

    await user.click(
      screen.getByRole("button", { name: "Remove **/node_modules/**" }),
    );
    expect(screen.queryByText("**/node_modules/**")).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Save changes" }));
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
    );
    expect(state.saved?.exclude_patterns).toEqual([]);
  });

  it("renders cached settings immediately on open without flashing a loading state", async () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    client.setQueryData(["settings"], settings());
    render(
      <QueryClientProvider client={client}>
        <ScanSettingsDialog
          trigger={<button type="button">Open scan settings</button>}
        />
      </QueryClientProvider>,
    );

    await userEvent.click(
      screen.getByRole("button", { name: "Open scan settings" }),
    );
    expect(
      screen.getByRole("switch", { name: "Include hidden files" }),
    ).toBeChecked();
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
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
