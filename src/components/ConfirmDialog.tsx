import * as AlertDialog from "@radix-ui/react-alert-dialog";
import { useConfirmStore } from "@/lib/confirm";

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
            <div className="dialog-actions">
              <AlertDialog.Cancel asChild>
                <button
                  type="button"
                  className="button ghost"
                  onClick={() => settle(false)}
                >
                  {request.cancelLabel}
                </button>
              </AlertDialog.Cancel>
              <AlertDialog.Action asChild>
                <button
                  type="button"
                  className="button danger-button"
                  onClick={() => settle(true)}
                >
                  {request.okLabel}
                </button>
              </AlertDialog.Action>
            </div>
          </AlertDialog.Content>
        </AlertDialog.Portal>
      ) : null}
    </AlertDialog.Root>
  );
}
