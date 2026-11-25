import { useEffect, useRef, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { XIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { useReturnFocus } from "@/lib/useReturnFocus";
import { api, onCloudConnect } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { providerLabel } from "@/lib/remote";
import type { CloudConnectEvent } from "@/lib/types";

import Button from "@/components/Button";
import IconButton from "@/components/IconButton";
import DialogHeader from "@/components/DialogHeader";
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
  const returnFocus = useReturnFocus();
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
    })
      .then((cleanup) => {
        if (active) dispose = cleanup;
        else cleanup();
      })
      .catch((error) =>
        console.warn("cloud connect listener unavailable", error),
      );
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
    void api
      .cloudConnectCancel()
      .catch((error) => console.warn("cloud connect cancel failed", error));
    onOpenChange(false);
  };

  const state = event?.state ?? "starting";
  return (
    <Dialog.Root open={open} onOpenChange={(next) => !next && cancel()}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content cloud-connect-dialog"
          {...returnFocus}
        >
          <DialogHeader
            title={t("connections.connectProvider", {
              provider: providerLabel(provider) || provider,
            })}
            description={t("connections.browserHint")}
            actions={
              <IconButton onClick={cancel} label={t("common.close")}>
                <XIcon size={18} />
              </IconButton>
            }
          />
          <div
            className="cloud-connect-status dialog-body"
            role="status"
            aria-live="polite"
          >
            {error ? (
              <p className="form-error" role="alert">
                {error}
              </p>
            ) : (
              <>
                <p className="cloud-connect-state">
                  {t(`connections.connectState.${state}`)}
                </p>
                <div className="progress-sweep" />
                {event?.url ? (
                  <Button
                    type="button"
                    onClick={() =>
                      void api
                        .openUrl(event.url!)
                        .catch((err) => setError(errorMessage(err)))
                    }
                    variant="ghost"
                    size="sm"
                  >
                    {t("connections.openAuthorization")}
                  </Button>
                ) : null}
                {event?.message ? (
                  <p className="field-hint">{event.message}</p>
                ) : null}
              </>
            )}
          </div>
          <div className="dialog-actions">
            <Button type="button" onClick={cancel} variant="ghost">
              {t("common.cancel")}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
