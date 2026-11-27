import { useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { formatBytes, formatCount } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { useRevealLabel } from "@/lib/useNativeLabels";
import type { ExportFormat } from "@/lib/types";
import Button from "@/components/Button";
import Select from "@/components/Select";
import DialogShell from "@/components/DialogShell";
import DialogActions from "@/components/DialogActions";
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
      >
        <div className="dialog-body export-dialog-body">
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
        </div>
        <DialogActions>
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
            onClick={() => runExport.mutate()}
          >
            {t("export.saveAction")}
          </Button>
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}
