import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { VolumeInfo } from "@/lib/types";
import ReclaimDialog, {
  type ReclaimDialogMode,
  type ReclaimTargetRow,
} from "./ReclaimDialog";

const GB = 1024 * 1024 * 1024;

const feed = vi.hoisted(() => ({
  volumes: [] as VolumeInfo[],
  pickFolder: vi.fn(),
  pickSaveFile: vi.fn(),
  reclaimOffload: vi.fn(),
  reclaimArchive: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    onReclaimProgress: async () => () => {},
    api: {
      ...actual.api,
      volumes: async () => feed.volumes,
      pickFolder: feed.pickFolder,
      pickSaveFile: feed.pickSaveFile,
      reclaimOffload: feed.reclaimOffload,
      reclaimArchive: feed.reclaimArchive,
    },
  };
});

const sampleRow: ReclaimTargetRow = {
  id: 42,
  name: "BigVideoProject",
  path: "/Users/me/Movies/BigVideoProject",
  size: 20 * GB,
  allocated: 20 * GB,
};

function renderDialog(mode: ReclaimDialogMode, readOnly = false) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const onOpenChange = vi.fn();
  const onCompleted = vi.fn();
  render(
    <QueryClientProvider client={client}>
      <ReclaimDialog
        open
        onOpenChange={onOpenChange}
        mode={mode}
        scanId="scan-1"
        rows={[sampleRow]}
        readOnly={readOnly}
        onCompleted={onCompleted}
      />
    </QueryClientProvider>,
  );
  return { onOpenChange, onCompleted };
}

describe("ReclaimDialog", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.pickFolder.mockReset();
    feed.pickSaveFile.mockReset();
    feed.reclaimOffload.mockReset();
    feed.reclaimArchive.mockReset();
    feed.volumes = [
      {
        id: "ext-small",
        name: "Small USB",
        mount: "/Volumes/SmallUSB",
        file_system: "exfat",
        total_bytes: 32 * GB,
        available_bytes: 5 * GB,
        used_bytes: 27 * GB,
        removable: true,
        network: false,
        kind: "removable",
        is_home: false,
        disk_id: "disk4",
        disk_name: "USB",
        disk_index: 2,
      },
      {
        id: "ext-big",
        name: "Studio SSD",
        mount: "/Volumes/StudioSSD",
        file_system: "apfs",
        total_bytes: 1000 * GB,
        available_bytes: 500 * GB,
        used_bytes: 500 * GB,
        removable: true,
        network: false,
        kind: "ssd",
        is_home: false,
        disk_id: "disk5",
        disk_name: "SSD",
        disk_index: 3,
      },
    ];
  });

  it("warns and disables submit when the selected external drive lacks free space", async () => {
    renderDialog("offload");

    const smallChip = await screen.findByRole("button", {
      name: /Small USB/i,
    });
    await userEvent.click(smallChip);

    expect(
      await screen.findByText(/does not have enough free space/i),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Move & verify" }),
    ).toBeDisabled();

    await userEvent.click(screen.getByRole("button", { name: /Studio SSD/i }));
    expect(
      screen.queryByText(/does not have enough free space/i),
    ).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Move & verify" })).toBeEnabled();
  });

  it("disables reclaim actions on read-only or remote scans", async () => {
    renderDialog("offload", true);

    expect(await screen.findByText(/read-only or remote/i)).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Move & verify" }),
    ).toBeDisabled();
    expect(
      screen.getByRole("button", { name: "Choose folder…" }),
    ).toBeDisabled();
  });

  it("supports switching archive formats and invoking reclaimArchive", async () => {
    feed.pickSaveFile.mockResolvedValue("/Users/me/Movies/BigVideoProject.zip");
    feed.reclaimArchive.mockResolvedValue({
      op_id: "op-1",
      bytes_reclaimed: 10 * GB,
      destination_path: "/Users/me/Movies/BigVideoProject.zip",
      trashed_originals: true,
      warnings: [],
    });

    const { onCompleted } = renderDialog("archive");

    await userEvent.click(
      screen.getByRole("button", { name: /\.zip \(Universal\)/i }),
    );
    await userEvent.click(screen.getByRole("button", { name: "Choose file…" }));
    await waitFor(() =>
      expect(
        screen.getByRole("button", { name: "Create archive" }),
      ).toBeEnabled(),
    );

    await userEvent.click(
      screen.getByRole("button", { name: "Create archive" }),
    );
    await waitFor(() =>
      expect(feed.reclaimArchive).toHaveBeenCalledWith(
        "scan-1",
        [42],
        "/Users/me/Movies/BigVideoProject.zip",
        "zip",
        true,
      ),
    );
    expect(onCompleted).toHaveBeenCalledTimes(1);
  });

  it("resets archive destination when reopened for different items and shows overflow count", async () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const rowsTen: ReclaimTargetRow[] = Array.from({ length: 10 }, (_, i) => ({
      id: 100 + i,
      name: `File-${i + 1}.bin`,
      path: `/Users/me/File-${i + 1}.bin`,
      size: GB,
      allocated: GB,
    }));
    feed.pickSaveFile.mockResolvedValue("/Users/me/first.tar.zst");

    const view = render(
      <QueryClientProvider client={client}>
        <ReclaimDialog
          open
          onOpenChange={vi.fn()}
          mode="archive"
          scanId="scan-1"
          rows={[sampleRow]}
        />
      </QueryClientProvider>,
    );

    await userEvent.click(screen.getByRole("button", { name: "Choose file…" }));
    expect(await screen.findByText("/Users/me/first.tar.zst")).toBeVisible();

    view.rerender(
      <QueryClientProvider client={client}>
        <ReclaimDialog
          open
          onOpenChange={vi.fn()}
          mode="archive"
          scanId="scan-1"
          rows={rowsTen}
        />
      </QueryClientProvider>,
    );

    expect(screen.queryByText("/Users/me/first.tar.zst")).toBeNull();
    expect(
      screen.getByText((content) =>
        content.replace(/[\u2066\u2069]/g, "").includes("+ 2 more items"),
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Create archive" }),
    ).toBeDisabled();
  });
});
