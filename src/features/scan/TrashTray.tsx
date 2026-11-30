import {
  useState,
  type PointerEvent as ReactPointerEvent,
  type Ref,
} from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import Button from "@/components/Button";
import Select from "@/components/Select";
import TextButton from "@/components/TextButton";
import { cn, formatBytes } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import type { ChartMetric, DeleteMode } from "@/lib/types";
import type { ReclaimDialogMode } from "./ReclaimDialog";
import { useQueuedRows, useTrashQueue } from "./trashQueue";
import { rowBytes, type RowActions } from "./useRowActions";

type TrayActionMode = DeleteMode | ReclaimDialogMode;

interface Props {
  scanId: string;
  metric: ChartMetric;
  locale: string;
  actions: RowActions;
  trayRef: Ref<HTMLDivElement>;
  /** Something is being carried, so the tray shows it accepts a drop. */
  ready: boolean;
  /** The carried item is over the tray. */
  over: boolean;
  /** Renders into this host (the chart footer) instead of in place. */
  container?: HTMLElement | null;
  onPointerOver: () => void;
  onPointerOut: (event: ReactPointerEvent<HTMLDivElement>) => void;
}

/** The collected rows for the scan, and the one action that runs on them. */
export default function TrashTray({
  scanId,
  metric,
  locale,
  actions,
  trayRef,
  ready,
  over,
  container = null,
  onPointerOver,
  onPointerOut,
}: Props) {
  const { t } = useTranslation();
  const queued = useQueuedRows(scanId);
  const clear = useTrashQueue((state) => state.clear);
  const deleteMode = useAppStore((state) => state.deleteMode);
  const [modeOverride, setModeOverride] = useState<TrayActionMode | null>(null);
  const mode: TrayActionMode = modeOverride ?? deleteMode;
  const reclaim = mode === "offload" || mode === "archive";
  const bytes = queued.reduce((sum, row) => sum + rowBytes(row, metric), 0);

  const tray = (
    <div
      ref={trayRef}
      className={cn(
        "inspector-tray",
        container && "is-floating",
        queued.length > 0 && "is-filled",
        ready && "is-ready",
        over && "is-over",
      )}
      aria-live="polite"
      onPointerOver={onPointerOver}
      onPointerOut={onPointerOut}
    >
      {queued.length === 0 ? (
        <p className="inspector-tray-hint">
          <span>{t("inspector.dropHint")}</span>
        </p>
      ) : (
        <>
          <div className="inspector-tray-figure">
            <strong>
              {queued.length === 1
                ? t("inspector.queuedOne")
                : t("inspector.queuedMany", { count: queued.length })}
            </strong>
            <span>{formatBytes(bytes, locale)}</span>
          </div>
          <div className="inspector-tray-actions">
            <Select
              className="compact"
              value={mode}
              onValueChange={(value) =>
                setModeOverride(value as TrayActionMode)
              }
              aria-label={t("inspector.collectorMode")}
              options={[
                { value: "trash", label: t("cleanup.moveToTrash") },
                { value: "permanent", label: t("cleanup.deletePermanently") },
                { value: "offload", label: t("reclaim.moveToFolderMenu") },
                { value: "archive", label: t("reclaim.compressMenu") },
              ]}
            />
            <TextButton
              type="button"
              onClick={() => clear(scanId)}
              disabled={actions.trashPending}
            >
              {t("common.clear")}
            </TextButton>
            <Button
              size="sm"
              variant={reclaim ? "primary" : "danger"}
              loading={actions.trashPending}
              onClick={() => {
                if (mode === "offload" || mode === "archive") {
                  void actions.openReclaim(mode, queued);
                } else {
                  void actions.requestTrash(queued, mode);
                }
              }}
            >
              {t(
                mode === "offload"
                  ? "reclaim.offloadAction"
                  : mode === "archive"
                    ? "reclaim.archiveAction"
                    : mode === "permanent"
                      ? "inspector.delete"
                      : "inspector.trash",
              )}
            </Button>
          </div>
        </>
      )}
    </div>
  );

  return container ? createPortal(tray, container) : tray;
}
