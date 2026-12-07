import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { ReclaimProgress, ReclaimResult, VolumeInfo } from "@/lib/types";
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
  reclaimCancel: vi.fn(),
  onReclaimProgress: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    isTauri: () => true,
    onReclaimProgress: feed.onReclaimProgress,
    api: {
      ...actual.api,
      volumes: async () => feed.volumes,
      pickFolder: feed.pickFolder,
      pickSaveFile: feed.pickSaveFile,
      reclaimOffload: feed.reclaimOffload,
      reclaimArchive: feed.reclaimArchive,
      reclaimCancel: feed.reclaimCancel,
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

function dialogTree({
  client,
  mode,
  open = true,
  readOnly = false,
  onOpenChange = vi.fn(),
  onCompleted = vi.fn(),
}: {
  client: QueryClient;
  mode: ReclaimDialogMode;
  open?: boolean;
  readOnly?: boolean;
  onOpenChange?: (open: boolean) => void;
  onCompleted?: (result: ReclaimResult) => void;
}) {
  return (
    <QueryClientProvider client={client}>
      <ReclaimDialog
        open={open}
        onOpenChange={onOpenChange}
        mode={mode}
        scanId="scan-1"
        rows={[sampleRow]}
        readOnly={readOnly}
        onCompleted={onCompleted}
      />
    </QueryClientProvider>
  );
}

function renderDialog(mode: ReclaimDialogMode, readOnly = false) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const onOpenChange = vi.fn();
  const onCompleted = vi.fn();
  const view = render(
    dialogTree({ client, mode, readOnly, onOpenChange, onCompleted }),
  );
  return { onOpenChange, onCompleted, client, view };
}

function progress(overrides: Partial<ReclaimProgress> = {}): ReclaimProgress {
  return {
    op_id: "op-1",
    kind: "archive",
    current_path: "/Users/me/Movies/BigVideoProject/file.bin",
    files_done: 1,
    files_total: 10,
    bytes_done: GB,
    bytes_total: 10 * GB,
    finished: false,
    canceled: false,
    ...overrides,
  };
}

async function startArchiveRun() {
  feed.pickSaveFile.mockResolvedValue("/Users/me/Movies/archive.tar.zst");
  feed.reclaimArchive.mockReturnValue(new Promise<ReclaimResult>(() => {}));
  const rendered = renderDialog("archive");
  await userEvent.click(screen.getByRole("button", { name: "Choose file…" }));
  await waitFor(() =>
    expect(
      screen.getByRole("button", { name: "Create archive" }),
    ).toBeEnabled(),
  );
  await userEvent.click(screen.getByRole("button", { name: "Create archive" }));
  await screen.findByRole("button", { name: "Cancel" });
  await waitFor(() => expect(feed.reclaimArchive).toHaveBeenCalled());
  return rendered;
}

describe("ReclaimDialog", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    feed.pickFolder.mockReset();
    feed.pickSaveFile.mockReset();
    feed.reclaimOffload.mockReset();
    feed.reclaimArchive.mockReset();
    feed.reclaimCancel.mockReset();
    feed.onReclaimProgress.mockReset();
    feed.onReclaimProgress.mockResolvedValue(() => {});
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

  it("releases a progress subscription that resolves after the dialog closes", async () => {
    const unlisten = vi.fn();
    let resolveListener: ((fn: () => void) => void) | undefined;
    let handleProgress: ((event: ReclaimProgress) => void) | undefined;
    feed.onReclaimProgress.mockImplementationOnce(
      (handler: (event: ReclaimProgress) => void) =>
        new Promise<() => void>((resolve) => {
          handleProgress = handler;
          resolveListener = resolve;
        }),
    );

    const { client, view } = await startArchiveRun();

    view.rerender(dialogTree({ client, mode: "archive", open: false }));
    resolveListener?.(unlisten);
    await waitFor(() => expect(unlisten).toHaveBeenCalledTimes(1));

    view.rerender(dialogTree({ client, mode: "archive", open: true }));
    act(() => {
      handleProgress?.(
        progress({ op_id: "op-stale", current_path: "/stale/file.bin" }),
      );
    });
    expect(screen.queryByText("/stale/file.bin")).not.toBeInTheDocument();
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
  });

  it("ignores progress from an operation other than the running one", async () => {
    let handleProgress: ((event: ReclaimProgress) => void) | undefined;
    feed.onReclaimProgress.mockImplementation(
      async (handler: (event: ReclaimProgress) => void) => {
        handleProgress = handler;
        return () => {};
      },
    );

    await startArchiveRun();
    await waitFor(() => expect(handleProgress).toBeDefined());

    act(() => {
      handleProgress?.(progress({ op_id: "op-1" }));
    });
    expect(
      await screen.findByText("/Users/me/Movies/BigVideoProject/file.bin"),
    ).toBeInTheDocument();

    act(() => {
      handleProgress?.(
        progress({ op_id: "op-2", current_path: "/other/file.bin" }),
      );
    });
    expect(screen.queryByText("/other/file.bin")).not.toBeInTheDocument();
    expect(
      screen.getByText("/Users/me/Movies/BigVideoProject/file.bin"),
    ).toBeInTheDocument();
  });

  it("clears the canceling state and reports a failed cancel", async () => {
    let handleProgress: ((event: ReclaimProgress) => void) | undefined;
    feed.onReclaimProgress.mockImplementation(
      async (handler: (event: ReclaimProgress) => void) => {
        handleProgress = handler;
        return () => {};
      },
    );
    feed.reclaimCancel.mockRejectedValue(new Error("cancel failed"));

    await startArchiveRun();
    await waitFor(() => expect(handleProgress).toBeDefined());
    act(() => {
      handleProgress?.(progress());
    });

    const cancel = screen.getByRole("button", { name: "Cancel" });
    await waitFor(() => expect(cancel).toBeEnabled());
    await userEvent.click(cancel);

    expect(await screen.findByRole("alert")).toHaveTextContent("cancel failed");
    expect(cancel).not.toHaveAttribute("aria-busy");
    expect(cancel).toBeEnabled();
  });

  it("reports a failed folder picker in the dialog error slot", async () => {
    feed.pickFolder.mockRejectedValue(new Error("picker failed"));

    renderDialog("offload");
    await userEvent.click(
      await screen.findByRole("button", { name: "Choose folder…" }),
    );

    expect(await screen.findByRole("alert")).toHaveTextContent("picker failed");
  });
});
