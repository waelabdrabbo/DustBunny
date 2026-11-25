import { useMemo, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import {
  ArrowCounterClockwiseIcon,
  CaretDownIcon,
  CaretRightIcon,
  ClockCounterClockwiseIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { cn, formatCount, formatRelative } from "@/lib/format";
import { useReturnFocus } from "@/lib/useReturnFocus";
import {
  historyKindKey,
  historyRestoreStates,
  historyStatusKey,
  itemStatusKey,
  localizedState,
  riskKey,
} from "@/lib/debloat";
import type { DebloatBaselineView, DebloatHistoryRecord } from "@/lib/types";
import Button from "@/components/Button";
import Collapse from "@/components/Collapse";
import DialogCloseButton from "@/components/DialogCloseButton";
import DialogHeader from "@/components/DialogHeader";
import EmptyState from "@/components/EmptyState";
import Tag, { type TagTone } from "@/components/Tag";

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
}: Props) {
  const { t } = useTranslation();
  const returnFocus = useReturnFocus();
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const records = history.slice(0, 25);
  const restoreStates = useMemo(
    () => historyRestoreStates(history, baseline),
    [history, baseline],
  );

  const toggle = (id: string) => {
    setExpanded((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        if (!next && busy) return;
        onOpenChange(next);
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content debloat-history-dialog"
          {...returnFocus}
        >
          <DialogHeader
            title={t("debloat.historyTitle")}
            description={t("debloat.historySubtitle")}
            actions={
              <div className="debloat-history-dialog-actions">
                {baseline.length > 0 ? (
                  <Button
                    type="button"
                    variant="subtle"
                    size="sm"
                    disabled={busy}
                    icon={<ArrowCounterClockwiseIcon size={12} />}
                    onClick={onRestoreAll}
                  >
                    {t("debloat.restoreAllCount", { count: baseline.length })}
                  </Button>
                ) : null}
                <DialogCloseButton />
              </div>
            }
          />
          <div className="dialog-body debloat-history-body">
            {records.length === 0 ? (
              <EmptyState
                icon={ClockCounterClockwiseIcon}
                title={t("debloat.historyEmpty")}
              />
            ) : (
              <ul className="debloat-history-list">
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
                    <li
                      key={record.id}
                      className={cn(
                        "debloat-history-record",
                        isOpen && "is-open",
                      )}
                    >
                      <button
                        type="button"
                        className="debloat-history-summary"
                        aria-expanded={isOpen}
                        onClick={() => toggle(record.id)}
                      >
                        <span
                          className="debloat-history-chevron"
                          aria-hidden="true"
                        >
                          {isOpen ? (
                            <CaretDownIcon size={14} />
                          ) : (
                            <CaretRightIcon size={14} />
                          )}
                        </span>
                        <span className="debloat-history-kind">
                          {t(historyKindKey(record.kind))}
                        </span>
                        <span className="debloat-history-time">
                          {formatRelative(record.finished_at, locale)}
                        </span>
                        <Tag tone={statusTone[record.status] ?? "neutral"}>
                          {t(historyStatusKey(record.status))}
                        </Tag>
                        {allRestored ? (
                          <Tag tone="quiet">{t("debloat.restoredTag")}</Tag>
                        ) : null}
                        <span className="debloat-history-counts">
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
                      </button>
                      <Collapse open={isOpen}>
                        <div className="debloat-history-detail">
                          <div className="debloat-history-meta">
                            <span>{record.os_name}</span>
                            {record.requires_restart !== "none" ? (
                              <Tag tone="warning">
                                {t("debloat.restartNeeded")}
                              </Tag>
                            ) : null}
                            {record.dry_run && record.status !== "preview" ? (
                              <Tag tone="quiet">{t("debloat.dryRun")}</Tag>
                            ) : null}
                            {restorableIds.length > 0 ? (
                              <Button
                                type="button"
                                variant="subtle"
                                size="sm"
                                disabled={busy}
                                icon={<ArrowCounterClockwiseIcon size={12} />}
                                onClick={() =>
                                  onRestoreRecord(record, restorableIds)
                                }
                              >
                                {t("debloat.restoreThisRun")}
                              </Button>
                            ) : null}
                          </div>
                          <ul className="debloat-history-items">
                            {record.items.map((item) => {
                              const itemRestore =
                                restoreState?.items.get(item.tweak_id) ??
                                "none";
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
                      </Collapse>
                    </li>
                  );
                })}
              </ul>
            )}
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
