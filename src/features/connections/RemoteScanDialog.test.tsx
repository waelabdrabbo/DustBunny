import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { CloudStatus, SshProbeResponse } from "@/lib/types";
import RemoteScanDialog from "./RemoteScanDialog";

const feed = vi.hoisted(() => ({
  status: null as unknown as CloudStatus,
  probe: null as unknown as SshProbeResponse,
  startScan: vi.fn(),
  sshTest: vi.fn(),
  sshTrust: vi.fn(),
  cloudConnect: vi.fn(),
  cloudBrowse: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    onCloudConnect: async () => () => {},
    isTauri: () => true,
    api: {
      ...actual.api,
      cloudStatus: async () => feed.status,
      startScan: feed.startScan,
      sshTest: feed.sshTest,
      sshTrust: feed.sshTrust,
      cloudConnect: feed.cloudConnect,
      cloudConnectCancel: vi.fn(),
      cloudBrowse: feed.cloudBrowse,
      sshDirs: async () => ({ path: "~", dirs: [] }),
      pickFile: async () => null,
    },
  };
});

const missing: CloudStatus = {
  installed: false,
  version: null,
  path: null,
  config_path: null,
  remotes: [],
  local_sync: [],
  error: null,
};

const installed: CloudStatus = {
  installed: true,
  version: "1.66.0",
  path: "/opt/homebrew/bin/rclone",
  config_path: "/Users/me/.config/rclone/rclone.conf",
  remotes: [{ name: "gdrive", provider: "drive", description: null }],
  local_sync: [],
  error: null,
};

function renderDialog() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <RemoteScanDialog open onOpenChange={() => {}} />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

async function openCloudTab() {
  await userEvent.click(screen.getByRole("tab", { name: /cloud drives/i }));
  return screen.findByRole("tabpanel", { name: /cloud drives/i });
}

