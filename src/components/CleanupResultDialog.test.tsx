import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import CleanupResultDialog from "./CleanupResultDialog";

const apiMock = vi.hoisted(() => ({
  cleanupActivity: vi.fn(),
  openTrash: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      cleanupActivity: apiMock.cleanupActivity,
      openTrash: apiMock.openTrash,
    },
  };
});

function renderDialog(props: Parameters<typeof CleanupResultDialog>[0]) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={client}>
      <CleanupResultDialog {...props} />
    </QueryClientProvider>,
  );
}

describe("CleanupResultDialog", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    apiMock.cleanupActivity.mockResolvedValue({
      total_bytes: 5_000_000,
      total_removed: 3,
      trashed_bytes: 4_000_000,
      trashed_removed: 2,
      deleted_bytes: 1_000_000,
      deleted_removed: 1,
      unknown_bytes: 0,
      unknown_removed: 0,
      session_count: 2,
      last_at: "2026-11-30T00:00:00Z",
    });
    apiMock.openTrash.mockResolvedValue(undefined);
  });

  it("renders corner close, Trash note, Show Trash in actions, and all-time totals", async () => {
    const user = userEvent.setup();
    const onOpenChange = vi.fn();
    renderDialog({
      open: true,
      onOpenChange,
      summary: {
        removed: 2,
        failed: 0,
        bytes: 402_000_000,
        beforeBytes: 2_480_000_000,
        mode: "trash",
      },
    });

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByRole("button", { name: "Close" })).toHaveClass(
      "dialog-close-corner",
    );
    expect(within(dialog).getByText("Cleanup finished")).toBeInTheDocument();
    expect(
      within(dialog)
        .getByText(/items moved to Trash/)
        .textContent?.replace(/[\u2066\u2069]/g, ""),
    ).toBe("2 items moved to Trash");
    expect(
      within(dialog).getByText(i18n.t("cleanup.resultTrashNote")),
    ).toBeInTheDocument();

    const showTrash = within(dialog).getByRole("button", {
      name: "Show Trash",
    });
    const done = within(dialog).getByRole("button", { name: "Done" });
    expect(showTrash.closest(".dialog-actions")).toBe(
      done.closest(".dialog-actions"),
    );

    await user.click(showTrash);
    expect(apiMock.openTrash).toHaveBeenCalledTimes(1);

    expect(await within(dialog).findByText(/All time:/)).toBeInTheDocument();

    await user.click(done);
    expect(onOpenChange).toHaveBeenCalledWith(false);
  });

  it("omits Show Trash for permanent deletions and lists failures", async () => {
    renderDialog({
      open: true,
      onOpenChange: vi.fn(),
      summary: {
        title: "Custom finished",
        removed: 1,
        failed: 1,
        bytes: 1_000_000,
        mode: "permanent",
        errors: [{ path: "/tmp/locked", message: "Permission denied" }],
      },
    });

    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Custom finished")).toBeInTheDocument();
    expect(
      within(dialog).queryByRole("button", { name: "Show Trash" }),
    ).not.toBeInTheDocument();
    expect(within(dialog).getByText("/tmp/locked")).toBeInTheDocument();
    expect(within(dialog).getByText("Permission denied")).toBeInTheDocument();
  });
});
