import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { FeedbackProvider } from "@/lib/feedback";
import { useAppStore } from "@/lib/store";
import type { AccessStatus } from "@/lib/types";
import AccessNotice, { AccessSettings } from "./AccessNotice";

const feed = vi.hoisted(() => ({
  access: {
    platform: "macos",
    full_disk_access: false,
    checked_at: "2026-11-11T10:00:00Z",
    probes: [],
  } as AccessStatus,
  isTauri: true,
  openPrivacySettings: vi.fn(),
  relaunch: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => feed.isTauri,
    api: {
      ...actual.api,
      accessStatus: async () => feed.access,
      openPrivacySettings: feed.openPrivacySettings,
      relaunch: feed.relaunch,
    },
  };
});

function renderNotice(variant: "banner" | "inline", homeDir?: string) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <FeedbackProvider>
          <AccessNotice variant={variant} homeDir={homeDir} />
        </FeedbackProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
  return client;
}

function renderSettings() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <FeedbackProvider>
          <AccessSettings />
        </FeedbackProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("AccessNotice", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    localStorage.clear();
    useAppStore.setState({ platform: "macos" });
    feed.isTauri = true;
    feed.access = {
      platform: "macos",
      full_disk_access: false,
      checked_at: "2026-11-11T10:00:00Z",
      probes: [],
    };
    feed.openPrivacySettings.mockReset();
    feed.openPrivacySettings.mockResolvedValue(undefined);
    feed.relaunch.mockReset();
    feed.relaunch.mockResolvedValue(undefined);
  });

  it("explains the missing access and offers the settings action", async () => {
    renderNotice("banner");

    expect(
      await screen.findByText("DustBunny can see only part of this computer"),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Open System Settings" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Check again" }),
    ).toBeInTheDocument();

    await userEvent.click(
      screen.getByRole("button", { name: "Open System Settings" }),
    );
    expect(feed.openPrivacySettings).toHaveBeenCalledTimes(1);
  });

  it("keeps a settings failure beside the notice's action", async () => {
    feed.openPrivacySettings.mockRejectedValue(new Error("no settings"));
    renderNotice("banner");
    await screen.findByText("DustBunny can see only part of this computer");

    await userEvent.click(
      screen.getByRole("button", { name: "Open System Settings" }),
    );

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("System Settings did not open");
    expect(alert).toHaveTextContent("no settings");
    expect(alert.closest(".access-notice-actions")).not.toBeNull();
  });

  it("swaps to the success line once access is granted", async () => {
    renderNotice("banner", "/Users/me");
    await screen.findByText("DustBunny can see only part of this computer");

    feed.access = {
      ...feed.access,
      full_disk_access: true,
      checked_at: "2026-11-11T10:05:00Z",
    };
    await userEvent.click(screen.getByRole("button", { name: "Check again" }));

    expect(
      await screen.findByText("Full Disk Access is on"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText("DustBunny can see only part of this computer"),
    ).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Rescan" })).toBeInTheDocument();
  });

  it("dismisses the banner for later visits", async () => {
    renderNotice("banner");
    await screen.findByText("DustBunny can see only part of this computer");

    await userEvent.click(screen.getByRole("button", { name: "Not now" }));

    await waitFor(() =>
      expect(
        screen.queryByText("DustBunny can see only part of this computer"),
      ).not.toBeInTheDocument(),
    );
    expect(localStorage.getItem("dustbunny.accessNoticeDismissedAt")).not.toBe(
      null,
    );
  });

  it("keeps quiet when access is unknown", async () => {
    feed.access = { ...feed.access, full_disk_access: null };
    const client = renderNotice("banner");
    await client.refetchQueries({ queryKey: ["accessStatus"] });

    expect(
      screen.queryByText("DustBunny can see only part of this computer"),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByText("Full Disk Access is on"),
    ).not.toBeInTheDocument();
  });

  it("shows the cleanup note only while access is denied", async () => {
    const client = renderNotice("inline");

    expect(
      await screen.findByText(
        "Some app caches are protected by macOS. Grant Full Disk Access to include them.",
      ),
    ).toBeInTheDocument();

    feed.access = { ...feed.access, full_disk_access: true };
    await client.refetchQueries({ queryKey: ["accessStatus"] });

    await waitFor(() =>
      expect(
        screen.queryByText(
          "Some app caches are protected by macOS. Grant Full Disk Access to include them.",
        ),
      ).not.toBeInTheDocument(),
    );
  });
});

describe("AccessSettings", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    localStorage.clear();
    useAppStore.setState({ platform: "macos" });
    feed.access = {
      platform: "macos",
      full_disk_access: false,
      checked_at: "2026-11-11T10:00:00Z",
      probes: [],
    };
    feed.relaunch.mockReset();
    feed.relaunch.mockResolvedValue(undefined);
  });

  it("reports the status and can relaunch the app", async () => {
    renderSettings();

    const status = await screen.findByText("Not granted");
    expect(status).toHaveClass("tag", "warning");
    expect(
      screen.getByRole("button", { name: "Open System Settings" }),
    ).toHaveClass("primary");
    expect(
      screen.getByRole("button", { name: "Check again" }),
    ).toBeInTheDocument();
    await userEvent.click(
      screen.getByRole("button", { name: "Relaunch DustBunny" }),
    );
    expect(feed.relaunch).toHaveBeenCalledTimes(1);
  });

  it("keeps a relaunch failure beside its controls", async () => {
    feed.relaunch.mockRejectedValue(new Error("no relaunch"));
    renderSettings();
    await screen.findByText("Not granted");

    await userEvent.click(
      screen.getByRole("button", { name: "Relaunch DustBunny" }),
    );

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Something went wrong.");
    expect(alert).toHaveTextContent("no relaunch");
    expect(alert.closest(".access-settings-actions")).not.toBeNull();
  });

  it("shows a live status tag and filled controls once access is granted", async () => {
    feed.access = { ...feed.access, full_disk_access: true };
    renderSettings();

    const status = await screen.findByText("Granted");
    expect(status).toHaveClass("tag", "live");
    expect(
      screen.getByRole("button", { name: "Open System Settings" }),
    ).not.toHaveClass("subtle");
    expect(
      screen.getByRole("button", { name: "Relaunch DustBunny" }),
    ).not.toHaveClass("ghost");
  });

  it("is not part of the settings on other platforms", async () => {
    useAppStore.setState({ platform: "linux" });
    renderSettings();

    await waitFor(() =>
      expect(screen.queryByText("Full Disk Access")).not.toBeInTheDocument(),
    );
  });
});
