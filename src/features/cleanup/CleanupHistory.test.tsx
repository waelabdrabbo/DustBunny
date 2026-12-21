import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { beforeEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import CleanupHistory from "./CleanupHistory";

const mockApi = vi.hoisted(() => ({
  cleanupActivity: vi.fn(),
  cleanupReceipts: vi.fn(),
  cleanupJournal: vi.fn(),
  settingsGet: vi.fn(),
  cleanupIgnoreAdd: vi.fn(),
  cleanupIgnoreRemove: vi.fn(),
  pickSaveFile: vi.fn(),
  cleanupJournalExport: vi.fn(),
  revealPath: vi.fn(),
}));

const receiptsFixture = {
  entry_count: 3,
  first_at: "2026-11-01T00:00:00Z",
  last_at: "2026-11-24T12:00:00Z",
  confirmed_freed_bytes: 5_500_000_000,
  direct_freed_bytes: 2_500_000_000,
  trash_empty_bytes: 3_000_000_000,
  trashed_bytes: 4_000_000_000,
  unknown_bytes: 0,
  categories: [
    {
      category: "caches",
      bytes: 4_000_000_000,
      freed_bytes: 0,
      trashed_bytes: 4_000_000_000,
      cleaned: 2,
      last_at: "2026-11-24T12:00:00Z",
    },
    {
      category: "app_uninstall",
      bytes: 2_500_000_000,
      freed_bytes: 2_500_000_000,
      trashed_bytes: 0,
      cleaned: 1,
      last_at: "2026-11-20T12:00:00Z",
    },
    {
      category: "reclaim_archive",
      bytes: 500_000_000,
      freed_bytes: 500_000_000,
      trashed_bytes: 0,
      cleaned: 1,
      last_at: "2026-11-18T12:00:00Z",
    },
  ],
  refills: [
    {
      path: "/Users/me/Library/Caches/Homebrew",
      cleaned: 3,
      total_bytes: 18_000_000_000,
      repeat_bytes: 12_000_000_000,
      first_at: "2026-11-01T00:00:00Z",
      last_at: "2026-11-21T00:00:00Z",
      interval_days: 2.0,
      present_now: true,
    },
  ],
  refill_bytes: 12_000_000_000,
  refill_count: 1,
};

const plain = (element: HTMLElement) =>
  (element.textContent ?? "").replace(/[\u2066\u2069]/g, "");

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
    mockApi.cleanupReceipts.mockResolvedValue(receiptsFixture);
    mockApi.settingsGet.mockResolvedValue({ protect_user_paths: [] });
    mockApi.cleanupIgnoreAdd.mockResolvedValue({ protect_user_paths: [] });
    mockApi.cleanupIgnoreRemove.mockResolvedValue({ protect_user_paths: [] });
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

  it("shows lifetime receipts, categories, and refills with an ignore action", async () => {
    const user = userEvent.setup();
    mockApi.cleanupIgnoreAdd.mockResolvedValue({
      protect_user_paths: ["/Users/me/Library/Caches/Homebrew"],
    });
    mockApi.cleanupIgnoreRemove.mockResolvedValue({ protect_user_paths: [] });
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    render(
      <QueryClientProvider client={client}>
        <CleanupHistory open onOpenChange={() => {}} locale="en" />
      </QueryClientProvider>,
    );

    await user.click(await screen.findByRole("button", { name: "Impact" }));

    expect(await screen.findByText("Space freed")).toBeInTheDocument();
    expect(
      screen.getByRole("heading", { name: "By category" }),
    ).toBeInTheDocument();
    expect(screen.getByText("Application caches")).toBeInTheDocument();
    expect(
      screen.getByRole("heading", { name: "What came back" }),
    ).toBeInTheDocument();
    expect(
      screen.getByText("/Users/me/Library/Caches/Homebrew"),
    ).toBeInTheDocument();
    expect(screen.getByText("Back now")).toBeInTheDocument();
    expect(plain(document.body)).toContain(
      "Cleaned 3 times · 12 GB came back · about 2 days apart",
    );

    await user.click(screen.getByRole("button", { name: "Ignore" }));
    expect(mockApi.cleanupIgnoreAdd).toHaveBeenCalledWith(
      "/Users/me/Library/Caches/Homebrew",
    );
    expect(await screen.findByText("Ignored")).toBeInTheDocument();
    expect(
      await screen.findByText("Path added to protected list"),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    expect(mockApi.cleanupIgnoreRemove).toHaveBeenCalledWith(
      "/Users/me/Library/Caches/Homebrew",
    );
    await waitFor(() =>
      expect(screen.queryByText("Ignored")).not.toBeInTheDocument(),
    );
  });

  it("says when nothing cleaned has come back", async () => {
    const user = userEvent.setup();
    mockApi.cleanupReceipts.mockResolvedValue({
      ...receiptsFixture,
      refills: [],
      refill_count: 0,
      refill_bytes: 0,
    });
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    render(
      <QueryClientProvider client={client}>
        <CleanupHistory open onOpenChange={() => {}} locale="en" />
      </QueryClientProvider>,
    );

    await user.click(await screen.findByRole("button", { name: "Impact" }));
    expect(
      await screen.findByText("Nothing you cleaned has come back yet."),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Ignore" }),
    ).not.toBeInTheDocument();
  });

  it("scopes sessions, totals, receipts, and export to the roots", async () => {
    const user = userEvent.setup();
    mockApi.pickSaveFile.mockResolvedValue("/tmp/scoped.csv");
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    render(
      <QueryClientProvider client={client}>
        <CleanupHistory
          open
          onOpenChange={() => {}}
          locale="en"
          roots={["/Users/me/Downloads"]}
        />
      </QueryClientProvider>,
    );

    expect(await screen.findByText("Scope:")).toBeInTheDocument();
    expect(screen.getByText("/Users/me/Downloads")).toBeInTheDocument();
    await waitFor(() =>
      expect(mockApi.cleanupActivity).toHaveBeenCalledWith([
        "/Users/me/Downloads",
      ]),
    );
    expect(mockApi.cleanupReceipts).toHaveBeenCalledWith([
      "/Users/me/Downloads",
    ]);
    expect(mockApi.cleanupJournal).toHaveBeenCalledWith(0, 25, [
      "/Users/me/Downloads",
    ]);

    await user.click(await screen.findByRole("button", { name: "Export CSV" }));
    expect(mockApi.cleanupJournalExport).toHaveBeenCalledWith(
      "/tmp/scoped.csv",
      "csv",
      ["/Users/me/Downloads"],
    );
  });

  it("uses scoped empty copy when a folder has no cleanups", async () => {
    mockApi.cleanupJournal.mockResolvedValue({
      total: 0,
      has_more: false,
      entries: [],
    });
    mockApi.cleanupReceipts.mockResolvedValue({
      ...receiptsFixture,
      entry_count: 0,
      categories: [],
      refills: [],
      refill_count: 0,
      refill_bytes: 0,
    });
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    render(
      <QueryClientProvider client={client}>
        <CleanupHistory
          open
          onOpenChange={() => {}}
          locale="en"
          roots={["/Users/me/Downloads"]}
        />
      </QueryClientProvider>,
    );

    expect(
      await screen.findByText("No cleanups in this folder yet"),
    ).toBeInTheDocument();
  });

  it("resets back to sessions when switching from impact to an empty scope", async () => {
    const user = userEvent.setup();
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const { rerender } = render(
      <QueryClientProvider client={client}>
        <CleanupHistory
          open
          onOpenChange={() => {}}
          locale="en"
          roots={["/Users/me/Projects"]}
        />
      </QueryClientProvider>,
    );

    await user.click(await screen.findByRole("button", { name: "Impact" }));
    expect(await screen.findByText("Space freed")).toBeInTheDocument();

    mockApi.cleanupActivity.mockResolvedValue({
      trashed_bytes: 0,
      trashed_removed: 0,
      deleted_bytes: 0,
      deleted_removed: 0,
      total_bytes: 0,
      total_removed: 0,
      session_count: 0,
      last_at: null,
    });
    mockApi.cleanupJournal.mockResolvedValue({
      total: 0,
      has_more: false,
      entries: [],
    });

    rerender(
      <QueryClientProvider client={client}>
        <CleanupHistory
          open
          onOpenChange={() => {}}
          locale="en"
          roots={["/Users/me/Empty"]}
        />
      </QueryClientProvider>,
    );

    expect(
      await screen.findByText("No cleanups in this folder yet"),
    ).toBeInTheDocument();
    expect(screen.queryByText("Space freed")).not.toBeInTheDocument();
  });
});
