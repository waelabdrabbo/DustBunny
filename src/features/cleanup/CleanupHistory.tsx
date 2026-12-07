import { useMemo, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { keepPreviousData, useMutation, useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { formatBytes, formatCount, formatRelative } from "@/lib/format";
import { cleanupCategoryKey } from "@/lib/cleanupLabels";
import { useFeedbackState } from "@/lib/feedback";
import { useRevealLabel } from "@/lib/useNativeLabels";
import type {
  CleanupCategory,
  CleanupJournalEntry,
  ExportFormat,
} from "@/lib/types";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import DisclosureItem from "@/components/Disclosure";
import EmptyState from "@/components/EmptyState";
import SearchField from "@/components/SearchField";
import SectionFeedback from "@/components/SectionFeedback";
import Select from "@/components/Select";
import Tag, { type TagTone } from "@/components/Tag";
import Toolbar from "@/components/Toolbar";
import DialogShell from "@/components/DialogShell";
import DialogActions from "@/components/DialogActions";
import LoadingState from "@/components/LoadingState";
import { useToggleSet } from "@/lib/useToggleSet";
import StatList from "@/components/StatList";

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

function entryCategoryKey(category: string | null | undefined): string | null {
  if (!category) return null;
  if (category === "app_uninstall") return "cleanup.historyCatAppUninstall";
  if (category === "app_reset") return "cleanup.historyCatAppReset";
  if (category in cleanupCategoryKey) {
    return `cleanup.${cleanupCategoryKey[category as CleanupCategory]}`;
  }
  return null;
}

export default function CleanupHistory({ open, onOpenChange, locale }: Props) {
  const { t } = useTranslation();
  const feedback = useFeedbackState();
  const revealLabel = useRevealLabel();
  const [limit, setLimit] = useState(25);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState("all");
  const [expanded, toggle] = useToggleSet<string>();

  const activity = useQuery({
    queryKey: ["cleanupActivity"],
    queryFn: api.cleanupActivity,
    enabled: open,
  });

  const journal = useQuery({
    queryKey: ["cleanupJournal", limit],
    queryFn: () => api.cleanupJournal(0, limit),
    enabled: open,
    placeholderData: keepPreviousData,
  });

  const exportJournal = useMutation({
    mutationFn: async (format: ExportFormat) => {
      const ext = format === "json" ? "json" : "csv";
      const destPath = await api.pickSaveFile(
        t("cleanup.historyTitle"),
        `dustbunny-cleanup-history.${ext}`,
        ext,
      );
      if (!destPath) return null;
      return api.cleanupJournalExport(destPath, format);
    },
    onSuccess: (stats) => {
      if (!stats) return;
      feedback.notifySection("cleanup-history-export", {
        tone: "success",
        title: t("export.successTitle"),
        message: t("export.successBody", {
          rows: formatCount(stats.rows, locale),
          size: formatBytes(stats.bytes_written, locale),
        }),
        action: {
          label: revealLabel,
          onClick: () => void api.revealPath(stats.path).catch(() => {}),
        },
      });
    },
    onError: (err) => {
      feedback.notifySection("cleanup-history-export", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      });
    },
  });

  const entries: CleanupJournalEntry[] = useMemo(
    () => journal.data?.entries ?? [],
    [journal.data],
  );
  const trimmedQuery = query.trim().toLowerCase();
  const filtered = useMemo(() => {
    return entries.filter((entry) => {
      if (filter !== "all") {
        if (filter.startsWith("mode:")) {
          if (entry.mode !== filter.slice(5)) return false;
        } else if (filter.startsWith("cat:")) {
          const wanted = filter.slice(4);
          const matchesEntry = entry.category === wanted;
          const matchesItem = entry.items.some(
            (item) => item.category === wanted,
          );
          if (!matchesEntry && !matchesItem) return false;
        }
      }
      if (!trimmedQuery) return true;
      if (entry.mode.toLowerCase().includes(trimmedQuery)) return true;
      if (entry.category?.toLowerCase().includes(trimmedQuery)) return true;
      return entry.items.some((item) =>
        item.path.toLowerCase().includes(trimmedQuery),
      );
    });
  }, [entries, filter, trimmedQuery]);

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <DialogShell
        title={t("cleanup.historyTitle")}
        className="cleanup-dialog cleanup-history-dialog"
        feedback={feedback}
      >
        <div className="dialog-body">
          {activity.data && activity.data.session_count > 0 ? (
            <StatList
              className="cleanup-history-totals"
              variant="band"
              items={[
                {
                  label: t("cleanup.historyTrashed"),
                  value: formatBytes(activity.data.trashed_bytes, locale),
                },
                {
                  label: t("cleanup.historyReclaimed"),
                  value: formatBytes(activity.data.deleted_bytes, locale),
                },
                {
                  label: t("cleanup.historySessions"),
                  value: formatCount(activity.data.session_count, locale),
                },
              ]}
            />
          ) : null}

          {entries.length > 0 ? (
            <Toolbar variant="inline">
              <SearchField
                value={query}
                onChange={setQuery}
                label={t("cleanup.historySearchLabel")}
                placeholder={t("cleanup.historySearchPlaceholder")}
                clearLabel={t("common.clear")}
              />
              <Select
                className="compact"
                value={filter}
                onValueChange={setFilter}
                aria-label={t("cleanup.historyFilterLabel")}
                options={[
                  { value: "all", label: t("cleanup.historyFilterAll") },
                  {
                    value: "mode:trash",
                    label: t("cleanup.journalModeTrash"),
                  },
                  {
                    value: "mode:permanent",
                    label: t("cleanup.journalModePermanent"),
                  },
                  {
                    value: "mode:trash_empty",
                    label: t("cleanup.journalModeTrashEmpty"),
                  },
                  {
                    value: "cat:app_uninstall",
                    label: t("cleanup.historyCatAppUninstall"),
                  },
                  {
                    value: "cat:app_reset",
                    label: t("cleanup.historyCatAppReset"),
                  },
                  {
                    value: "cat:manual",
                    label: t("cleanup.catManual"),
                  },
                ]}
              />
            </Toolbar>
          ) : null}

          {journal.isLoading ? (
            <LoadingState rows={5} label={t("common.loading")} />
          ) : journal.isError ? (
            <EmptyState
              illustration={<BrandIllustration kind="error" />}
              title={t("errors.generic")}
              body={errorMessage(journal.error)}
              action={{
                label: t("common.retry"),
                primary: true,
                onClick: () => void journal.refetch(),
              }}
            />
          ) : entries.length === 0 ? (
            <EmptyState
              illustration={<BrandIllustration kind="history" />}
              title={t("cleanup.historyEmptyTitle")}
              body={t("cleanup.historyEmptyBody")}
            />
          ) : filtered.length === 0 ? (
            <EmptyState
              illustration={<BrandIllustration kind="search-empty" />}
              title={t("cleanup.historyNoMatches")}
            />
          ) : (
            <ul className="disclosure-list cleanup-history-list">
              {filtered.map((entry, index) => {
                const catKey = entryCategoryKey(entry.category);
                const rowKey = `${entry.at}-${entry.mode}-${entry.removed}-${entry.bytes}-${index}`;
                return (
                  <DisclosureItem
                    key={rowKey}
                    open={expanded.has(rowKey)}
                    onToggle={() => toggle(rowKey)}
                    summary={
                      <>
                        <Tag tone={modeTone[entry.mode] ?? "quiet"}>
                          {t(modeLabelKey(entry.mode))}
                        </Tag>
                        {catKey ? <Tag tone="quiet">{t(catKey)}</Tag> : null}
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
                      <>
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
                        {entry.items.length > 50 ? (
                          <p className="field-hint cleanup-history-more">
                            {t("reclaim.moreItems", {
                              count: entry.items.length - 50,
                              formatted: formatCount(
                                entry.items.length - 50,
                                locale,
                              ),
                            })}
                          </p>
                        ) : null}
                      </>
                    ) : null}
                  </DisclosureItem>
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
        <SectionFeedback anchor="cleanup-history-export" />
        <DialogActions>
          {entries.length > 0 ? (
            <>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={exportJournal.isPending}
                onClick={() => exportJournal.mutate("csv")}
              >
                {t("cleanup.historyExportCsv")}
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={exportJournal.isPending}
                onClick={() => exportJournal.mutate("json")}
              >
                {t("cleanup.historyExportJson")}
              </Button>
            </>
          ) : null}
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
