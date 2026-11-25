import { useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useQuery } from "@tanstack/react-query";
import { ClockCounterClockwiseIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { formatBytes, formatCount, formatRelative } from "@/lib/format";
import type { CleanupJournalEntry } from "@/lib/types";
import Button from "@/components/Button";
import DisclosureItem from "@/components/Disclosure";
import EmptyState from "@/components/EmptyState";
import Tag, { type TagTone } from "@/components/Tag";
import DialogShell from "@/components/DialogShell";
import DialogActions from "@/components/DialogActions";
import InlineLoading from "@/components/InlineLoading";
import { useToggleSet } from "@/lib/useToggleSet";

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
  const [limit, setLimit] = useState(25);
  const [expanded, toggle] = useToggleSet<number>();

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

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <DialogShell
        title={t("cleanup.historyTitle")}
        description={t("cleanup.historySubtitle")}
        className="cleanup-dialog cleanup-history-dialog"
      >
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
            <InlineLoading label={t("common.loading")} />
          ) : entries.length === 0 ? (
            <EmptyState
              icon={ClockCounterClockwiseIcon}
              title={t("cleanup.historyEmptyTitle")}
              body={t("cleanup.historyEmptyBody")}
            />
          ) : (
            <ul className="disclosure-list cleanup-history-list">
              {entries.map((entry, index) => (
                <DisclosureItem
                  key={`${entry.at}-${index}`}
                  open={expanded.has(index)}
                  onToggle={() => toggle(index)}
                  summary={
                    <>
                      <Tag tone={modeTone[entry.mode] ?? "quiet"}>
                        {t(modeLabelKey(entry.mode))}
                      </Tag>
                      <span className="disclosure-time">
                        {formatRelative(entry.at, locale)}
                      </span>
                      <span className="disclosure-meta">
                        {t("cleanup.historySessionCounts", {
                          removed: formatCount(entry.removed, locale),
                          size: formatBytes(entry.bytes, locale),
                        })}
                        {entry.failed > 0
                          ? ` · ${t("cleanup.historyFailed", { count: entry.failed })}`
                          : ""}
                      </span>
                    </>
                  }
                >
                  {entry.items.length > 0 ? (
                    <ul className="cleanup-history-items">
                      {entry.items.slice(0, 50).map((item, itemIndex) => (
                        <li key={`${item.path}-${itemIndex}`}>
                          <span className="cleanup-history-path" dir="ltr">
                            {item.path}
                          </span>
                          <span className="cleanup-history-bytes">
                            {formatBytes(item.allocated, locale)}
                          </span>
                        </li>
                      ))}
                    </ul>
                  ) : null}
                </DisclosureItem>
              ))}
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
        <DialogActions>
          <Button
            type="button"
            variant="ghost"
            onClick={() => onOpenChange(false)}
          >
            {t("common.close")}
          </Button>
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}
