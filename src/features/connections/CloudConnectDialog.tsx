import { useEffect, useRef, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { Loader2, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { api, onCloudConnect } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { providerLabel } from "@/lib/remote";
import type { CloudConnectEvent } from "@/lib/types";

interface Props {
  open: boolean;
  provider: string;
  onOpenChange: (open: boolean) => void;
  onFinished: (remote: string) => void;
}

export default function CloudConnectDialog({
  open,
  provider,
  onOpenChange,
  onFinished,
}: Props) {
  const { t } = useTranslation();
  const [event, setEvent] = useState<CloudConnectEvent | null>(null);
  const [error, setError] = useState<string | null>(null);
  const finishedRef = useRef(onFinished);
  const closeRef = useRef(onOpenChange);

  useEffect(() => {
    finishedRef.current = onFinished;
    closeRef.current = onOpenChange;
  }, [onFinished, onOpenChange]);

  useEffect(() => {
    if (!open) return;
    setEvent(null);
    setError(null);
    let active = true;
    let dispose: (() => void) | undefined;
    void onCloudConnect((next) => {
      if (!active || next.provider !== provider) return;
      setEvent(next);
      if (next.state === "finished") {
        finishedRef.current(next.remote);
        closeRef.current(false);
      }
    }).then((cleanup) => {
      dispose = cleanup;
    });
    void api
      .cloudConnect(provider)
      .then((result) => {
        if (!active) return;
        if (!result.started) {
          finishedRef.current(result.remote);
          closeRef.current(false);
        }
      })
      .catch((err) => {
        if (active) setError(errorMessage(err));
      });
    return () => {
      active = false;
      dispose?.();
    };
  }, [open, provider]);

  const cancel = () => {
    void api.cloudConnectCancel();
    onOpenChange(false);
  };

  const state = event?.state ?? "starting";
  return (
    <Dialog.Root open={open} onOpenChange={(next) => !next && cancel()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content cloud-connect-dialog"
          aria-describedby="cloud-connect-desc"
        >
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">
                {t("connections.connectProvider", {
                  provider: providerLabel(provider) || provider,
                })}
              </Dialog.Title>
              <Dialog.Description
                id="cloud-connect-desc"
                className="dialog-desc"
              >
                {t("connections.browserHint")}
              </Dialog.Description>
            </div>
            <button
              type="button"
              className="icon-button"
              aria-label={t("common.close")}
              onClick={cancel}
            >
              <X size={18} />
            </button>
          </div>
          <div
            className="cloud-connect-status"
            role="status"
            aria-live="polite"
          >
            {error ? (
              <p className="form-error" role="alert">
                {error}
              </p>
            ) : (
              <>
                <span className="inline-loading">
                  <Loader2 size={16} className="spin" />
                  {t(`connections.connectState.${state}`)}
                </span>
                {event?.url ? (
                  <button
                    type="button"
                    className="button ghost small"
                    onClick={() => void api.openUrl(event.url!)}
                  >
                    {t("connections.openAuthorization")}
                  </button>
                ) : null}
                {event?.message ? (
                  <p className="field-hint">{event.message}</p>
                ) : null}
              </>
            )}
          </div>
          <div className="dialog-actions">
            <button type="button" className="button ghost" onClick={cancel}>
              {t("common.cancel")}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
