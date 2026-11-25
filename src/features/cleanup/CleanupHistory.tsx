import { useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useQuery } from "@tanstack/react-query";
import {
  CaretDownIcon,
  CaretRightIcon,
  ClockCounterClockwiseIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { cn, formatBytes, formatCount, formatRelative } from "@/lib/format";
import { useReturnFocus } from "@/lib/useReturnFocus";
import type { CleanupJournalEntry } from "@/lib/types";
import Button from "@/components/Button";
import Collapse from "@/components/Collapse";
import DialogCloseButton from "@/components/DialogCloseButton";
import DialogHeader from "@/components/DialogHeader";
import EmptyState from "@/components/EmptyState";
import Spinner from "@/components/Spinner";
import Tag, { type TagTone } from "@/components/Tag";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  locale: string;
}

const modeTone: Record<string, TagTone> = {
  trash: "neutral",
  permanent: "danger",
  trash_empty: "warning",
  unknown: "quiet",
};

function modeLabelKey(mode: string): string {
  if (mode === "trash") return "cleanup.journalModeTrash";
  if (mode === "permanent") return "cleanup.journalModePermanent";
  if (mode === "trash_empty") return "cleanup.journalModeTrashEmpty";
  return "cleanup.journalModeUnknown";
}

export default function CleanupHistory({ open, onOpenChange, locale }: Props) {
  const { t } = useTranslation();
  const returnFocus = useReturnFocus();
  const [limit, setLimit] = useState(25);
  const [expanded, setExpanded] = useState<Set<number>>(new Set());

  const activity = useQuery({
    queryKey: ["cleanupActivity"],
    queryFn: api.cleanupActivity,
    enabled: open,
  });

  const journal = useQuery({
    queryKey: ["cleanupJournal", limit],
    queryFn: () => api.cleanupJournal(0, limit),
    enabled: open,
  });

  const entries: CleanupJournalEntry[] = journal.data?.entries ?? [];

  const toggle = (index: number) => {
    setExpanded((current) => {
      const next = new Set(current);
      if (next.has(index)) next.delete(index);
      else next.add(index);
      return next;
    });
  };

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content cleanup-dialog cleanup-history-dialog"
          {...returnFocus}
        >
          <DialogHeader
            title={t("cleanup.historyTitle")}
            description={t("cleanup.historySubtitle")}
            actions={<DialogCloseButton />}
          />
          <div className="dialog-body">
            {activity.data && activity.data.session_count > 0 ? (
              <div className="cleanup-history-totals">
                <div>
                  <span className="micro-label">
                    {t("cleanup.historyTrashed")}
                  </span>
                  <strong>
                    {formatBytes(activity.data.trashed_bytes, locale)}
                  </strong>
                </div>
                <div>
                  <span className="micro-label">
                    {t("cleanup.historyReclaimed")}
                  </span>
                  <strong>
                    {formatBytes(activity.data.deleted_bytes, locale)}
                  </strong>
                </div>
                <div>
                  <span className="micro-label">
                    {t("cleanup.historySessions")}
                  </span>
                  <strong>
                    {formatCount(activity.data.session_count, locale)}
                  </strong>
                </div>
              </div>
            ) : null}

            {journal.isLoading ? (
              <div className="cleanup-loading">
                <Spinner size={16} />
                {t("common.loading")}
              </div>
            ) : entries.length === 0 ? (
              <EmptyState
                icon={ClockCounterClockwiseIcon}
                title={t("cleanup.historyEmptyTitle")}
                body={t("cleanup.historyEmptyBody")}
              />
            ) : (
              <ul className="cleanup-history-list">
                {entries.map((entry, index) => {
                  const isOpen = expanded.has(index);
                  const hasItems = entry.items.length > 0;
                  return (
                    <li
                      key={`${entry.at}-${index}`}
                      className={cn(
                        "cleanup-history-entry",
                        isOpen && "is-open",
                      )}
                    >
                      <button
                        type="button"
                        className="cleanup-history-row"
                        aria-expanded={hasItems ? isOpen : undefined}
                        disabled={!hasItems}
                        onClick={() => hasItems && toggle(index)}
                      >
                        <span
                          className="cleanup-history-chevron"
                          aria-hidden="true"
                        >
                          {hasItems ? (
                            isOpen ? (
                              <CaretDownIcon size={14} />
                            ) : (
                              <CaretRightIcon size={14} />
                            )
                          ) : null}
                        </span>
                        <Tag tone={modeTone[entry.mode] ?? "quiet"}>
                          {t(modeLabelKey(entry.mode))}
                        </Tag>
                        <span className="cleanup-history-time">
                          {formatRelative(entry.at, locale)}
                        </span>
                        <span className="cleanup-history-meta">
                          {t("cleanup.historySessionCounts", {
                            removed: formatCount(entry.removed, locale),
                            size: formatBytes(entry.bytes, locale),
                          })}
                          {entry.failed > 0
                            ? ` · ${t("cleanup.historyFailed", { count: entry.failed })}`
                            : ""}
                        </span>
                      </button>
                      {hasItems ? (
                        <Collapse open={isOpen}>
                          <ul className="cleanup-history-items">
                            {entry.items.slice(0, 50).map((item, itemIndex) => (
                              <li key={`${item.path}-${itemIndex}`}>
                                <span
                                  className="cleanup-history-path"
                                  dir="ltr"
                                >
                                  {item.path}
                                </span>
                                <span className="cleanup-history-bytes">
                                  {formatBytes(item.allocated, locale)}
                                </span>
                              </li>
                            ))}
                          </ul>
                        </Collapse>
                      ) : null}
                    </li>
                  );
                })}
              </ul>
            )}

            {journal.data?.has_more ? (
              <div className="cleanup-history-more">
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={() => setLimit((current) => current + 25)}
                >
                  {t("cleanup.historyLoadMore")}
                </Button>
              </div>
            ) : null}
          </div>
          <div className="dialog-actions">
            <Button
              type="button"
              variant="ghost"
              onClick={() => onOpenChange(false)}
            >
              {t("common.close")}
            </Button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
