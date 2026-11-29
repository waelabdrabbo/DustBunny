import { useEffect, useRef, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useTranslation } from "react-i18next";
import { api, onCloudConnect } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { providerLabel } from "@/lib/remote";
import type { CloudConnectEvent } from "@/lib/types";
import { useHeldValue } from "@/lib/useHeldValue";

import Button from "@/components/Button";
import ProgressBar from "@/components/ProgressBar";
import DialogShell from "@/components/DialogShell";
import DialogActions from "@/components/DialogActions";

const CONNECT_STEPS: Record<string, number> = {
  starting: 1 / 3,
  authorizing: 2 / 3,
  finished: 1,
};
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
  const shownProvider = useHeldValue(open, provider);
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
      <DialogShell
        title={t("connections.connectProvider", {
          provider: providerLabel(shownProvider) || shownProvider,
        })}
        description={t("connections.browserHint")}
        className="cloud-connect-dialog"
      >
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
              <ProgressBar
                value={CONNECT_STEPS[state] ?? 0}
                label={t(`connections.connectState.${state}`)}
              />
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
        <DialogActions>
          <Button type="button" onClick={cancel} variant="ghost">
            {t("common.cancel")}
          </Button>
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}
