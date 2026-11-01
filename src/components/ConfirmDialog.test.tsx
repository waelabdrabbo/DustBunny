import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { confirmDestructive, useConfirmStore } from "@/lib/confirm";
import ConfirmDialog from "./ConfirmDialog";

const request = {
  title: "Delete scan",
  message: "Delete this history record?",
  okLabel: "Delete",
  cancelLabel: "Cancel",
};

beforeEach(() => {
  useConfirmStore.setState({ request: null, resolve: null });
});

describe("ConfirmDialog", () => {
  it("asks in the app and resolves true when confirmed", async () => {
    const user = userEvent.setup();
    const answer = confirmDestructive(request);
    render(<ConfirmDialog />);

    const dialog = await screen.findByRole("alertdialog", {
      name: request.title,
    });
    expect(dialog).toHaveTextContent(request.message);
    expect(
      screen.getByRole("button", { name: request.cancelLabel }),
    ).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: request.okLabel }));

    await expect(answer).resolves.toBe(true);
    await waitFor(() =>
      expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument(),
    );
  });

  it("resolves false when cancelled and keeps focus in the dialog first", async () => {
    const user = userEvent.setup();
    const answer = confirmDestructive(request);
    render(<ConfirmDialog />);

    const dialog = await screen.findByRole("alertdialog", {
      name: request.title,
    });
    await waitFor(() =>
      expect(dialog.contains(document.activeElement)).toBe(true),
    );

    await user.click(screen.getByRole("button", { name: request.cancelLabel }));

    await expect(answer).resolves.toBe(false);
    await waitFor(() =>
      expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument(),
    );
  });

  it("treats Escape as a refusal", async () => {
    const user = userEvent.setup();
    const answer = confirmDestructive(request);
    render(<ConfirmDialog />);

    await screen.findByRole("alertdialog", { name: request.title });
    await user.keyboard("{Escape}");

    await expect(answer).resolves.toBe(false);
    await waitFor(() =>
      expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument(),
    );
  });
});
