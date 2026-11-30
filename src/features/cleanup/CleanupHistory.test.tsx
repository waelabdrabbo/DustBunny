import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import CleanupHistory from "./CleanupHistory";

const mockApi = vi.hoisted(() => ({
  cleanupActivity: vi.fn(),
  cleanupJournal: vi.fn(),
  pickSaveFile: vi.fn(),
  cleanupJournalExport: vi.fn(),
  revealPath: vi.fn(),
}));

vi.mock("@/lib/api", () => ({
  api: mockApi,
  isTauri: () => true,
}));

describe("CleanupHistory", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockApi.cleanupActivity.mockResolvedValue({
      total_bytes: 5_000_000,
      total_removed: 3,
      trashed_bytes: 2_000_000,
      trashed_removed: 2,
      deleted_bytes: 3_000_000,
      deleted_removed: 1,
      unknown_bytes: 0,
      unknown_removed: 0,
      session_count: 2,
      last_at: "2026-11-24T12:00:00Z",
    });
    mockApi.pickSaveFile.mockResolvedValue("/tmp/history.csv");
    mockApi.cleanupJournalExport.mockResolvedValue({
      rows: 2,
      bytes_written: 120,
      format: "csv",
      path: "/tmp/history.csv",
    });
    mockApi.revealPath.mockResolvedValue(undefined);
    mockApi.cleanupJournal.mockResolvedValue({
      total: 2,
      has_more: false,
      entries: [
        {
          at: "2026-11-24T12:00:00Z",
          scan_id: "s1",
          mode: "trash",
          bytes: 2_000_000,
          removed: 2,
          failed: 0,
          items: [
            {
              path: "/Users/me/Library/Caches/app",
              category: "caches",
              allocated: 2_000_000,
            },
          ],
        },
        {
          at: "2026-11-23T12:00:00Z",
          scan_id: "",
          mode: "trash_empty",
          bytes: 3_000_000,
          removed: 1,
          failed: 0,
          items: [],
        },
      ],
    });
  });

  it("renders journal sessions and expands item paths", async () => {
    const user = userEvent.setup();
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    render(
      <QueryClientProvider client={client}>
        <CleanupHistory open onOpenChange={() => {}} locale="en" />
      </QueryClientProvider>,
    );

    expect(await screen.findByText("Emptied Trash")).toBeInTheDocument();
    const trashRow = screen.getByText("Trash").closest("button")!;
    await user.click(trashRow);
    expect(
      await screen.findByText("/Users/me/Library/Caches/app"),
    ).toBeInTheDocument();
  });

  it("reports an export in the dialog with a Reveal action", async () => {
    const user = userEvent.setup();
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    render(
      <QueryClientProvider client={client}>
        <CleanupHistory open onOpenChange={() => {}} locale="en" />
      </QueryClientProvider>,
    );

    await user.click(await screen.findByRole("button", { name: "Export CSV" }));

    const status = await waitFor(() => {
      const node = document.querySelector<HTMLElement>(".floating-callout");
      expect(node).not.toBeNull();
      return node!;
    });
    expect(status).toHaveAttribute("role", "status");
    expect(status).toHaveTextContent("Report exported");
    expect(status).toHaveTextContent(/2.*rows/);
    fireEvent.click(status.querySelector(".floating-callout-action")!);
    expect(mockApi.revealPath).toHaveBeenCalledWith("/tmp/history.csv");
  });

  it("keeps an export failure in the dialog with its detail", async () => {
    const user = userEvent.setup();
    mockApi.cleanupJournalExport.mockRejectedValue(new Error("disk is full"));
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    render(
      <QueryClientProvider client={client}>
        <CleanupHistory open onOpenChange={() => {}} locale="en" />
      </QueryClientProvider>,
    );

    await user.click(await screen.findByRole("button", { name: "Export CSV" }));

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("disk is full");
  });
});
