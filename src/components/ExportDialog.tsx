import { useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation } from "@tanstack/react-query";
import { DownloadSimpleIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { formatBytes, formatCount } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useReturnFocus } from "@/lib/useReturnFocus";
import type { ExportFormat } from "@/lib/types";
import Button from "@/components/Button";
import DialogCloseButton from "@/components/DialogCloseButton";
import DialogHeader from "@/components/DialogHeader";
import Select from "@/components/Select";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  scanId: string;
  target: "scan" | "cleanup";
  focusId?: number | null;
  defaultStem?: string;
  locale: string;
}

const formatExtensions: Record<ExportFormat, string> = {
  csv: "csv",
  json: "json",
  markdown: "md",
};

export default function ExportDialog({
  open,
  onOpenChange,
  scanId,
  target,
  focusId = null,
  defaultStem = "dustbunny-report",
  locale,
}: Props) {
  const { t } = useTranslation();
  const returnFocus = useReturnFocus();
  const toast = useAppStore((state) => state.toast);
  const revealLabel = useRevealLabel();
  const [format, setFormat] = useState<ExportFormat>("csv");
  const [scope, setScope] = useState<"focus" | "full">(
    focusId !== null ? "focus" : "full",
  );
  const [depth, setDepth] = useState("4");

  const runExport = useMutation({
    mutationFn: async () => {
      const ext = formatExtensions[format];
      const destPath = await api.pickSaveFile(
        t("export.dialogTitle"),
        `${defaultStem}.${ext}`,
        ext,
      );
      if (!destPath) return null;
      if (target === "cleanup") {
        return api.cleanupExport(scanId, destPath, format);
      }
      return api.scanExport(scanId, destPath, {
        format,
        focus_id: scope === "focus" ? focusId : null,
        max_depth: Number(depth),
        max_rows: 50_000,
      });
    },
    onSuccess: (stats) => {
      if (!stats) return;
      onOpenChange(false);
      toast({
        title: t("export.successTitle"),
        message: t("export.successBody", {
          rows: formatCount(stats.rows, locale),
          size: formatBytes(stats.bytes_written, locale),
        }),
        tone: "success",
        action: {
          label: revealLabel,
          onClick: () => void api.revealPath(stats.path).catch(() => {}),
        },
      });
    },
    onError: (err) => {
      toast({
        title: t("errors.generic"),
        message: errorMessage(err),
        tone: "danger",
      });
    },
  });

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content export-dialog"
          {...returnFocus}
        >
          <DialogHeader
            title={t("export.dialogTitle")}
            description={
              target === "cleanup"
                ? t("export.cleanupSubtitle")
                : t("export.scanSubtitle")
            }
            actions={<DialogCloseButton />}
          />
          <div className="dialog-body export-dialog-body">
            <div className="export-field">
              <span className="field-label">{t("export.format")}</span>
              <div
                className="segmented wide"
                role="group"
                aria-label={t("export.format")}
              >
                {(["csv", "json", "markdown"] as ExportFormat[]).map(
                  (value) => (
                    <button
                      key={value}
                      type="button"
                      className={format === value ? "is-active" : ""}
                      aria-pressed={format === value}
                      onClick={() => setFormat(value)}
                    >
                      {value === "markdown" ? "Markdown" : value.toUpperCase()}
                    </button>
                  ),
                )}
              </div>
            </div>

            {target === "scan" && focusId !== null ? (
              <div className="export-field">
                <span className="field-label">{t("export.scope")}</span>
                <div
                  className="segmented wide"
                  role="group"
                  aria-label={t("export.scope")}
                >
                  <button
                    type="button"
                    className={scope === "focus" ? "is-active" : ""}
                    aria-pressed={scope === "focus"}
                    onClick={() => setScope("focus")}
                  >
                    {t("export.scopeFocus")}
                  </button>
                  <button
                    type="button"
                    className={scope === "full" ? "is-active" : ""}
                    aria-pressed={scope === "full"}
                    onClick={() => setScope("full")}
                  >
                    {t("export.scopeFull")}
                  </button>
                </div>
              </div>
            ) : null}

            {target === "scan" ? (
              <div className="cleanup-rule-row">
                <span>{t("export.depth")}</span>
                <Select
                  aria-label={t("export.depth")}
                  value={depth}
                  onValueChange={setDepth}
                  options={[
                    {
                      value: "2",
                      label: t("export.depthLevels", { count: 2 }),
                    },
                    {
                      value: "4",
                      label: t("export.depthLevels", { count: 4 }),
                    },
                    {
                      value: "8",
                      label: t("export.depthLevels", { count: 8 }),
                    },
                    { value: "64", label: t("export.depthAll") },
                  ]}
                />
              </div>
            ) : null}
          </div>
          <div className="dialog-actions">
            <Button
              type="button"
              variant="ghost"
              onClick={() => onOpenChange(false)}
            >
              {t("common.cancel")}
            </Button>
            <Button
              type="button"
              variant="primary"
              loading={runExport.isPending}
              icon={<DownloadSimpleIcon size={14} />}
              onClick={() => runExport.mutate()}
            >
              {t("export.saveAction")}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
