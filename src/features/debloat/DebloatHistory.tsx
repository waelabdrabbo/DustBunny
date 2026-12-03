import { useMemo } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { ArrowCounterClockwiseIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { formatCount, formatRelative } from "@/lib/format";
import {
  historyKindKey,
  historyRestoreStates,
  historyStatusKey,
  itemStatusKey,
  localizedState,
  riskKey,
} from "@/lib/debloat";
import type {
  DebloatBaselineView,
  DebloatHistoryRecord,
  DebloatProgressEvent,
} from "@/lib/types";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import DisclosureItem from "@/components/Disclosure";
import DialogCloseButton from "@/components/DialogCloseButton";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import Tag, { type TagTone } from "@/components/Tag";
import DialogShell from "@/components/DialogShell";
import type { FeedbackApi, FeedbackItem } from "@/lib/feedback";
import RowFeedback from "@/components/RowFeedback";
import DebloatProgress from "./DebloatProgress";
import { useToggleSet } from "@/lib/useToggleSet";

const statusTone: Record<string, TagTone> = {
  completed: "live",
  partial: "warning",
  failed: "danger",
  preview: "quiet",
};

const itemStatusTone: Record<string, TagTone> = {
  changed: "live",
  already: "quiet",
  failed: "danger",
  skipped: "quiet",
  preview: "quiet",
};

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  history: DebloatHistoryRecord[];
  baseline: DebloatBaselineView[];
  busy: boolean;
  locale: string;
  onRestoreAll: () => void;
  onRestoreRecord: (record: DebloatHistoryRecord, tweakIds: string[]) => void;
  onRestoreItem: (record: DebloatHistoryRecord, tweakId: string) => void;
  /** The dialog's slot, for a restore that failed before reaching any row. */
  feedback: FeedbackApi;
  /** One item's restore outcome, keyed `${record.id}:${tweak_id}`. */
  itemFeedback?: ReadonlyMap<string, FeedbackItem>;
  onDismissItemFeedback?: (key: string) => void;
  /** The step of the restore running from here, while `busy`. */
  progress?: DebloatProgressEvent | null;
  /** The `${record.id}:${tweak_id}` of the single item being restored. */
  restoringKey?: string | null;
}

