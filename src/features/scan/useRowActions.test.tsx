import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { FeedbackProvider } from "@/lib/feedback";
import { useAppStore } from "@/lib/store";
import type { CleanupPlan, NodeRow } from "@/lib/types";
import { useRowActions, type RowActions } from "./useRowActions";
import { useTrashQueue } from "./trashQueue";

const apiMock = vi.hoisted(() => ({
  cleanupPreview: vi.fn(),
  cleanupExecute: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return { ...actual, api: { ...actual.api, ...apiMock } };
});

const rowA: NodeRow = {
  id: 1,
  name: "report.dmg",
  path: "/fixture/report.dmg",
  kind: "file",
  size: 120 * 1024,
  allocated: 90 * 1024,
  mtime: 1_700_000_000,
  file_count: 0,
  flags: 0,
  is_dir: false,
};

const rowB: NodeRow = {
  ...rowA,
  id: 2,
  name: "archive.zip",
  path: "/fixture/archive.zip",
};

const planFor = (row: NodeRow, token: string): CleanupPlan => ({
  token,
  scan_id: "scan-1",
  items: [
    {
      node_id: row.id,
      path: row.path,
      path_b64: "",
      category: "manual",
      safety: "review",
      allocated: row.allocated,
      is_dir: false,
    },
  ],
  total_allocated: row.allocated,
  warnings: [],
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

const actionsRef: { current: RowActions | null } = { current: null };

function renderActions() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <MemoryRouter>
      <QueryClientProvider client={client}>
        <FeedbackProvider>
          <Harness />
        </FeedbackProvider>
      </QueryClientProvider>
    </MemoryRouter>,
  );
}

function Harness() {
  const actions = useRowActions({
    scanId: "scan-1",
    metric: "allocated",
    locale: "en",
    readOnly: false,
    onFocus: () => {},
  });
  useEffect(() => {
    actionsRef.current = actions;
  });
  return <>{actions.reclaimDialog}</>;
}

beforeEach(async () => {
  await i18n.changeLanguage("en");
  actionsRef.current = null;
  useAppStore.setState({ deleteMode: "trash" });
  apiMock.cleanupPreview.mockReset();
  apiMock.cleanupExecute.mockReset();
});

describe("useRowActions delete preview", () => {
  it("keeps a failed row in the trash tray and drops the removed one", async () => {
    const user = userEvent.setup();
    useTrashQueue.setState({ scanId: "scan-1", rows: [rowA, rowB] });
    apiMock.cleanupPreview.mockResolvedValue({
      token: "plan-ab",
      scan_id: "scan-1",
      items: [
        planFor(rowA, "plan-ab").items[0]!,
        planFor(rowB, "plan-ab").items[0]!,
      ],
      total_allocated: rowA.allocated + rowB.allocated,
      warnings: [],
    });
    apiMock.cleanupExecute.mockResolvedValue({
      token: "plan-ab",
      removed: 1,
      failed: 1,
      bytes: rowA.allocated,
      errors: [{ path: rowB.path, message: "permission denied" }],
      finished_at: "2026-12-07T00:00:00Z",
    });

    renderActions();
    await act(async () => {
      void actionsRef.current!.requestTrash([rowA, rowB]);
    });
    const dialog = await screen.findByRole("dialog", {
      name: "Review cleanup",
    });
    await user.click(
      await within(dialog).findByRole("button", { name: /Move .* to Trash/ }),
    );

    await waitFor(() =>
      expect(useTrashQueue.getState().rows.map((row) => row.id)).toEqual([
        rowB.id,
      ]),
    );
  });

  it("executes the plan from the latest preview when an older one resolves last", async () => {
    const user = userEvent.setup();
    const older = deferred<CleanupPlan>();
    const latest = deferred<CleanupPlan>();
    apiMock.cleanupPreview
      .mockReturnValueOnce(older.promise)
      .mockReturnValueOnce(latest.promise);
    apiMock.cleanupExecute.mockResolvedValue({
      token: "plan-b",
      removed: 1,
      failed: 0,
      bytes: rowB.allocated,
      errors: [],
      finished_at: "2026-12-07T00:00:00Z",
    });

    renderActions();

    await act(async () => {
      void actionsRef.current!.requestTrash([rowA]);
      void actionsRef.current!.requestTrash([rowB]);
    });
    expect(apiMock.cleanupPreview).toHaveBeenCalledTimes(2);

    await act(async () => latest.resolve(planFor(rowB, "plan-b")));
    const dialog = await screen.findByRole("dialog", {
      name: "Review cleanup",
    });
    await waitFor(() => expect(dialog).toHaveTextContent("archive.zip"));

    await act(async () => older.resolve(planFor(rowA, "plan-a")));

    await user.click(
      within(dialog).getByRole("button", { name: /Move .* to Trash/ }),
    );

    await waitFor(() =>
      expect(apiMock.cleanupExecute).toHaveBeenCalledWith(
        "plan-b",
        "trash",
        true,
      ),
    );
    expect(apiMock.cleanupExecute).not.toHaveBeenCalledWith(
      "plan-a",
      "trash",
      true,
    );
    await screen.findByRole("dialog", { name: "Cleanup finished" });
  });
});
