import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { useAppStore } from "@/lib/store";
import ConfirmDialog from "./ConfirmDialog";
import DeleteReviewDialog from "./DeleteReviewDialog";

describe("DeleteReviewDialog", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
    useAppStore.setState({ deleteMode: "trash" });
  });

  it("reviews items and executes Move to Trash directly", async () => {
    const user = userEvent.setup();
    const onExecute = vi.fn();
    render(
      <>
        <DeleteReviewDialog
          open
          onOpenChange={vi.fn()}
          items={[
            {
              key: "1",
              path: "/tmp/cache-a",
              safety: "safe",
              size: "50 MB",
            },
            {
              key: "2",
              path: "/tmp/cache-b",
              safety: "review",
              size: "25 MB",
            },
          ]}
          totalBytes={75_000_000}
          onExecute={onExecute}
        />
        <ConfirmDialog />
      </>,
    );

    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText("/tmp/cache-a")).toBeInTheDocument();
    expect(within(dialog).getByText("/tmp/cache-b")).toBeInTheDocument();

    await user.click(
      within(dialog).getByRole("button", { name: /Move .* to Trash/ }),
    );
    expect(onExecute).toHaveBeenCalledWith("trash");
  });

  it("requires an extra confirmation before permanent deletion", async () => {
    const user = userEvent.setup();
    const onExecute = vi.fn();
    render(
      <>
        <DeleteReviewDialog
          open
          onOpenChange={vi.fn()}
          items={[
            {
              key: "1",
              path: "/tmp/cache-a",
              safety: "safe",
              size: "50 MB",
            },
          ]}
          totalBytes={50_000_000}
          onExecute={onExecute}
        />
        <ConfirmDialog />
      </>,
    );

    const dialog = screen.getByRole("dialog");
    await user.click(
      within(dialog).getByRole("button", { name: "Delete permanently" }),
    );
    await user.click(
      within(dialog).getByRole("button", { name: /Delete .* permanently/ }),
    );
    expect(onExecute).not.toHaveBeenCalled();

    const alert = await screen.findByRole("alertdialog");
    await user.click(
      within(alert).getByRole("button", { name: "Delete permanently" }),
    );
    expect(onExecute).toHaveBeenCalledWith("permanent");
  });

  it("shows entry progress while a permanent delete is running", () => {
    render(
      <DeleteReviewDialog
        open
        onOpenChange={vi.fn()}
        items={[
          {
            key: "1",
            path: "/tmp/node_modules",
            safety: "review",
            size: "50 MB",
          },
        ]}
        totalBytes={50_000_000}
        executing
        progress={{
          token: "token",
          done: 12_000,
          total: 76_018,
          unit: "entries",
        }}
        onExecute={vi.fn()}
      />,
    );

    expect(screen.getByRole("status")).toHaveTextContent(
      /Deleting.*12,000.*76,018.*entries…/,
    );
  });

  it("keeps the dialog actions mounted and disabled while preflight is loading", () => {
    render(
      <DeleteReviewDialog
        open
        onOpenChange={vi.fn()}
        items={[]}
        totalBytes={0}
        loading
        onExecute={vi.fn()}
      />,
    );

    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByRole("status")).toBeInTheDocument();
    expect(
      within(dialog).getByRole("button", { name: "Cancel" }),
    ).toBeEnabled();
    expect(
      within(dialog).getByRole("button", { name: /Move .* to Trash/ }),
    ).toBeDisabled();
  });

  it("omits zero-byte totals when reviewing unmeasured items", () => {
    render(
      <DeleteReviewDialog
        open
        onOpenChange={vi.fn()}
        items={[
          {
            key: "ext-1",
            path: "/Library/Extensions/Sample.kext",
            display: "Sample Extension",
            safety: "review",
            size: "",
          },
        ]}
        totalBytes={0}
        onExecute={vi.fn()}
        executeLabel={(mode) =>
          mode === "permanent" ? "Delete permanently" : "Move to Trash"
        }
      />,
    );

    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText("/Library/Extensions")).toBeInTheDocument();
    expect(within(dialog).queryByText(/0 B/)).not.toBeInTheDocument();
  });

  it("renders expandable groups when multiple review groups are provided", async () => {
    const user = userEvent.setup();
    render(
      <DeleteReviewDialog
        open
        onOpenChange={vi.fn()}
        items={[]}
        groups={[
          {
            key: "com.acme.alpha",
            title: "Alpha",
            subtitle: "com.acme.alpha",
            size: "2 MB",
            items: [
              {
                key: "a1",
                path: "/Users/me/Library/Caches/com.acme.alpha",
                safety: "review",
                size: "1.5 MB",
              },
              {
                key: "a2",
                path: "/Users/me/Library/WebKit/com.acme.alpha",
                safety: "review",
                size: "500 KB",
              },
            ],
          },
          {
            key: "com.acme.beta",
            title: "Beta",
            subtitle: "com.acme.beta",
            size: "1 MB",
            items: [
              {
                key: "b1",
                path: "/Users/me/Library/Caches/com.acme.beta",
                safety: "review",
                size: "1 MB",
              },
            ],
          },
        ]}
        totalBytes={3_000_000}
        onExecute={vi.fn()}
      />,
    );

    const dialog = screen.getByRole("dialog");
    expect(
      within(dialog)
        .getByText(/groups/)
        .textContent?.replace(/[\u2066\u2069]/g, ""),
    ).toBe("2 groups");
    expect(
      within(dialog).queryByText("/Users/me/Library/Caches/com.acme.alpha"),
    ).not.toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: /Alpha/ }));
    expect(
      within(dialog).getByText("/Users/me/Library/Caches/com.acme.alpha"),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText("/Users/me/Library/WebKit/com.acme.alpha"),
    ).toBeInTheDocument();
  });

  it("lets the user remove an item directly from the review list", async () => {
    const user = userEvent.setup();
    const onRemoveItem = vi.fn();
    render(
      <DeleteReviewDialog
        open
        onOpenChange={vi.fn()}
        items={[
          {
            key: "a",
            path: "/Users/me/Caches/a",
            safety: "safe",
            size: "1 MB",
          },
          {
            key: "b",
            path: "/Users/me/Caches/b",
            safety: "review",
            size: "2 MB",
          },
        ]}
        totalBytes={3_000_000}
        onExecute={vi.fn()}
        onRemoveItem={onRemoveItem}
      />,
    );

    const removeButtons = within(screen.getByRole("dialog")).getAllByRole(
      "button",
      { name: "Remove from cleanup" },
    );
    expect(removeButtons).toHaveLength(2);
    await user.click(removeButtons[1]!);
    expect(onRemoveItem).toHaveBeenCalledWith("b");
  });
});