export default function DebloatHistory({
  open,
  onOpenChange,
  history,
  baseline,
  busy,
  locale,
  onRestoreAll,
  onRestoreRecord,
  onRestoreItem,
  feedback,
  itemFeedback,
  onDismissItemFeedback,
  progress = null,
  restoringKey = null,
}: Props) {
  const { t } = useTranslation();
  const [expanded, toggle] = useToggleSet<string>();
  const records = history.slice(0, 25);
  const restoreStates = useMemo(
    () => historyRestoreStates(history, baseline),
    [history, baseline],
  );

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        if (!next && busy) return;
        onOpenChange(next);
      }}
    >
      <DialogShell
        title={t("debloat.historyTitle")}
        headerActions={
          <div className="debloat-history-dialog-actions">
            {busy && progress && !restoringKey ? (
              <DebloatProgress
                progress={progress}
                short
                className="debloat-history-progress"
              />
            ) : baseline.length > 0 ? (
              <Button
                type="button"
                variant="subtle"
                size="sm"
                disabled={busy}
                onClick={onRestoreAll}
              >
                {t("debloat.restoreAllCount", { count: baseline.length })}
              </Button>
            ) : null}
            <DialogCloseButton />
          </div>
        }
        className="debloat-history-dialog"
        feedback={feedback}
      >
        <div className="dialog-body debloat-history-body">
          {records.length === 0 ? (
            <EmptyState
              illustration={<BrandIllustration kind="history" />}
              title={t("debloat.historyEmpty")}
            />
          ) : (
            <ul className="disclosure-list debloat-history-list">
              {records.map((record) => {
                const isOpen = expanded.has(record.id);
                const changed = record.items.filter(
                  (item) => item.status === "changed",
                ).length;
                const failed = record.items.filter(
                  (item) => item.status === "failed",
                ).length;
                const restoreState = restoreStates.get(record.id);
                const restorableIds = restoreState?.restorableIds ?? [];
                const allRestored = restoreState?.allRestored ?? false;
                return (
                  <DisclosureItem
                    key={record.id}
                    open={isOpen}
                    onToggle={() => toggle(record.id)}
                    summary={
                      <>
                        <span className="debloat-history-kind">
                          {t(historyKindKey(record.kind))}
                        </span>
                        <span className="disclosure-time">
                          {formatRelative(record.finished_at, locale)}
                        </span>
                        <Tag tone={statusTone[record.status] ?? "neutral"}>
                          {t(historyStatusKey(record.status))}
                        </Tag>
                        {allRestored ? (
                          <Tag tone="quiet">{t("debloat.restoredTag")}</Tag>
                        ) : null}
                        <span className="disclosure-meta">
                          {changed > 0
                            ? t("debloat.historyChanged", {
                                count: changed,
                                formatted: formatCount(changed, locale),
                              })
                            : null}
                          {failed > 0
                            ? ` · ${t("debloat.historyFailed", {
                                count: failed,
                                formatted: formatCount(failed, locale),
                              })}`
                            : null}
                        </span>
                      </>
                    }
                  >
                    <div className="debloat-history-detail">
                      <div className="debloat-history-meta">
                        <span>{record.os_name}</span>
                        {record.requires_restart !== "none" ? (
                          <Tag tone="warning">{t("debloat.restartNeeded")}</Tag>
                        ) : null}
                        {record.dry_run && record.status !== "preview" ? (
                          <Tag tone="quiet">{t("debloat.dryRun")}</Tag>
                        ) : null}
                        {restorableIds.length > 0 ? (
                          <IconButton
                            type="button"
                            size="sm"
                            label={t("debloat.restoreThisRun")}
                            disabled={busy}
                            onClick={() =>
                              onRestoreRecord(record, restorableIds)
                            }
                          >
                            <ArrowCounterClockwiseIcon />
                          </IconButton>
                        ) : null}
                      </div>
                      <ul className="debloat-history-items">
                        {record.items.map((item) => {
                          const itemRestore =
                            restoreState?.items.get(item.tweak_id) ?? "none";
                          const rowKey = `${record.id}:${item.tweak_id}`;
                          return (
                            <li key={`${record.id}-${item.tweak_id}`}>
                              <div className="debloat-history-item-main">
                                <div>
                                  <strong>{item.name}</strong>
                                  <p>
                                    <span>
                                      {localizedState(t, item.before_label)}
                                    </span>
                                    <span aria-hidden="true">→</span>
                                    <span>
                                      {localizedState(t, item.after_label)}
                                    </span>
                                  </p>
                                </div>
                                <div className="debloat-history-item-side">
                                  <Tag
                                    tone={
                                      itemStatusTone[item.status] ?? "quiet"
                                    }
                                  >
                                    {t(itemStatusKey(item.status))}
                                  </Tag>
                                  <Tag tone="quiet">
                                    {t(riskKey[item.risk])}
                                  </Tag>
                                  {itemRestore === "restorable" ? (
                                    <Button
                                      type="button"
                                      variant="ghost"
                                      size="sm"
                                      disabled={busy}
                                      loading={restoringKey === rowKey}
                                      onClick={() =>
                                        onRestoreItem(record, item.tweak_id)
                                      }
                                    >
                                      {t("debloat.restore")}
                                    </Button>
                                  ) : itemRestore === "restored" ? (
                                    <Tag tone="quiet">
                                      {t("debloat.restoredTag")}
                                    </Tag>
                                  ) : null}
                                </div>
                              </div>
                              {item.message ? (
                                <p className="debloat-history-message">
                                  {item.message}
                                </p>
                              ) : null}
                              <RowFeedback
                                feedback={itemFeedback?.get(rowKey) ?? null}
                                onDismiss={
                                  onDismissItemFeedback
                                    ? () => onDismissItemFeedback(rowKey)
                                    : undefined
                                }
                              />
                            </li>
                          );
                        })}
                      </ul>
                      {record.warnings.length > 0 ? (
                        <ul className="debloat-history-warnings">
                          {record.warnings.map((warning) => (
                            <li key={warning}>{warning}</li>
                          ))}
                        </ul>
                      ) : null}
                    </div>
                  </DisclosureItem>
                );
              })}
            </ul>
          )}
        </div>
      </DialogShell>
    </Dialog.Root>
  );
}
