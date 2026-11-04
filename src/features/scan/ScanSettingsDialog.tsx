import { useEffect, useState, type ReactElement } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Loader2, Save, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useAppStore } from "@/lib/store";
import type { Settings } from "@/lib/types";
import ScanSettingsFields from "./ScanSettingsFields";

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
  const toast = useAppStore((state) => state.toast);
  const hydrate = useAppStore((state) => state.hydrateFromSettings);
  const [open, setOpen] = useState(false);
  const query = useQuery({
    queryKey: ["settings"],
    queryFn: api.settingsGet,
    enabled: open,
  });
  const [draft, setDraft] = useState<Settings | null>(null);

  useEffect(() => {
    if (!open) setDraft(null);
    // Seed once per opening: a background refetch must not discard edits.
    else if (query.data) setDraft((current) => current ?? query.data);
  }, [open, query.data]);

  const save = useMutation({
    mutationFn: (settings: Settings) => api.settingsSet(settings),
    onSuccess: (settings) => {
      queryClient.setQueryData(["settings"], settings);
      hydrate(settings);
      toast({ title: t("settings.saved"), tone: "success" });
      setOpen(false);
    },
    onError: (error) =>
      toast({
        title: t("settings.saveError"),
        message: errorMessage(error),
        tone: "danger",
      }),
  });

  const update = <K extends keyof Settings>(key: K, value: Settings[K]) =>
    setDraft((current) => (current ? { ...current, [key]: value } : current));

  const ready = Boolean(draft);

  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Trigger asChild>{trigger}</Dialog.Trigger>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content scan-settings-dialog"
          aria-describedby="scan-settings-desc"
        >
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">
                {t("home.scanSettings")}
              </Dialog.Title>
              <Dialog.Description
                id="scan-settings-desc"
                className="dialog-desc"
              >
                {t("home.scanSettingsHint")}
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <button
                type="button"
                className="icon-button"
                aria-label={t("common.close")}
              >
                <X size={18} />
              </button>
            </Dialog.Close>
          </div>

          {ready && draft ? (
            <div className="scan-settings-body">
              <ScanSettingsFields settings={draft} update={update} />
            </div>
          ) : query.isError ? (
            <p className="form-error">{String(query.error)}</p>
          ) : (
            <div className="inline-loading">
              <Loader2 size={16} className="spin" />
              {t("common.loading")}
            </div>
          )}

          <div className="dialog-actions">
            <Dialog.Close asChild>
              <button type="button" className="button ghost">
                {t("common.cancel")}
              </button>
            </Dialog.Close>
            <button
              type="button"
              className="button primary"
              onClick={() => draft && save.mutate(draft)}
              disabled={!ready || save.isPending}
            >
              {save.isPending ? (
                <Loader2 size={15} className="spin" />
              ) : (
                <Save size={15} />
              )}
              {t("common.save")}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
