import { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { FolderPlus, Loader2, ScanLine, X } from "lucide-react";
import { useMutation } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import { useAppStore } from "@/lib/store";

export default function ScanWizard() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const open = useAppStore((state) => state.wizardOpen);
  const close = useAppStore((state) => state.closeWizard);
  const toast = useAppStore((state) => state.toast);
  const [roots, setRoots] = useState<string[]>([]);
  const [includeHidden, setIncludeHidden] = useState(true);
  const [crossFilesystems, setCrossFilesystems] = useState(false);
  const [liveUpdates, setLiveUpdates] = useState(true);
  const [excludeText, setExcludeText] = useState("");
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      setRoots(useAppStore.getState().wizardRoots);
      setError(null);
    }
  }, [open]);

  const start = useMutation({
    mutationFn: () =>
      api.startScan({
        roots,
        include_hidden: includeHidden,
        cross_filesystems: crossFilesystems,
        live_updates: liveUpdates,
        exclude_patterns: excludeText
          .split("\n")
          .map((value) => value.trim())
          .filter(Boolean),
        save: true,
      }),
    onSuccess: (summary) => {
      close();
      navigate(`/scan/${summary.id}`);
    },
    onError: (err: unknown) => {
      const message = typeof err === "string" ? err : err instanceof Error ? err.message : String(err);
      setError(message);
      toast({ title: t("errors.scanStart"), message, tone: "danger" });
    },
  });

  const addFolder = async () => {
    try {
      const folder = await api.pickFolder(t("wizard.addFolder"));
      if (folder && !roots.includes(folder)) {
        setRoots((current) => [...current, folder]);
      }
    } catch (err) {
      setError(String(err));
    }
  };

  const removeRoot = (root: string) => {
    setRoots((current) => current.filter((item) => item !== root));
  };

  return (
    <Dialog.Root open={open} onOpenChange={(next) => (next ? undefined : close())}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog-content scan-wizard" aria-describedby="scan-wizard-desc">
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">{t("wizard.title")}</Dialog.Title>
              <Dialog.Description id="scan-wizard-desc" className="dialog-desc">
                {t("wizard.subtitle")}
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <button type="button" className="icon-button" aria-label={t("common.close")}>
                <X size={18} />
              </button>
            </Dialog.Close>
          </div>

          <div className="wizard-body">
            <section className="wizard-section">
              <div className="section-label-row">
                <span className="section-label">{t("wizard.roots")}</span>
                <button type="button" className="button ghost small" onClick={addFolder}>
                  <FolderPlus size={15} />
                  {t("wizard.addFolder")}
                </button>
              </div>
              <div className="root-picker">
                {roots.length === 0 ? (
                  <button type="button" className="root-empty" onClick={addFolder}>
                    <FolderPlus size={20} />
                    <span>{t("wizard.addFolder")}</span>
                  </button>
                ) : (
                  roots.map((root) => (
                    <div className="root-row" key={root}>
                      <span className="root-path" dir="ltr">
                        {root}
                      </span>
                      <button
                        type="button"
                        className="icon-button tiny"
                        onClick={() => removeRoot(root)}
                        aria-label={t("wizard.remove")}
                      >
                        <X size={14} />
                      </button>
                    </div>
                  ))
                )}
              </div>
            </section>

            <section className="wizard-section">
              <span className="section-label">{t("wizard.options")}</span>
              <div className="option-stack">
                <label className="check-row">
                  <input
                    type="checkbox"
                    checked={includeHidden}
                    onChange={(event) => setIncludeHidden(event.target.checked)}
                  />
                  <span>{t("wizard.includeHidden")}</span>
                </label>
                <label className="check-row">
                  <input
                    type="checkbox"
                    checked={crossFilesystems}
                    onChange={(event) => setCrossFilesystems(event.target.checked)}
                  />
                  <span>{t("wizard.crossFilesystems")}</span>
                </label>
                <label className="check-row">
                  <input
                    type="checkbox"
                    checked={liveUpdates}
                    onChange={(event) => setLiveUpdates(event.target.checked)}
                  />
                  <span>{t("wizard.liveUpdates")}</span>
                </label>
              </div>
            </section>

            <section className="wizard-section">
              <label className="section-label" htmlFor="exclude-patterns">
                {t("wizard.excludePatterns")}
              </label>
              <textarea
                id="exclude-patterns"
                className="field textarea"
                value={excludeText}
                onChange={(event) => setExcludeText(event.target.value)}
                placeholder={"**/node_modules/**\n**/.git/objects/**"}
                rows={3}
                dir="ltr"
              />
              <span className="field-hint">{t("wizard.excludeHint")}</span>
            </section>

            {error ? <p className="form-error">{error}</p> : null}
          </div>

          <div className="dialog-actions">
            <Dialog.Close asChild>
              <button type="button" className="button ghost">
                {t("common.cancel")}
              </button>
            </Dialog.Close>
            <button
              type="button"
              className="button primary"
              disabled={roots.length === 0 || start.isPending}
              onClick={() => start.mutate()}
            >
              {start.isPending ? <Loader2 size={16} className="spin" /> : <ScanLine size={16} />}
              {start.isPending ? t("wizard.starting") : t("wizard.start")}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
