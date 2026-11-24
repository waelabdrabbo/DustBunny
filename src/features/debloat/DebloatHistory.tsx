import { useMemo, useState } from "react";
import { ChevronDown, ChevronRight, History, RotateCcw } from "lucide-react";
import { useTranslation } from "react-i18next";
import { cn, formatCount, formatRelative } from "@/lib/format";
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
  history: DebloatHistoryRecord[];
  baseline: DebloatBaselineView[];
  busy: boolean;
  locale: string;
  onRestoreRecord: (record: DebloatHistoryRecord, tweakIds: string[]) => void;
  onRestoreItem: (record: DebloatHistoryRecord, tweakId: string) => void;
}

export default function DebloatHistory({
  history,
  baseline,
  busy,
  locale,
  onRestoreRecord,
  onRestoreItem,
}: Props) {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const records = history.slice(0, 8);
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
    <section
      className="debloat-history"
      aria-labelledby="debloat-history-title"
    >
      <div className="debloat-history-head">
        <div>
          <h2 id="debloat-history-title">
            <History size={16} aria-hidden="true" />
            {t("debloat.historyTitle")}
          </h2>
          <p>{t("debloat.historySubtitle")}</p>
        </div>
      </div>
      {records.length === 0 ? (
        <p className="debloat-history-empty">{t("debloat.historyEmpty")}</p>
      ) : (
        <ul className="debloat-history-list">
          {records.map((record) => {
            const open = expanded.has(record.id);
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
                className={cn("debloat-history-record", open && "is-open")}
              >
                <button
                  type="button"
                  className="debloat-history-summary"
                  aria-expanded={open}
                  onClick={() => toggle(record.id)}
                >
                  <span className="debloat-history-chevron" aria-hidden="true">
                    {open ? (
                      <ChevronDown size={14} />
                    ) : (
                      <ChevronRight size={14} />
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
                <Collapse open={open}>
                  <div className="debloat-history-detail">
                    <div className="debloat-history-meta">
                      <span>{record.os_name}</span>
                      {record.requires_restart !== "none" ? (
                        <Tag tone="warning">{t("debloat.restartNeeded")}</Tag>
                      ) : null}
                      {record.dry_run ? (
                        <Tag tone="quiet">{t("debloat.dryRun")}</Tag>
                      ) : null}
                      {restorableIds.length > 0 ? (
                        <Button
                          type="button"
                          variant="subtle"
                          size="sm"
                          disabled={busy}
                          icon={<RotateCcw size={12} />}
                          onClick={() => onRestoreRecord(record, restorableIds)}
                        >
                          {t("debloat.restoreThisRun")}
                        </Button>
                      ) : null}
                    </div>
                    <ul className="debloat-history-items">
                      {record.items.map((item) => {
                        const itemRestore =
                          restoreState?.items.get(item.tweak_id) ?? "none";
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
                                  tone={itemStatusTone[item.status] ?? "quiet"}
                                >
                                  {t(itemStatusKey(item.status))}
                                </Tag>
                                <Tag tone="quiet">{t(riskKey[item.risk])}</Tag>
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
    </section>
  );
}