describe("RemoteScanDialog", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.status = missing;
    feed.startScan.mockReset();
    feed.sshTest.mockReset();
    feed.sshTrust.mockReset();
    feed.cloudConnect.mockReset();
    feed.cloudBrowse.mockReset();
    feed.cloudBrowse.mockResolvedValue([]);
  });

  it("puts the caret in the first field when it opens", async () => {
    renderDialog();
    const host = await screen.findByLabelText(/host/i);
    await waitFor(() => expect(host).toHaveFocus());
  });

  it("opens on SSH and explains how to install rclone on the cloud tab", async () => {
    renderDialog();
    expect(
      await screen.findByRole("tabpanel", { name: /ssh server/i }),
    ).toBeInTheDocument();
    const cloud = await openCloudTab();
    expect(
      await within(cloud).findByText(/rclone is not installed/i),
    ).toBeInTheDocument();
    expect(within(cloud).getByText(/install rclone/)).toBeInTheDocument();
    const checkAgain = within(cloud).getByRole("button", {
      name: "Check again",
    });
    const guide = within(cloud).getByRole("button", { name: "Install guide" });
    expect(checkAgain).toHaveTextContent("Check again");
    expect(guide).toHaveTextContent("Install guide");
    expect(
      screen.getAllByRole("button", { name: /check again/i }),
    ).toHaveLength(1);
  });

  it("copies the install command and swaps the control to its copied state", async () => {
    const user = userEvent.setup();
    const writeText = vi.spyOn(navigator.clipboard, "writeText");
    renderDialog();
    const cloud = await openCloudTab();
    const command = await within(cloud).findByText(/rclone/i, {
      selector: "code",
    });
    const copy = within(cloud).getByRole("button", {
      name: /copy install command/i,
    });
    const before = copy.innerHTML;

    await user.click(copy);

    expect(writeText).toHaveBeenCalledWith(command.textContent);
    await waitFor(() => expect(copy.innerHTML).not.toBe(before));
  });

  it("shows configured cloud remotes and scans one", async () => {
    feed.status = installed;
    feed.startScan.mockResolvedValue({ id: "scan-cloud" });
    renderDialog();
    const cloud = await openCloudTab();
    const row = await within(cloud).findByText("gdrive");
    expect(row).toBeInTheDocument();
    await userEvent.click(
      within(cloud).getAllByRole("button", { name: /^scan$/i })[0]!,
    );
    expect(feed.startScan).toHaveBeenCalledWith({
      roots: [],
      source: { kind: "cloud", remote: "gdrive", path: "", provider: "drive" },
      save: true,
    });
  });

  it("reports a failed remote scan inline in the dialog", async () => {
    feed.status = installed;
    feed.startScan.mockRejectedValue(new Error("could not reach server"));
    renderDialog();
    const cloud = await openCloudTab();
    await userEvent.click(
      within(cloud).getAllByRole("button", { name: /^scan$/i })[0]!,
    );

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("The scan could not be started.");
    expect(alert).toHaveTextContent("could not reach server");
    expect(screen.getByRole("dialog")).toContainElement(alert);
  });

  it("keeps the newest folder listing when an older browse answers last", async () => {
    feed.status = installed;
    const answers: Array<(dirs: unknown[]) => void> = [];
    feed.cloudBrowse.mockImplementation(
      () =>
        new Promise((resolve) => {
          answers.push(resolve);
        }),
    );
    renderDialog();
    const cloud = await openCloudTab();
    await userEvent.click(
      await within(cloud).findByRole("button", { name: /^browse$/i }),
    );

    const browsing = await screen.findByRole("dialog", {
      name: /browse the cloud drive/i,
    });
    const pathField = within(browsing).getByLabelText("Folder path");
    await userEvent.clear(pathField);
    await userEvent.type(pathField, "/alpha");
    await userEvent.click(within(browsing).getByRole("button", { name: "Go" }));
    await waitFor(() => expect(answers).toHaveLength(2));

    answers[1]!([{ name: "inside-alpha", path: "/alpha/x", is_bucket: false }]);
    expect(
      await within(browsing).findByText("inside-alpha"),
    ).toBeInTheDocument();

    answers[0]!([{ name: "stale-folder", path: "/stale", is_bucket: false }]);
    await waitFor(() =>
      expect(within(browsing).queryByText("stale-folder")).toBeNull(),
    );
    expect(within(browsing).getByText("inside-alpha")).toBeInTheDocument();
  });

  it("reuses an existing rclone remote instead of recreating it", async () => {
    feed.status = installed;
    feed.cloudConnect.mockResolvedValue({ started: false, remote: "gdrive" });
    renderDialog();
    const cloud = await openCloudTab();
    await userEvent.click(
      await within(cloud).findByRole("button", {
        name: /connect google drive/i,
      }),
    );
    await waitFor(() =>
      expect(feed.cloudConnect).toHaveBeenCalledWith("google_drive"),
    );
    expect(
      await screen.findByText(/browse the cloud drive/i),
    ).toBeInTheDocument();
  });

  it("tests an SSH host, trusts its key, and starts the scan", async () => {
    feed.sshTest
      .mockResolvedValueOnce({
        status: "host_key_unknown",
        token: "token-1",
        host: "example.com",
        port: 22,
        algorithm: "ssh-ed25519",
        fingerprint: "SHA256:abc",
        public_key: "ssh-ed25519 AAAA",
      })
      .mockResolvedValueOnce({
        status: "ok",
        home_dir: "/home/me",
        resolved_root: "/srv/data",
        banner: null,
      });
    feed.sshTrust.mockResolvedValue(undefined);
    feed.startScan.mockResolvedValue({ id: "scan-ssh" });
    renderDialog();
    const form = await screen.findByRole("tabpanel", { name: /ssh server/i });
    await userEvent.type(within(form).getByLabelText("Host"), "example.com");
    await userEvent.type(within(form).getByLabelText("User"), "me");
    await userEvent.click(
      within(form).getByRole("button", { name: /test connection/i }),
    );
    expect(await within(form).findByText("SHA256:abc")).toBeInTheDocument();
    await userEvent.click(
      within(form).getByRole("button", { name: /trust this host/i }),
    );
    await waitFor(() => expect(feed.sshTrust).toHaveBeenCalledWith("token-1"));
    await waitFor(() => expect(feed.sshTest).toHaveBeenCalledTimes(2));
    await userEvent.click(
      within(form).getByRole("button", { name: /^scan$/i }),
    );
    await waitFor(() =>
      expect(feed.startScan).toHaveBeenCalledWith(
        expect.objectContaining({
          roots: [],
          source: expect.objectContaining({
            kind: "ssh",
            host: "example.com",
            user: "me",
            root: "/srv/data",
          }),
        }),
      ),
    );
  });
});
