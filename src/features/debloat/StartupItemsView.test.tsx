import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { FeedbackProvider } from "@/lib/feedback";
import { useAppStore } from "@/lib/store";
import type {
  InstalledAppRecord,
  StartupItem,
  StartupPlan,
  SystemExtensionItem,
} from "@/lib/types";
import StartupItemsView from "./StartupItemsView";

const feed = vi.hoisted(() => ({
  items: [] as StartupItem[],
  extensions: [] as SystemExtensionItem[],
  loginItems: vi.fn<() => Promise<SystemExtensionItem[]>>(),
  apps: [] as InstalledAppRecord[],
  appsIcon: vi.fn(),
  startupPlan: vi.fn(),
  startupApply: vi.fn(),
  startupTrashOrphans: vi.fn(),
  appsExtensionToggle: vi.fn(),
  appsExtensionRemove: vi.fn(),
  revealPath: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    api: {
      ...actual.api,
      startupList: async () => feed.items,
      appsExtensionsList: async () => feed.extensions,
      appsLoginItemsList: feed.loginItems,
      appsList: async () => feed.apps,
      appsIcon: feed.appsIcon,
      startupPlan: feed.startupPlan,
      startupApply: feed.startupApply,
      startupTrashOrphans: feed.startupTrashOrphans,
      appsExtensionToggle: feed.appsExtensionToggle,
      appsExtensionRemove: feed.appsExtensionRemove,
      revealPath: feed.revealPath,
    },
  };
});

function renderView(onHistoryUpdated?: () => void) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <FeedbackProvider>
        <StartupItemsView onHistoryUpdated={onHistoryUpdated} />
      </FeedbackProvider>
    </QueryClientProvider>,
  );
}

