import { useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation } from "@tanstack/react-query";
import { FolderOpenIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useFeedbackState } from "@/lib/feedback";
import { formatBytes, formatCount } from "@/lib/format";
import { useRevealLabel } from "@/lib/useNativeLabels";
import type { ExportFormat } from "@/lib/types";
import Button from "@/components/Button";
import Select from "@/components/Select";
import DialogShell from "@/components/DialogShell";
import DialogActions from "@/components/DialogActions";
import SrStatus from "@/components/SrStatus";
import SegmentedControl from "./SegmentedControl";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  scanId: string;
  target: "scan" | "cleanup" | "comparison";
  comparisonPair?: { baseId: string; targetId: string };
  focusId?: number | null;
  defaultStem?: string;
  locale: string;
}

const formatExtensions: Record<ExportFormat, string> = {
  csv: "csv",
  json: "json",
  markdown: "md",
};

interface ExportedReport {
  path: string;
  rows: number;
  bytes: number;
}

export default function ExportDialog({
  open,
  onOpenChange,
  scanId,
  target,
  comparisonPair,
  focusId = null,
  defaultStem = "dustbunny-report",
  locale,
}: Props) {
  const { t } = useTranslation();
  const feedback = useFeedbackState();
  const clearFeedback = feedback.clear;
  const revealLabel = useRevealLabel();
  const [format, setFormat] = useState<ExportFormat>("csv");
  const [scope, setScope] = useState<"focus" | "full">(
    focusId !== null ? "focus" : "full",
  );
  const [depth, setDepth] = useState("4");
  const [exported, setExported] = useState<ExportedReport | null>(null);

  useEffect(() => {
    if (!open) return;
    setScope(focusId !== null ? "focus" : "full");
    setExported(null);
    clearFeedback();
  }, [clearFeedback, focusId, open]);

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
      if (target === "comparison" && comparisonPair) {
        return api.comparisonExport(
          comparisonPair.baseId,
          comparisonPair.targetId,
          destPath,
          format,
        );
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
      setExported({
        path: stats.path,
        rows: stats.rows,
        bytes: stats.bytes_written,
      });
    },
    onError: (err) =>
      feedback.notify({
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      }),
  });

  const revealExport = (path: string) =>
    void api.revealPath(path).catch((error) =>
      feedback.notify({
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(error),
      }),
    );

  const handleOpenChange = (next: boolean) => {
    if (!next && runExport.isPending) return;
    if (!next) {
      setExported(null);
      feedback.clear();
    }
    onOpenChange(next);
  };

  const savedSummary = exported
    ? t("export.successBody", {
        rows: formatCount(exported.rows, locale),
        size: formatBytes(exported.bytes, locale),
      })
    : null;

  return (
    <Dialog.Root open={open} onOpenChange={handleOpenChange}>
      <DialogShell
        title={t("export.dialogTitle")}
        description={
          target === "cleanup"
            ? t("export.cleanupSubtitle")
            : target === "comparison"
              ? t("export.comparisonSubtitle")
              : t("export.scanSubtitle")
        }
        className="export-dialog"
        busy={runExport.isPending}
        feedback={feedback}
      >
        <div className="dialog-body export-dialog-body">
          {exported ? (
            <>
              <SrStatus>{t("export.successTitle")}</SrStatus>
              <div className="settings-readonly">
                <FolderOpenIcon size={16} />
                <div>
                  <span>{t("export.successTitle")}</span>
                  <code dir="ltr">{exported.path}</code>
                  <p className="field-hint">{savedSummary}</p>
                </div>
              </div>
            </>
          ) : (
            <>
              <div className="export-field">
                <span className="field-label">{t("export.format")}</span>
                <SegmentedControl
                  label={t("export.format")}
                  value={format}
                  onChange={setFormat}
                  wide
                  options={(["csv", "json", "markdown"] as ExportFormat[]).map(
                    (value) => ({
                      value,
                      label:
                        value === "markdown" ? "Markdown" : value.toUpperCase(),
                    }),
                  )}
                />
              </div>

              {target === "scan" && focusId !== null ? (
                <div className="export-field">
                  <span className="field-label">{t("export.scope")}</span>
                  <SegmentedControl
                    label={t("export.scope")}
                    value={scope}
                    onChange={setScope}
                    wide
                    options={[
                      { value: "focus", label: t("export.scopeFocus") },
                      { value: "full", label: t("export.scopeFull") },
                    ]}
                  />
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
            </>
          )}
        </div>
        <DialogActions>
          {exported ? (
            <>
              <Button
                type="button"
                variant="ghost"
                onClick={() => revealExport(exported.path)}
              >
                {revealLabel}
              </Button>
              <Button
                type="button"
                variant="primary"
                onClick={() => handleOpenChange(false)}
              >
                {t("cleanup.done")}
              </Button>
            </>
          ) : (
            <>
              <Button
                type="button"
                variant="ghost"
                disabled={runExport.isPending}
                onClick={() => handleOpenChange(false)}
              >
                {t("common.cancel")}
              </Button>
              <Button
                type="button"
                variant="primary"
                loading={runExport.isPending}
                onClick={() => runExport.mutate()}
              >
                {t("export.saveAction")}
              </Button>
            </>
          )}
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}
