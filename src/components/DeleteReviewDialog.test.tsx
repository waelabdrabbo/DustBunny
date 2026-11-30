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
});
