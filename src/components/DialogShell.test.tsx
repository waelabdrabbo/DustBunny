import * as Dialog from "@radix-ui/react-dialog";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import "@/i18n";
import { useFeedback } from "@/lib/feedback";
import DialogActions from "./DialogActions";
import DialogShell from "./DialogShell";

function FailingAction() {
  const { notify } = useFeedback();
  return (
    <button
      type="button"
      onClick={() => notify({ tone: "error", title: "Rescan failed" })}
    >
      Rescan
    </button>
  );
}

function FeedbackHarness() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Open history
      </button>
      <Dialog.Root open={open} onOpenChange={setOpen}>
        <DialogShell title="History">
          <FailingAction />
        </DialogShell>
      </Dialog.Root>
    </>
  );
}

function Harness() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Open review
      </button>
      <Dialog.Root open={open} onOpenChange={setOpen}>
        <DialogShell title="Review" description="Check the list">
          <label>
            Note
            <input />
          </label>
          <DialogActions>
            <Dialog.Close>Cancel</Dialog.Close>
          </DialogActions>
        </DialogShell>
      </Dialog.Root>
    </>
  );
}

describe("DialogShell", () => {
  it("titles the dialog, focuses its first field and returns focus to the opener", async () => {
    const user = userEvent.setup();
    render(<Harness />);
    const opener = screen.getByRole("button", { name: "Open review" });

    await user.click(opener);
    const dialog = await screen.findByRole("dialog", { name: "Review" });
    expect(dialog).toHaveAccessibleDescription("Check the list");
    expect(dialog).toHaveClass("dialog-content");
    expect(screen.getByRole("textbox", { name: "Note" })).toHaveFocus();
    expect(screen.getByRole("button", { name: /close/i })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(opener).toHaveFocus());
  });

  it("leaves the title to the body when none is given", () => {
    render(
      <Dialog.Root open>
        <DialogShell className="custom" aria-describedby={undefined}>
          <Dialog.Title>Own title</Dialog.Title>
        </DialogShell>
      </Dialog.Root>,
    );

    const dialog = screen.getByRole("dialog", { name: "Own title" });
    expect(dialog).toHaveClass("dialog-content", "custom");
    expect(screen.queryByRole("button", { name: /close/i })).toBeNull();
  });

  it("drops the dialog's own feedback when it closes", async () => {
    const user = userEvent.setup();
    render(<FeedbackHarness />);

    await user.click(screen.getByRole("button", { name: "Open history" }));
    await user.click(await screen.findByRole("button", { name: "Rescan" }));
    expect(screen.getByRole("alert")).toHaveTextContent("Rescan failed");

    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    await user.click(screen.getByRole("button", { name: "Open history" }));
    await screen.findByRole("dialog", { name: "History" });
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("does not auto-focus consent checkboxes when opening a dialog", async () => {
    const user = userEvent.setup();
    function ConsentHarness() {
      const [open, setOpen] = useState(false);
      return (
        <>
          <button type="button" onClick={() => setOpen(true)}>
            Open consent
          </button>
          <Dialog.Root open={open} onOpenChange={setOpen}>
            <DialogShell title="Confirm plan" description="Review first">
              <label>
                <input type="checkbox" />
                Confirm risky change
              </label>
              <DialogActions>
                <Dialog.Close>Cancel</Dialog.Close>
              </DialogActions>
            </DialogShell>
          </Dialog.Root>
        </>
      );
    }
    render(<ConsentHarness />);
    await user.click(screen.getByRole("button", { name: "Open consent" }));
    await screen.findByRole("dialog", { name: "Confirm plan" });
    expect(
      screen.getByRole("checkbox", { name: "Confirm risky change" }),
    ).not.toHaveFocus();
  });

  it("blocks Escape and disables the close button when busy", async () => {
    const user = userEvent.setup();
    function BusyHarness() {
      const [open, setOpen] = useState(true);
      return (
        <Dialog.Root open={open} onOpenChange={setOpen}>
          <DialogShell title="Working" description="In progress" busy>
            <p>Running task</p>
          </DialogShell>
        </Dialog.Root>
      );
    }
    render(<BusyHarness />);
    expect(screen.getByRole("dialog", { name: "Working" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /close/i })).toBeDisabled();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog", { name: "Working" })).toBeInTheDocument();
  });
});
