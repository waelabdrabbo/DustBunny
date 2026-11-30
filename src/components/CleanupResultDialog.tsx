import { useCallback, useEffect, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useQuery } from "@tanstack/react-query";
import { CheckIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { formatBytes, formatCount, pluralize } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import type { CleanupActivity, DeleteMode } from "@/lib/types";
import { useHeldValue } from "@/lib/useHeldValue";
import { useReducedMotion } from "@/lib/useReducedMotion";
import Button from "./Button";
import DialogActions from "./DialogActions";
import DialogCloseButton from "./DialogCloseButton";
import DialogShell from "./DialogShell";

function useAnimatedNumber(
  target: number,
  active: boolean,
  reducedMotion: boolean,
): number {
  const [value, setValue] = useState(target);
  useEffect(() => {
    if (!active || reducedMotion || target <= 0) {
      setValue(target);
      return;
    }
    let frame = 0;
    const start = performance.now();
    const duration = 620;
    const step = (now: number) => {
      const progress = Math.min(1, (now - start) / duration);
      const eased = 1 - (1 - progress) ** 3;
      setValue(Math.round(target * eased));
      if (progress < 1) frame = requestAnimationFrame(step);
    };
    setValue(0);
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [active, reducedMotion, target]);
  return value;
}

export interface CleanupResultSummary {
  title?: string;
  description?: string;
  removed: number;
  failed: number;
  bytes: number;
  beforeBytes?: number;
  mode: DeleteMode;
  errors?: Array<{ path: string; message: string }>;
  showTrash?: boolean;
  hideZeroBytes?: boolean;
}

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  summary: CleanupResultSummary | null;
  activity?: CleanupActivity | null;
}

function AnimatedFreedBytes({
  bytes,
  active,
  reducedMotion,
  locale,
}: {
  bytes: number;
  active: boolean;
  reducedMotion: boolean;
  locale: string;
}) {
  const value = useAnimatedNumber(bytes, active, reducedMotion);
  return <p className="result-figure">{formatBytes(value, locale)}</p>;
}

/** Shared post-cleanup summary dialog used across cleanup, apps, runtimes, scan, and debloat panels. */
export default function CleanupResultDialog({
  open,
  onOpenChange,
  summary,
  activity: activityProp,
}: Props) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const reducedMotion = useReducedMotion();
  const toast = useAppStore((state) => state.toast);
  const shown = useHeldValue(open, summary);

  const activityQuery = useQuery({
    queryKey: ["cleanupActivity"],
    queryFn: () =>
      typeof api.cleanupActivity === "function"
        ? api.cleanupActivity()
        : Promise.resolve(null),
    enabled: open && activityProp === undefined,
    staleTime: 30_000,
    retry: false,
  });

  const activity =
    activityProp !== undefined ? activityProp : (activityQuery.data ?? null);

  const showTrashAction = useCallback(() => {
    void api.openTrash().catch((err: unknown) => {
      toast({
        title: t("errors.generic"),
        message: errorMessage(err),
        tone: "danger",
      });
    });
  }, [t, toast]);

  const showTrash = shown
    ? (shown.showTrash ?? (shown.mode === "trash" && shown.removed > 0))
    : false;
  const beforeBytes = shown?.beforeBytes ?? 0;
  const showFigure = Boolean(
    shown && (shown.bytes > 0 || !shown.hideZeroBytes),
  );
  const showMeter = Boolean(shown && shown.bytes > 0);
  const meterTotal = shown ? Math.max(beforeBytes, shown.bytes, 1) : 1;
  const remainingBytes = shown ? Math.max(0, beforeBytes - shown.bytes) : 0;
  const errors = shown?.errors ?? [];

  const description = shown
    ? (shown.description ??
      t(
        pluralize(
          shown.removed,
          shown.mode === "permanent"
            ? "cleanup.resultDeletedOne"
            : "cleanup.resultMovedOne",
          shown.mode === "permanent"
            ? "cleanup.resultDeletedMany"
            : "cleanup.resultMovedMany",
        ),
        { count: formatCount(shown.removed, locale) },
      ))
    : "";

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <DialogShell className="cleanup-result-dialog">
        <DialogCloseButton className="dialog-close-corner" />
        <div className="dialog-body cleanup-result-body">
          <div className="result-icon">
            <CheckIcon size={22} />
          </div>
          <Dialog.Title className="dialog-title">
            {shown?.title ?? t("cleanup.resultTitle")}
          </Dialog.Title>
          {shown && showFigure ? (
            <AnimatedFreedBytes
              bytes={shown.bytes}
              active={open}
              reducedMotion={reducedMotion}
              locale={locale}
            />
          ) : null}
          <Dialog.Description className="dialog-desc">
            {description}
          </Dialog.Description>
          {shown && showMeter ? (
            <div className="result-meter" aria-hidden="true">
              <div className="result-meter-track">
                {beforeBytes > shown.bytes ? (
                  <span
                    className="result-meter-remaining"
                    style={{
                      inlineSize: `${Math.max(
                        6,
                        Math.round((remainingBytes / meterTotal) * 100),
                      )}%`,
                    }}
                  />
                ) : null}
                <span className="result-meter-freed" />
              </div>
              <div className="result-meter-labels">
                <span>
                  {formatBytes(Math.max(beforeBytes, shown.bytes), locale)}
                </span>
                <span>
                  {i18n.dir(locale) === "rtl" ? "←" : "→"}{" "}
                  {formatBytes(remainingBytes, locale)}
                </span>
              </div>
            </div>
          ) : null}
          {showTrash ? (
            <p className="result-note">{t("cleanup.resultTrashNote")}</p>
          ) : null}
          {shown && shown.failed > 0 ? (
            <div className="cleanup-result-errors">
              <p className="form-error">
                {t("cleanup.resultFailed", { count: shown.failed })}
              </p>
              {errors.slice(0, 8).map((failure, index) => (
                <div key={`${failure.path}-${index}`}>
                  {failure.path ? <span dir="ltr">{failure.path}</span> : null}
                  <small>{failure.message}</small>
                </div>
              ))}
            </div>
          ) : null}
          {activity && activity.session_count > 0 ? (
            <p className="result-total">
              {activity.unknown_bytes > 0
                ? t("cleanup.activityAllTimeUnknown", {
                    deleted: formatBytes(activity.deleted_bytes, locale),
                    trashed: formatBytes(activity.trashed_bytes, locale),
                    unknown: formatBytes(activity.unknown_bytes, locale),
                  })
                : t("cleanup.activityAllTime", {
                    deleted: formatBytes(activity.deleted_bytes, locale),
                    trashed: formatBytes(activity.trashed_bytes, locale),
                  })}
            </p>
          ) : null}
        </div>
        <DialogActions>
          {showTrash ? (
            <Button type="button" onClick={showTrashAction}>
              {t("cleanup.showTrash")}
            </Button>
          ) : null}
          <Button
            type="button"
            onClick={() => onOpenChange(false)}
            variant="primary"
          >
            {t("cleanup.done")}
          </Button>
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}
