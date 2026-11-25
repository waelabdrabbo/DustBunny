import * as AlertDialog from "@radix-ui/react-alert-dialog";
import { useConfirmStore } from "@/lib/confirm";

import Button from "@/components/Button";
import DialogActions from "@/components/DialogActions";
/** The one destructive confirmation surface: no native sheet, no `window.confirm`. */
export default function ConfirmDialog() {
  const request = useConfirmStore((state) => state.request);
  const settle = useConfirmStore((state) => state.settle);

  return (
    <AlertDialog.Root
      open={request !== null}
      onOpenChange={(open) => {
        if (!open) settle(false);
      }}
    >
      {request ? (
        <AlertDialog.Portal>
          <AlertDialog.Overlay className="dialog-overlay" />
          <AlertDialog.Content
            className="dialog-content confirm-dialog"
            onCloseAutoFocus={(event) => {
              const target = request.returnFocus;
              if (!target?.isConnected) return;
              event.preventDefault();
              target.focus();
            }}
          >
            <AlertDialog.Title className="dialog-title">
              {request.title}
            </AlertDialog.Title>
            <AlertDialog.Description className="dialog-desc">
              {request.message}
            </AlertDialog.Description>
            <DialogActions>
              <AlertDialog.Cancel asChild>
                <Button
                  type="button"
                  onClick={() => settle(false)}
                  variant="ghost"
                >
                  {request.cancelLabel}
                </Button>
              </AlertDialog.Cancel>
              <AlertDialog.Action asChild>
                <Button
                  type="button"
                  onClick={() => settle(true)}
                  variant={request.tone === "primary" ? "primary" : "danger"}
                >
                  {request.okLabel}
                </Button>
              </AlertDialog.Action>
            </DialogActions>
          </AlertDialog.Content>
        </AlertDialog.Portal>
      ) : null}
    </AlertDialog.Root>
  );
}
