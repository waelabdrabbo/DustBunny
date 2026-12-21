import { useEffect, useMemo, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import {
  keepPreviousData,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import {
  compactPath,
  formatBytes,
  formatCount,
  formatRelative,
} from "@/lib/format";
import { cleanupCategoryKey } from "@/lib/cleanupLabels";
import { useFeedbackState } from "@/lib/feedback";
import { useRevealLabel } from "@/lib/useNativeLabels";
import type {
  CleanupCategory,
  CleanupJournalEntry,
  CleanupReceipts,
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
import DialogCloseButton from "@/components/DialogCloseButton";
import LoadingState from "@/components/LoadingState";
import SectionHeading from "@/components/SectionHeading";
import SegmentedControl from "@/components/SegmentedControl";
import TextButton from "@/components/TextButton";
import { useToggleSet } from "@/lib/useToggleSet";
import StatList from "@/components/StatList";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  locale: string;
  roots?: readonly string[];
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

const receiptCategoryKeys: Record<string, string> = {
  app_uninstall: "cleanup.historyCatAppUninstall",
  app_reset: "cleanup.historyCatAppReset",
  runtime_cleanup: "cleanup.receiptsCatRuntime",
  project_artifacts: "cleanup.receiptsCatProjectArtifacts",
  app_extensions: "cleanup.receiptsCatAppExtensions",
  app_binaries: "cleanup.receiptsCatAppBinaries",
  app_localizations: "cleanup.receiptsCatAppLocalizations",
  domain_cleaners: "cleanup.receiptsCatDomainCleaners",
  hygiene_rules: "cleanup.receiptsCatHygieneRules",
  reclaim_offload: "cleanup.receiptsCatReclaimOffload",
  reclaim_archive: "cleanup.receiptsCatReclaimArchive",
  other: "cleanup.receiptsCatOther",
};

function receiptCategoryLabel(
  category: string,
  t: ReturnType<typeof useTranslation>["t"],
): string {
  if (category in receiptCategoryKeys) return t(receiptCategoryKeys[category]!);
  if (category in cleanupCategoryKey) {
    return t(`cleanup.${cleanupCategoryKey[category as CleanupCategory]}`);
  }
  return t("cleanup.receiptsCatOther");
}

export default function CleanupHistory({
  open,
  onOpenChange,
  locale,
  roots,
}: Props) {
  const { t } = useTranslation();
  const feedback = useFeedbackState();
  const queryClient = useQueryClient();
  const revealLabel = useRevealLabel();
  const [limit, setLimit] = useState(25);
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState("all");
  const [view, setView] = useState<"sessions" | "impact">("sessions");
  const [expanded, toggle] = useToggleSet<string>();
  const scopeRoots = useMemo(
    () =>
      (roots ?? [])
        .map((root) => root.trim())
        .filter((root) => root.length > 0),
    [roots],
  );
  const scopeKey = scopeRoots.join("\n");

  useEffect(() => {
    setView("sessions");
    setQuery("");
    setFilter("all");
    setLimit(25);
  }, [scopeKey]);

  const activity = useQuery({
    queryKey: ["cleanupActivity", scopeKey],
    queryFn: () => api.cleanupActivity(scopeRoots),
    enabled: open,
  });

  const receipts = useQuery({
    queryKey: ["cleanupReceipts", scopeKey],
    queryFn: () => api.cleanupReceipts(scopeRoots),
    enabled: open,
  });

  const settings = useQuery({
    queryKey: ["settings"],
    queryFn: api.settingsGet,
    enabled: open,
  });

  const ignoredPaths = useMemo(
    () => new Set(settings.data?.protect_user_paths ?? []),
    [settings.data],
  );

  const journal = useQuery({
    queryKey: ["cleanupJournal", limit, scopeKey],
    queryFn: () => api.cleanupJournal(0, limit, scopeRoots),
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
      return api.cleanupJournalExport(destPath, format, scopeRoots);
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

  const ignoreRefill = useMutation({
    mutationFn: (path: string) => api.cleanupIgnoreAdd(path),
    onSuccess: (nextSettings, path) => {
      queryClient.setQueryData(["settings"], nextSettings);
      feedback.notifySection("cleanup-receipts-ignore", {
        tone: "success",
        title: t("cleanup.ignored"),
        message: path,
        action: {
          label: t("cleanup.undo"),
          onClick: () => {
            feedback.dismissSection("cleanup-receipts-ignore");
            void api
              .cleanupIgnoreRemove(path)
              .then((restored) =>
                queryClient.setQueryData(["settings"], restored),
              )
              .catch((err) =>
                feedback.notifySection("cleanup-receipts-ignore", {
                  tone: "error",
                  title: t("errors.generic"),
                  message: errorMessage(err),
                }),
              );
          },
        },
      });
    },
    onError: (err) =>
      feedback.notifySection("cleanup-receipts-ignore", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      }),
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

  const showViews =
    entries.length > 0 || (activity.data?.session_count ?? 0) > 0;
  const activeView = showViews ? view : "sessions";

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <DialogShell
        title={t("cleanup.historyTitle")}
        className="cleanup-dialog cleanup-history-dialog"
        feedback={feedback}
        headerActions={
          <div className="cleanup-history-actions">
            {entries.length > 0 ? (
              <>
                <TextButton
                  type="button"
                  disabled={exportJournal.isPending}
                  onClick={() => exportJournal.mutate("csv")}
                >
                  {t("cleanup.historyExportCsv")}
                </TextButton>
                <TextButton
                  type="button"
                  disabled={exportJournal.isPending}
                  onClick={() => exportJournal.mutate("json")}
                >
                  {t("cleanup.historyExportJson")}
                </TextButton>
              </>
            ) : null}
            <DialogCloseButton />
          </div>
        }
      >
        <div className="dialog-body cleanup-history-body">
          {scopeRoots.length > 0 || showViews ? (
            <div className="cleanup-history-top">
              {scopeRoots.length > 0 ? (
                <p className="cleanup-history-scope">
                  <span>{t("cleanup.historyScope")}</span>{" "}
                  <span className="cleanup-history-scope-path" dir="ltr">
                    {compactPath(scopeRoots.join(", "), 72)}
                  </span>
                </p>
              ) : null}
              {showViews ? (
                <SegmentedControl
                  label={t("cleanup.viewLabel")}
                  value={view}
                  options={[
                    { value: "sessions", label: t("cleanup.viewSessions") },
                    { value: "impact", label: t("cleanup.viewImpact") },
                  ]}
                  onChange={setView}
                />
              ) : null}
            </div>
          ) : null}

          {activeView === "sessions" ? (
            <>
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
                <Toolbar variant="inline" className="cleanup-history-toolbar">
                  <SearchField
                    value={query}
                    onChange={setQuery}
                    label={t("cleanup.historySearchLabel")}
                    placeholder={t("cleanup.historySearchPlaceholder")}
                    clearLabel={t("common.clear")}
                    containerClassName="cleanup-search"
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
                      ...(scopeRoots.length === 0
                        ? [
                            {
                              value: "mode:trash_empty",
                              label: t("cleanup.journalModeTrashEmpty"),
                            },
                          ]
                        : []),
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

              <div className="cleanup-history-scroll">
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
                    title={t(
                      scopeRoots.length > 0
                        ? "cleanup.historyScopeEmptyTitle"
                        : "cleanup.historyEmptyTitle",
                    )}
                    body={t(
                      scopeRoots.length > 0
                        ? "cleanup.historyScopeEmptyBody"
                        : "cleanup.historyEmptyBody",
                    )}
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
                              {catKey ? (
                                <Tag tone="quiet">{t(catKey)}</Tag>
                              ) : null}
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
                                {entry.items
                                  .slice(0, 50)
                                  .map((item, itemIndex) => (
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
            </>
          ) : (
            <CleanupImpact
              receipts={receipts.data}
              loading={receipts.isLoading}
              error={receipts.isError ? errorMessage(receipts.error) : null}
              locale={locale}
              ignoredPaths={ignoredPaths}
              ignoring={ignoreRefill.isPending}
              onIgnore={(path) => ignoreRefill.mutate(path)}
              onRetry={() => void receipts.refetch()}
              scoped={scopeRoots.length > 0}
            />
          )}
        </div>
        <SectionFeedback anchor="cleanup-history-export" />
        <SectionFeedback anchor="cleanup-receipts-ignore" />
      </DialogShell>
    </Dialog.Root>
  );
}
function CleanupImpact({
  receipts,
  loading,
  error,
  locale,
  ignoredPaths,
  ignoring,
  onIgnore,
  onRetry,
  scoped,
}: {
  receipts: CleanupReceipts | undefined;
  loading: boolean;
  error: string | null;
  locale: string;
  ignoredPaths: ReadonlySet<string>;
  ignoring: boolean;
  onIgnore: (path: string) => void;
  onRetry: () => void;
  scoped: boolean;
}) {
  const { t } = useTranslation();
  if (loading) {
    return (
      <div className="cleanup-history-scroll">
        <LoadingState rows={4} label={t("common.loading")} />
      </div>
    );
  }
  if (error || !receipts) {
    return (
      <div className="cleanup-history-scroll">
        <EmptyState
          illustration={<BrandIllustration kind="error" />}
          title={t("errors.generic")}
          body={error ?? ""}
          action={{
            label: t("common.retry"),
            primary: true,
            onClick: onRetry,
          }}
        />
      </div>
    );
  }
  if (receipts.entry_count === 0) {
    return (
      <div className="cleanup-history-scroll">
        <EmptyState
          illustration={<BrandIllustration kind="history" />}
          title={t(
            scoped
              ? "cleanup.historyScopeEmptyTitle"
              : "cleanup.historyEmptyTitle",
          )}
          body={t(
            scoped
              ? "cleanup.historyScopeEmptyBody"
              : "cleanup.historyEmptyBody",
          )}
        />
      </div>
    );
  }
  const maxCategory = Math.max(
    1,
    ...receipts.categories.map((row) => row.bytes),
  );
  return (
    <div className="cleanup-receipts">
      <StatList
        className="cleanup-receipts-totals"
        variant="band"
        items={[
          {
            label: t("cleanup.receiptsFreed"),
            value: formatBytes(receipts.confirmed_freed_bytes, locale),
          },
          {
            label: t("cleanup.historyTrashed"),
            value: formatBytes(receipts.trashed_bytes, locale),
          },
          {
            label: t("cleanup.receiptsRefilled"),
            value: formatBytes(receipts.refill_bytes, locale),
          },
        ]}
      />

      <div className="cleanup-receipts-scroll">
        {receipts.categories.length > 0 ? (
          <section
            className="cleanup-receipts-section"
            aria-labelledby="cleanup-receipts-categories"
          >
            <SectionHeading
              title={t("cleanup.receiptsByCategory")}
              id="cleanup-receipts-categories"
              level={3}
              count={formatCount(receipts.categories.length, locale)}
              compact
            />
            <ul className="cleanup-receipts-categories">
              {receipts.categories.slice(0, 8).map((row) => (
                <li key={row.category} className="cleanup-receipts-category">
                  <span className="cleanup-receipts-category-name">
                    {receiptCategoryLabel(row.category, t)}
                  </span>
                  <span
                    className="cleanup-receipts-category-track"
                    aria-hidden="true"
                  >
                    <span
                      className="cleanup-receipts-category-fill"
                      style={{
                        inlineSize: `${Math.max(
                          2,
                          (row.bytes / maxCategory) * 100,
                        )}%`,
                      }}
                    />
                  </span>
                  <span className="cleanup-receipts-category-meta">
                    {t("cleanup.receiptsCategoryMeta", {
                      size: formatBytes(row.bytes, locale),
                      count: formatCount(row.cleaned, locale),
                    })}
                  </span>
                </li>
              ))}
            </ul>
          </section>
        ) : null}

        <section
          className="cleanup-receipts-section"
          aria-labelledby="cleanup-receipts-refills"
        >
          <SectionHeading
            title={t("cleanup.receiptsCameBack")}
            id="cleanup-receipts-refills"
            level={3}
            count={
              receipts.refill_count > 0
                ? formatCount(receipts.refill_count, locale)
                : undefined
            }
            compact
          />
          {receipts.refills.length === 0 ? (
            <p className="field-hint">{t("cleanup.receiptsNoRefills")}</p>
          ) : (
            <ul className="cleanup-receipts-refills">
              {receipts.refills.map((candidate) => {
                const ignored = ignoredPaths.has(candidate.path);
                return (
                  <li key={candidate.path} className="cleanup-receipts-refill">
                    <div className="cleanup-receipts-refill-main">
                      <span className="cleanup-receipts-refill-path" dir="ltr">
                        {compactPath(candidate.path, 72)}
                      </span>
                      <span className="cleanup-receipts-refill-meta">
                        {t(
                          Math.max(1, Math.round(candidate.interval_days)) === 1
                            ? "cleanup.receiptsRefillMetaOne"
                            : "cleanup.receiptsRefillMeta",
                          {
                            count: formatCount(candidate.cleaned, locale),
                            size: formatBytes(candidate.repeat_bytes, locale),
                            days: formatCount(
                              Math.max(1, Math.round(candidate.interval_days)),
                              locale,
                            ),
                          },
                        )}
                      </span>
                    </div>
                    <div className="cleanup-receipts-refill-side">
                      {candidate.present_now ? (
                        <Tag tone="warning">{t("cleanup.receiptsBackNow")}</Tag>
                      ) : null}
                      {ignored ? (
                        <Tag tone="quiet">{t("cleanup.receiptsIgnored")}</Tag>
                      ) : (
                        <TextButton
                          type="button"
                          disabled={ignoring}
                          onClick={() => onIgnore(candidate.path)}
                        >
                          {t("cleanup.receiptsIgnore")}
                        </TextButton>
                      )}
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </section>

        <p className="field-hint">{t("cleanup.receiptsNote")}</p>
      </div>
    </div>
  );
}