describe("StartupItemsView", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    useAppStore.setState({ platform: "macos" });
    feed.apps = [];
    feed.extensions = [];
    feed.loginItems.mockReset().mockResolvedValue([]);
    feed.appsIcon.mockReset().mockResolvedValue(null);
    feed.startupPlan.mockReset();
    feed.startupApply.mockReset();
    feed.startupTrashOrphans.mockReset();
    feed.appsExtensionToggle.mockReset();
    feed.appsExtensionRemove.mockReset();
    feed.revealPath.mockReset();
    feed.items = [
      {
        id: "macos:user:com.adobe.GC.Invoker-1.0",
        label: "com.adobe.GC.Invoker-1.0",
        app_name: "Adobe",
        kind: "mac_launch_agent",
        scope: "user",
        enabled: true,
        orphaned: true,
        requires_admin: false,
        definition_path:
          "/Users/me/Library/LaunchAgents/com.adobe.GC.Invoker-1.0.plist",
        executable_path: "/Applications/Adobe/GCInvoker",
        run_at_load: true,
        keep_alive: false,
      },
      {
        id: "macos:system:com.docker.vmnetd",
        label: "com.docker.vmnetd",
        app_name: "Docker",
        kind: "mac_launch_daemon",
        scope: "system",
        enabled: false,
        orphaned: false,
        requires_admin: true,
        definition_path: "/Library/LaunchDaemons/com.docker.vmnetd.plist",
        executable_path: "/Library/PrivilegedHelperTools/com.docker.vmnetd",
        run_at_load: true,
        keep_alive: true,
      },
    ];
  });

  it("filters by Orphaned and Enabled and queues toggle changes for review", async () => {
    const plan: StartupPlan = {
      token: "plan-1",
      requires_admin: false,
      items: [
        {
          id: "macos:user:com.adobe.GC.Invoker-1.0",
          label: "com.adobe.GC.Invoker-1.0",
          app_name: "Adobe",
          kind: "mac_launch_agent",
          scope: "user",
          current_enabled: true,
          desired_enabled: false,
          requires_admin: false,
          definition_path:
            "/Users/me/Library/LaunchAgents/com.adobe.GC.Invoker-1.0.plist",
          action_summary: "Disable com.adobe.GC.Invoker-1.0",
        },
      ],
    };
    feed.startupPlan.mockResolvedValue(plan);
    feed.startupApply.mockResolvedValue({
      id: "hist-1",
      kind: "apply",
      started_at: "2026-11-29T00:00:00Z",
      finished_at: "2026-11-29T00:00:01Z",
      platform: "macos",
      os_name: "macos",
      dry_run: false,
      status: "completed",
      items: [{ status: "changed" }],
      warnings: [],
      requires_restart: "none",
      requested: 1,
    });

    const onUpdated = vi.fn();
    renderView(onUpdated);

    expect(
      await screen.findByText(/com\.adobe\.GC\.Invoker-1\.0/),
    ).toBeInTheDocument();
    expect(screen.getByText(/com\.docker\.vmnetd/)).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Orphaned" }));
    expect(
      screen.getByText(/com\.adobe\.GC\.Invoker-1\.0/),
    ).toBeInTheDocument();
    expect(screen.queryByText(/com\.docker\.vmnetd/)).not.toBeInTheDocument();

    await userEvent.click(screen.getByRole("switch", { name: "Toggle Adobe" }));
    await userEvent.click(
      screen.getByRole("button", { name: /Review changes/i }),
    );

    await waitFor(() => expect(feed.startupPlan).toHaveBeenCalledTimes(1));
    expect(
      await screen.findByText("Review startup changes"),
    ).toBeInTheDocument();

    await userEvent.click(
      screen.getByRole("button", { name: /Apply changes/i }),
    );
    await waitFor(() =>
      expect(feed.startupApply).toHaveBeenCalledWith("plan-1"),
    );
    expect(onUpdated).toHaveBeenCalledTimes(1);
    expect(
      await screen.findByText("Startup changes applied"),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        (content) =>
          content.replace(/[\u2066\u2069]/g, "") === "Updated 1 startup item.",
      ),
    ).toBeInTheDocument();
  });

  it("trashes user-scope orphaned entries through confirmation dialog", async () => {
    feed.startupTrashOrphans.mockResolvedValue({
      token: "trash-1",
      removed: 1,
      failed: 0,
      bytes: 512,
      errors: [],
      finished_at: "2026-11-29T00:00:00Z",
      trashed: 1,
      backup_path: null,
    });

    renderView();

    const cleanBtn = await screen.findByRole("button", {
      name: /Clean .*1.* orphan/,
    });
    await userEvent.click(cleanBtn);

    expect(
      await screen.findByText("Move orphaned entries to Trash?"),
    ).toBeInTheDocument();
    await userEvent.click(
      screen.getByRole("button", { name: "Move to Trash" }),
    );

    await waitFor(() =>
      expect(feed.startupTrashOrphans).toHaveBeenCalledWith([
        "macos:user:com.adobe.GC.Invoker-1.0",
      ]),
    );
    expect(await screen.findByText("1 item moved to Trash")).toBeVisible();
    expect(
      screen.queryByRole("button", { name: "Show saved copy" }),
    ).not.toBeInTheDocument();
  });

  describe("orphaned Windows registry entries", () => {
    const cleanOrphans = async () => {
      useAppStore.setState({ platform: "windows" });
      feed.items = ["SignalRgb", "RiotClient"].map((name) => ({
        id: `win:run:HKCU:${name}`,
        label: name,
        app_name: name,
        kind: "windows_run_key",
        scope: "user",
        enabled: true,
        orphaned: true,
        requires_admin: false,
        definition_path: `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\\${name}`,
        executable_path: `C:\\Gone\\${name}.exe`,
        run_at_load: true,
        keep_alive: false,
      }));
      renderView();
      await userEvent.click(
        await screen.findByRole("button", { name: /Clean .*2.* orphans/ }),
      );
      expect(
        await screen.findByRole("dialog", {
          name: "Remove orphaned startup entries?",
        }),
      ).not.toHaveTextContent("Trash");
      await userEvent.click(
        screen.getByRole("button", { name: "Remove entries" }),
      );
    };

    it("reports removed entries without mentioning the Trash and shows the saved copy", async () => {
      const backup = "C:\\Data\\startup-backups\\startup.reg";
      feed.revealPath.mockResolvedValue(undefined);
      feed.startupTrashOrphans.mockResolvedValue({
        token: "t",
        removed: 2,
        failed: 0,
        bytes: 0,
        errors: [],
        finished_at: "2026-12-20T00:00:00Z",
        trashed: 0,
        backup_path: backup,
      });
      await cleanOrphans();

      const dialog = await screen.findByRole("dialog", {
        name: "Orphaned entries removed",
      });
      expect(dialog).toHaveTextContent(/2\S* startup entries removed/);
      expect(dialog).not.toHaveTextContent("Trash");
      await userEvent.click(
        screen.getByRole("button", { name: "Show saved copy" }),
      );
      expect(feed.revealPath).toHaveBeenCalledWith(backup);
    });

    it("does not call a run that removed nothing a success", async () => {
      feed.startupTrashOrphans.mockResolvedValue({
        token: "t",
        removed: 0,
        failed: 2,
        bytes: 0,
        errors: [
          { path: "HKCU\\Run\\SignalRgb", message: "Access is denied." },
        ],
        finished_at: "2026-12-20T00:00:00Z",
        trashed: 0,
        backup_path: null,
      });
      await cleanOrphans();

      const dialog = await screen.findByRole("dialog", {
        name: "Could not remove orphaned entries",
      });
      expect(dialog).toHaveTextContent("Access is denied.");
      expect(dialog).not.toHaveTextContent("Trash");
    });
  });

  it("merges macOS login items and app extensions with an Extensions filter and app icons, deduplicating launch agents", async () => {
    feed.apps = [
      {
        id: "com.raycast.macos",
        name: "Raycast",
        version: "1.0",
        publisher: null,
        install_path: "/Applications/Raycast.app",
        source: "app_bundle",
        bundle_bytes: 100,
        data_bytes: 0,
        review_bytes: 0,
        total_bytes: 100,
        last_used: null,
        running: false,
        protected: false,
        artifacts: [],
      },
    ];
    feed.appsIcon.mockResolvedValue("data:image/png;base64,abc");
    feed.extensions = [
      {
        id: "dup-agent",
        name: "Duplicate Agent",
        kind: "launch_agent",
        scope: "user",
        enabled: true,
        toggleable: true,
        removable: false,
        path: "/Users/me/Library/LaunchAgents/dup.plist",
        detail: "com.dup.agent",
      },
      {
        id: "btm:com.raycast.macos.launcher",
        name: "Raycast Launcher",
        kind: "login_item",
        scope: "user",
        enabled: true,
        toggleable: false,
        removable: false,
        path: "/Applications/Raycast.app/Contents/Library/LoginItems/Launcher.app",
        detail: "com.raycast.macos.launcher",
        bundle_id: "com.raycast.macos.launcher",
      },
      {
        id: "pluginkit:com.raycast.macos.safari",
        name: "Raycast Safari Helper",
        kind: "safari_extension",
        scope: "user",
        enabled: true,
        toggleable: true,
        removable: false,
        path: "/Applications/Raycast.app/Contents/PlugIns/Safari.appex",
        detail: "com.raycast.macos.safari",
        bundle_id: "com.raycast.macos.safari",
      },
    ];
    feed.appsExtensionToggle.mockResolvedValue(undefined);

    const { container } = renderView();

    expect(await screen.findByText("Raycast Launcher")).toBeInTheDocument();
    expect(screen.getByText("Raycast Safari Helper")).toBeInTheDocument();
    expect(screen.queryByText("Duplicate Agent")).not.toBeInTheDocument();

    await waitFor(() =>
      expect(feed.appsIcon).toHaveBeenCalledWith("com.raycast.macos", 64),
    );
    const img = container.querySelector(
      ".apps-row-icon-img",
    ) as HTMLImageElement | null;
    expect(img?.getAttribute("src")).toBe("data:image/png;base64,abc");

    await userEvent.click(screen.getByRole("button", { name: "Extensions" }));
    expect(screen.getByText("Raycast Safari Helper")).toBeInTheDocument();
    expect(screen.queryByText("Raycast Launcher")).not.toBeInTheDocument();
    expect(
      screen.queryByText("com.adobe.GC.Invoker-1.0"),
    ).not.toBeInTheDocument();

    await userEvent.click(
      screen.getByRole("switch", {
        name: "Toggle Raycast Safari Helper",
      }),
    );
    await waitFor(() =>
      expect(feed.appsExtensionToggle).toHaveBeenCalledWith(
        "pluginkit:com.raycast.macos.safari",
        false,
      ),
    );
  });

  it("reports a failed extension toggle on its row and a failed plan in the panel", async () => {
    feed.extensions = [
      {
        id: "pluginkit:com.raycast.macos.safari",
        name: "Raycast Safari Helper",
        kind: "safari_extension",
        scope: "user",
        enabled: true,
        toggleable: true,
        removable: false,
        path: "/Applications/Raycast.app/Contents/PlugIns/Safari.appex",
        detail: "com.raycast.macos.safari",
        bundle_id: "com.raycast.macos.safari",
      },
    ];
    feed.appsExtensionToggle.mockRejectedValue(new Error("toggle denied"));
    feed.startupPlan.mockRejectedValue(new Error("plan denied"));

    renderView();

    await screen.findByText("Raycast Safari Helper");
    await userEvent.click(
      screen.getByRole("switch", { name: "Toggle Raycast Safari Helper" }),
    );
    const rowReport = await screen.findByText("toggle denied");
    expect(rowReport.closest(".row-feedback")).not.toBeNull();
    expect(rowReport.closest(".startup-row")).toBeNull();

    await userEvent.click(screen.getByRole("switch", { name: "Toggle Adobe" }));
    await userEvent.click(
      screen.getByRole("button", { name: /Review changes/i }),
    );
    expect(
      await screen.findByText("Could not prepare startup plan"),
    ).toBeInTheDocument();
    expect(screen.getByText("plan denied")).toBeInTheDocument();
  });

  describe("login items", () => {
    const extension: SystemExtensionItem = {
      id: "pluginkit:com.acme.share",
      name: "Acme Share",
      kind: "app_extension",
      scope: "user",
      enabled: true,
      toggleable: true,
      removable: false,
      path: null,
      detail: null,
      bundle_id: "com.acme.share",
    };
    const loginItem: SystemExtensionItem = {
      ...extension,
      id: "btm:com.acme.helper",
      name: "Acme Helper",
      kind: "login_item",
      toggleable: false,
      bundle_id: "com.acme.helper",
    };
    const showButton = () =>
      screen.queryByRole("button", { name: "Show login items" });

    it("reads them only when asked, and not again after a toggle", async () => {
      feed.extensions = [extension];
      feed.appsExtensionToggle.mockResolvedValue(undefined);
      feed.loginItems.mockResolvedValue([loginItem]);
      renderView();

      expect(await screen.findByText("Acme Share")).toBeInTheDocument();
      await userEvent.click(screen.getByRole("button", { name: "Refresh" }));
      expect(feed.loginItems).not.toHaveBeenCalled();

      await userEvent.click(showButton()!);
      expect(await screen.findByText("Acme Helper")).toBeInTheDocument();
      expect(showButton()).not.toBeInTheDocument();

      feed.extensions = [{ ...extension, enabled: false }];
      await userEvent.click(screen.getByRole("switch", { name: /Acme Share/ }));
      await waitFor(() =>
        expect(
          screen.getByRole("switch", { name: /Acme Share/ }),
        ).not.toBeChecked(),
      );
      expect(feed.loginItems).toHaveBeenCalledTimes(1);
    });

    it("keeps the button and says so when macOS refuses", async () => {
      feed.loginItems.mockRejectedValue(new Error("refused"));
      renderView();

      await userEvent.click(
        await screen.findByRole("button", { name: "Show login items" }),
      );
      expect(
        await screen.findByText("Login items were not loaded"),
      ).toBeInTheDocument();
      expect(showButton()).toBeInTheDocument();
    });

    it("says when there are none", async () => {
      renderView();

      await userEvent.click(
        await screen.findByRole("button", { name: "Show login items" }),
      );
      expect(
        await screen.findByText("No third-party login items found."),
      ).toBeInTheDocument();
    });
  });

  it("hides the Extensions filter on non-macOS platforms", async () => {
    useAppStore.setState({ platform: "windows" });
    renderView();
    expect(
      await screen.findByText(/com\.adobe\.GC\.Invoker-1\.0/),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Extensions" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Show login items" }),
    ).not.toBeInTheDocument();
  });
});
