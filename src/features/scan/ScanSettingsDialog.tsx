import { useEffect, useState, type ReactElement } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Save, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useAppStore } from "@/lib/store";
import type { Settings } from "@/lib/types";
import ScanSettingsFields from "./ScanSettingsFields";

import Button from "@/components/Button";
import IconButton from "@/components/IconButton";
import Spinner from "@/components/Spinner";
import DialogHeader from "@/components/DialogHeader";
import LoadingState from "@/components/LoadingState";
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
    // Seed once per opening: a background refetch must not discard edits.
    if (open && query.data) setDraft((current) => current ?? query.data);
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
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        if (next) setDraft(null);
        setOpen(next);
      }}
    >
      <Dialog.Trigger asChild>{trigger}</Dialog.Trigger>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content scan-settings-dialog"
          aria-describedby="scan-settings-desc"
        >
          <DialogHeader
            title={t("home.scanSettings")}
            description={t("home.scanSettingsHint")}
            descriptionId="scan-settings-desc"
            actions={
              <Dialog.Close asChild>
                <IconButton label={t("common.close")}>
                  <X size={18} />
                </IconButton>
              </Dialog.Close>
            }
          />

          {ready && draft ? (
            <div className="scan-settings-body">
              <ScanSettingsFields settings={draft} update={update} />
            </div>
          ) : query.isError ? (
            <p className="form-error">{errorMessage(query.error)}</p>
          ) : (
            <LoadingState size={16} label={t("common.loading")} />
          )}

          <div className="dialog-actions">
            <Dialog.Close asChild>
              <Button type="button" variant="ghost">
                {t("common.cancel")}
              </Button>
            </Dialog.Close>
            <Button
              type="button"
              onClick={() => draft && save.mutate(draft)}
              disabled={!ready || save.isPending}
              variant="primary"
            >
              {save.isPending ? <Spinner size={15} /> : <Save size={15} />}
              {t("common.save")}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
