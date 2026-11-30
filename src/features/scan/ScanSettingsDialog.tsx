import { useState, type ReactElement } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useAppStore } from "@/lib/store";
import { useFeedbackState } from "@/lib/feedback";
import type { Settings } from "@/lib/types";
import ScanSettingsFields from "./ScanSettingsFields";

import Button from "@/components/Button";
import LoadingState from "@/components/LoadingState";
import DialogShell from "@/components/DialogShell";
import DialogActions from "@/components/DialogActions";
interface Props {
  /** The control that opens the dialog; it takes focus back when the dialog closes. */
  trigger: ReactElement;
}

/**
 * The scanning options from Settings, reachable where a scan starts. Edits are
 * saved with the rest of the app settings, so both surfaces stay in step.
 */
export default function ScanSettingsDialog({ trigger }: Props) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const feedback = useFeedbackState();
  const hydrate = useAppStore((state) => state.hydrateFromSettings);
  const [open, setOpen] = useState(false);
  const query = useQuery({
    queryKey: ["settings"],
    queryFn: api.settingsGet,
    enabled: open,
  });
  const [draft, setDraft] = useState<Settings | null>(null);
  const currentSettings = draft ?? query.data ?? null;

  const save = useMutation({
    mutationFn: (settings: Settings) => api.settingsSet(settings),
    onSuccess: (settings) => {
      queryClient.setQueryData(["settings"], settings);
      hydrate(settings);
      setOpen(false);
    },
    onError: (error) =>
      feedback.notify({
        tone: "error",
        title: t("settings.saveError"),
        message: errorMessage(error),
      }),
  });

  const update = <K extends keyof Settings>(key: K, value: Settings[K]) =>
    setDraft((current) => {
      const base = current ?? query.data;
      return base ? { ...base, [key]: value } : current;
    });

  const ready = Boolean(currentSettings);

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        if (next) setDraft(null);
        setOpen(next);
      }}
    >
      <Dialog.Trigger asChild>{trigger}</Dialog.Trigger>
      <DialogShell
        title={t("home.scanSettings")}
        description={t("home.scanSettingsHint")}
        className="scan-settings-dialog"
        returnFocus={false}
        feedback={feedback}
      >
        <div className="dialog-body">
          {ready && currentSettings ? (
            <div className="scan-settings-body">
              <ScanSettingsFields settings={currentSettings} update={update} />
            </div>
          ) : query.isError ? (
            <p className="form-error">{errorMessage(query.error)}</p>
          ) : (
            <LoadingState shape="form" rows={3} label={t("common.loading")} />
          )}
        </div>

        <DialogActions>
          <Dialog.Close asChild>
            <Button type="button" variant="ghost">
              {t("common.cancel")}
            </Button>
          </Dialog.Close>
          <Button
            type="button"
            onClick={() => currentSettings && save.mutate(currentSettings)}
            disabled={!ready}
            loading={save.isPending}
            variant="primary"
          >
            {t("common.save")}
          </Button>
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}
