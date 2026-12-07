import { Fragment, useCallback, useMemo, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowCounterClockwiseIcon,
  ArrowsClockwiseIcon,
  CalendarBlankIcon,
  ChatCircleDotsIcon,
  DeviceMobileIcon,
  EyeIcon,
  FileIcon,
  FolderIcon,
  FolderOpenIcon,
  GlobeIcon,
  HardDrivesIcon,
  PlayIcon,
  PowerIcon,
  ShieldWarningIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api, isTauri } from "@/lib/api";
import { confirmDestructive } from "@/lib/confirm";
import { errorMessage } from "@/lib/errors";
import { useFeedback } from "@/lib/feedback";
import { useRowFeedback } from "@/lib/useRowFeedback";
import {
  cn,
  compactPath,
  formatBytes,
  formatCount,
  formatRelative,
  pluralize,
} from "@/lib/format";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { domainCleanersQuery } from "./domainCleanersQuery";
import type {
  DeleteMode,
  DomainCleanerItem,
  DomainKind,
  HygieneRule,
  HygieneRulePreview,
  InstalledAppRecord,
  RuleAction,
  ScheduledScanConfig,
  Settings,
} from "@/lib/types";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import Checkbox from "@/components/Checkbox";
import CleanupResultDialog, {
  type CleanupResultSummary,
} from "@/components/CleanupResultDialog";
import Collapse from "@/components/Collapse";
import DeleteReviewDialog, {
  type DeleteReviewGroup,
  type DeleteReviewItem,
} from "@/components/DeleteReviewDialog";
import { DisclosureChevron } from "@/components/Disclosure";
import EmptyState from "@/components/EmptyState";
import FormField from "@/components/FormField";
import IconButton from "@/components/IconButton";
import LoadingState from "@/components/LoadingState";
import Notice from "@/components/Notice";
import RowFeedback from "@/components/RowFeedback";
import RowMark from "@/components/RowMark";
import SectionFeedback from "@/components/SectionFeedback";
import SectionHeading from "@/components/SectionHeading";
import SegmentedControl from "@/components/SegmentedControl";
import Select from "@/components/Select";
import SelectionBar, {
  SelectionSummary,
  SelectionSummaryMark,
} from "@/components/SelectionBar";
import SizeFigure from "@/components/SizeFigure";
import Spinner from "@/components/Spinner";
import Tag from "@/components/Tag";
import TextField from "@/components/TextField";
import Toolbar, { ToolbarSkeleton } from "@/components/Toolbar";
import Tooltip from "@/components/Tooltip";
import AppIcon from "@/features/apps/AppIcon";

type DomainFilter = "all" | DomainKind;

const DEFAULT_SCHEDULE: ScheduledScanConfig = {
  enabled: false,
  interval_hours: 168,
  roots: [],
  last_run_at: null,
};

function domainIcon(kind: DomainKind) {
  switch (kind) {
    case "browser":
      return GlobeIcon;
    case "messaging":
      return ChatCircleDotsIcon;
    case "ios_backup":
      return DeviceMobileIcon;
    case "system_wide":
      return ShieldWarningIcon;
  }
}

function normalizedAppName(value: string): string {
  return value.toLowerCase().replace(/[^a-z0-9]/g, "");
}

/** The installed app behind a browser, matched by display name. */
function findInstalledApp(
  apps: InstalledAppRecord[],
  name: string,
): InstalledAppRecord | undefined {
  const wanted = normalizedAppName(name);
  if (!wanted) return undefined;
  const same = apps.filter((app) => normalizedAppName(app.name) === wanted);
  return (
    same[0] ??
    apps.find((app) => normalizedAppName(app.name).startsWith(wanted))
  );
}

export function DomainCleanersView() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const rows = useRowFeedback<string>();
  const feedback = useFeedback();
  const queryClient = useQueryClient();
  const revealLabel = useRevealLabel();
  const [filter, setFilter] = useState<DomainFilter>("all");
  const [includeSystemWide, setIncludeSystemWide] = useState(false);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  const [reviewOpen, setReviewOpen] = useState(false);
  const [resultSummary, setResultSummary] =
    useState<CleanupResultSummary | null>(null);
  const [resultOpen, setResultOpen] = useState(false);

  const scan = useQuery(domainCleanersQuery(includeSystemWide));
  const sizing = Boolean(scan.data?.sizes_pending);
  const refreshing = useMutation({
    mutationFn: () => api.domainCleanersScan(includeSystemWide, true),
    onSuccess: (next) => {
      queryClient.setQueryData(["domainCleaners", includeSystemWide], next);
      feedback.notifySection("domain-cleaners", {
        tone: "success",
        message: t("cleanup.domainRefreshed"),
      });
    },
  });

  // Browser groups carry the app's identity and quit control, so the installed
  // apps list backs the icons and the running-app lookup.
  const appsQuery = useQuery({
    queryKey: ["apps"],
    queryFn: () => api.appsList(false),
    enabled: isTauri(),
    staleTime: 60_000,
    retry: false,
  });

  const visibleItems = useMemo(() => {
    const items = scan.data?.items ?? [];
    if (filter === "all") return items;
    return items.filter((item) => item.domain === filter);
  }, [scan.data?.items, filter]);

  const grouped = useMemo(() => {
    const map = new Map<string, DomainCleanerItem[]>();
    for (const item of visibleItems) {
      const list = map.get(item.group) ?? [];
      list.push(item);
      map.set(item.group, list);
    }
    return Array.from(map.entries());
  }, [visibleItems]);

  const selectedItems = useMemo(() => {
    const items = scan.data?.items ?? [];
    return items.filter(
      (item) => selected.has(item.id) && !item.blocked_by_running_app,
    );
  }, [scan.data?.items, selected]);

  const selectedBytes = useMemo(
    () => selectedItems.reduce((sum, item) => sum + item.bytes, 0),
    [selectedItems],
  );

  const selectedGroups = useMemo(() => {
    const seen = new Map<string, DomainCleanerItem>();
    for (const item of selectedItems) {
      if (!seen.has(item.group)) seen.set(item.group, item);
    }
    return Array.from(seen.entries());
  }, [selectedItems]);

  const toggleItem = useCallback((id: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  const toggleGroupSelection = useCallback(
    (groupItems: DomainCleanerItem[]) => {
      const selectable = groupItems.filter(
        (item) => !item.blocked_by_running_app,
      );
      if (selectable.length === 0) return;
      const safe = selectable.filter((item) => item.safety === "safe");
      const nonRisky = selectable.filter((item) => item.safety !== "risky");
      const targets =
        safe.length > 0 ? safe : nonRisky.length > 0 ? nonRisky : selectable;
      setSelected((prev) => {
        const next = new Set(prev);
        const anySelected = selectable.some((item) => next.has(item.id));
        if (anySelected) {
          for (const item of selectable) next.delete(item.id);
        } else {
          for (const item of targets) next.add(item.id);
        }
        return next;
      });
    },
    [],
  );

  const toggleExpanded = useCallback((groupName: string) => {
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(groupName)) next.delete(groupName);
      else next.add(groupName);
      return next;
    });
  }, []);

  const selectAllSafe = useCallback(() => {
    setSelected((prev) => {
      const next = new Set(prev);
      for (const item of visibleItems) {
        if (item.safety === "safe" && !item.blocked_by_running_app) {
          next.add(item.id);
        }
      }
      return next;
    });
  }, [visibleItems]);

  const clearSelection = useCallback(() => setSelected(new Set()), []);

  const allDomainItems = scan.data?.items ?? [];
  const totalDomainBytes = useMemo(
    () => (scan.data?.items ?? []).reduce((sum, item) => sum + item.bytes, 0),
    [scan.data?.items],
  );

  const reviewItems = useMemo<DeleteReviewItem[]>(
    () =>
      selectedItems.map((item) => ({
        key: item.id,
        path: item.path,
        display: `${item.group} — ${item.label}`,
        safety: item.safety,
        tag:
          item.action === "sqlite_vacuum" ? (
            <Tag tone="quiet">SQLite VACUUM</Tag>
          ) : item.requires_elevation ? (
            <Tag tone="warning">{t("cleanup.adminRequired")}</Tag>
          ) : undefined,
        size: formatBytes(item.bytes, locale),
      })),
    [locale, selectedItems, t],
  );

  const reviewGroups = useMemo<DeleteReviewGroup[]>(() => {
    const map = new Map<string, DomainCleanerItem[]>();
    for (const item of selectedItems) {
      const list = map.get(item.group) ?? [];
      list.push(item);
      map.set(item.group, list);
    }
    return [...map.entries()].map(([groupName, groupItems]) => {
      const bytes = groupItems.reduce((sum, item) => sum + item.bytes, 0);
      return {
        key: groupName,
        title: groupName,
        visual: (
          <span className="review-group-mark" aria-hidden="true">
            <FolderIcon size={16} />
          </span>
        ),
        size: formatBytes(bytes, locale),
        items: groupItems.map((item) => ({
          key: item.id,
          path: item.path,
          display: item.label,
          safety: item.safety,
          tag:
            item.action === "sqlite_vacuum" ? (
              <Tag tone="quiet">SQLite VACUUM</Tag>
            ) : item.requires_elevation ? (
              <Tag tone="warning">{t("cleanup.adminRequired")}</Tag>
            ) : undefined,
          size: formatBytes(item.bytes, locale),
        })),
      };
    });
  }, [locale, selectedItems, t]);

  const reviewWarnings = useMemo(() => {
    const warnings: string[] = [];
    if (selectedItems.some((item) => item.requires_elevation)) {
      warnings.push(
        t("cleanup.domainConfirmElevatedBody", {
          count: formatCount(selectedItems.length, locale),
          size: formatBytes(selectedBytes, locale),
        }),
      );
    }
    return warnings;
  }, [locale, selectedBytes, selectedItems, t]);

  const execute = useMutation({
    mutationFn: ({ mode }: { mode: DeleteMode }) =>
      api.domainCleanersExecute(
        selectedItems.map((item) => ({
          path_b64: item.path_b64,
          action: item.action,
          domain: item.domain,
          browser_name: item.metadata?.browser_name ?? null,
        })),
        mode === "permanent",
        true,
      ),
    onSuccess: (res, { mode }) => {
      setReviewOpen(false);
      setSelected(new Set());
      setResultSummary({
        title: t("cleanup.domainCleanDoneTitle"),
        removed: res.cleaned,
        failed: res.failed,
        bytes: res.bytes_reclaimed,
        beforeBytes: totalDomainBytes,
        mode,
        errors: res.errors,
      });
      setResultOpen(true);
      void queryClient.invalidateQueries({ queryKey: ["domainCleaners"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
    },
    onError: () => {},
  });

  const quitApp = useMutation({
    mutationFn: (app: InstalledAppRecord) => api.appsQuit(app.id),
    onSuccess: (updated, app) => {
      queryClient.setQueryData<InstalledAppRecord[]>(["apps"], (current) =>
        current?.map((entry) => (entry.id === updated.id ? updated : entry)),
      );
      if (updated.running) {
        rows.report(app.id, {
          tone: "error",
          title: t("apps.quit"),
          message: t("apps.quitStillRunning", { name: app.name }),
        });
        return;
      }
      rows.clear(app.id);
      void queryClient.invalidateQueries({ queryKey: ["domainCleaners"] });
    },
    onError: (err, app) => {
      rows.report(app.id, {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      });
    },
  });

  const openReview = () => {
    if (selectedItems.length === 0 || execute.isPending) return;
    execute.reset();
    setReviewOpen(true);
  };

  return (
    <div className="pro-cleanup-view is-fill">
      <section
        className="pro-cleanup-panel"
        aria-label={t("cleanup.tabDomains")}
        aria-busy={scan.isLoading || undefined}
      >
        {scan.isLoading ? (
          <ToolbarSkeleton
            className="pro-cleanup-panel-head pro-cleanup-skeleton-head"
            start={[{ width: 415, height: 32 }]}
            end={[
              { width: 199, height: 17 },
              { width: 121, height: 28 },
              { width: 28, height: 28, round: true },
            ]}
          />
        ) : (
          <Toolbar className="pro-cleanup-panel-head">
            <SegmentedControl
              label={t("cleanup.domainFilterLabel")}
              value={filter}
              onChange={setFilter}
              options={[
                { value: "all", label: t("cleanup.filterAll") },
                { value: "browser", label: t("cleanup.domainBrowsers") },
                { value: "messaging", label: t("cleanup.domainMessaging") },
                { value: "ios_backup", label: t("cleanup.domainIosBackups") },
                { value: "system_wide", label: t("cleanup.domainSystemWide") },
              ]}
            />
            <div className="pro-cleanup-toolbar-end">
              <label className="pro-cleanup-toggle">
                <Checkbox
                  checked={includeSystemWide}
                  onChange={(e) => {
                    setIncludeSystemWide(e.target.checked);
                    if (e.target.checked && filter !== "all") {
                      setFilter("system_wide");
                    }
                  }}
                  aria-label={t("cleanup.includeSystemWide")}
                />
                <span>{t("cleanup.includeSystemWide")}</span>
              </label>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={selectAllSafe}
                disabled={visibleItems.length === 0}
              >
                {t("cleanup.selectSafe")}
              </Button>
              {sizing ? (
                <span className="pro-cleanup-measuring" role="status">
                  <Spinner size={12} />
                  <span>{t("cleanup.domainMeasuring")}</span>
                </span>
              ) : null}
              <IconButton
                type="button"
                size="sm"
                label={t("common.refresh")}
                disabled={scan.isFetching || refreshing.isPending || sizing}
                onClick={() => refreshing.mutate()}
              >
                {scan.isFetching || refreshing.isPending ? (
                  <Spinner size={12} />
                ) : (
                  <ArrowsClockwiseIcon />
                )}
              </IconButton>
            </div>
          </Toolbar>
        )}

        <SectionFeedback
          anchor="domain-cleaners"
          className="cleanup-scan-note"
        />

        <div className="pro-cleanup-scroll">
          {scan.isLoading ? (
            <LoadingState
              className="pro-cleanup-skeleton"
              rows={6}
              label={t("cleanup.domainScanning")}
            />
          ) : scan.isError ? (
            <EmptyState
              size="large"
              illustration={<BrandIllustration kind="error" />}
              title={t("errors.generic")}
              body={errorMessage(scan.error)}
              action={{
                label: t("common.retry"),
                primary: true,
                onClick: () => void scan.refetch(),
              }}
            />
          ) : grouped.length === 0 ? (
            filter === "system_wide" && !includeSystemWide ? (
              <EmptyState
                size="large"
                illustration={<BrandIllustration kind="rules" />}
                title={t("cleanup.domainSystemWideDisabledTitle")}
                body={t("cleanup.domainSystemWideDisabledBody")}
                action={{
                  label: t("cleanup.includeSystemWide"),
                  primary: true,
                  onClick: () => setIncludeSystemWide(true),
                }}
              />
            ) : filter !== "all" && (scan.data?.items.length ?? 0) > 0 ? (
              <EmptyState
                size="large"
                illustration={<BrandIllustration kind="search-empty" />}
                title={t("cleanup.domainFilterEmptyTitle")}
                action={{
                  label: t("cleanup.domainFilterShowAll"),
                  onClick: () => setFilter("all"),
                }}
              />
            ) : (
              <EmptyState
                size="large"
                illustration={<BrandIllustration kind="clean" />}
                title={t("cleanup.domainEmptyTitle")}
                body={t("cleanup.domainEmptyBody")}
              />
            )
          ) : (
            <div className="pro-cleanup-panel-groups">
              {grouped.map(([groupName, groupItems]) => {
                const firstItem = groupItems[0];
                if (!firstItem) return null;
                const GroupIcon = domainIcon(firstItem.domain);
                const groupTotal = groupItems.reduce((s, i) => s + i.bytes, 0);
                const groupSizeUnknown =
                  groupTotal === 0 &&
                  groupItems.some((item) => item.sizes_pending);
                const safeBytes = groupItems
                  .filter((i) => i.safety === "safe")
                  .reduce((s, i) => s + i.bytes, 0);
                const selectable = groupItems.filter(
                  (item) => !item.blocked_by_running_app,
                );
                const safeSelectable = selectable.filter(
                  (item) => item.safety === "safe",
                );
                const nonRiskySelectable = selectable.filter(
                  (item) => item.safety !== "risky",
                );
                const checkTargets =
                  safeSelectable.length > 0
                    ? safeSelectable
                    : nonRiskySelectable.length > 0
                      ? nonRiskySelectable
                      : selectable;
                const checkedCount = selectable.filter((item) =>
                  selected.has(item.id),
                ).length;
                const allTargetsChecked =
                  checkTargets.length > 0 &&
                  checkTargets.every((item) => selected.has(item.id));
                const open = expanded.has(groupName);
                const controlsId = `domain-group-${groupName.replace(/[^a-zA-Z0-9_-]/g, "_")}`;
                const browserName =
                  firstItem.domain === "browser"
                    ? (firstItem.metadata?.browser_name ?? null)
                    : null;
                const browserApp = browserName
                  ? findInstalledApp(appsQuery.data ?? [], browserName)
                  : undefined;
                const browserRunning = groupItems.some(
                  (item) => item.blocked_by_running_app,
                );
                const quitting =
                  quitApp.isPending && quitApp.variables?.id === browserApp?.id;
                return (
                  <section
                    key={groupName}
                    className={cn("pro-cleanup-group", open && "is-open")}
                  >
                    <div
                      className="pro-cleanup-group-head"
                      onClick={(event) => {
                        if (
                          (event.target as Element).closest(
                            "button, input, label, a",
                          )
                        ) {
                          return;
                        }
                        toggleExpanded(groupName);
                      }}
                    >
                      <label className="pro-cleanup-group-check">
                        <Checkbox
                          checked={checkedCount > 0 && allTargetsChecked}
                          indeterminate={checkedCount > 0 && !allTargetsChecked}
                          disabled={selectable.length === 0}
                          onChange={() => toggleGroupSelection(groupItems)}
                          aria-label={groupName}
                        />
                      </label>
                      <button
                        type="button"
                        className="pro-cleanup-group-main"
                        aria-expanded={open}
                        aria-controls={controlsId}
                        onClick={() => toggleExpanded(groupName)}
                      >
                        {browserName ? (
                          <AppIcon
                            appId={browserApp?.id ?? null}
                            size="md"
                            fallback={<GroupIcon size={16} />}
                          />
                        ) : (
                          <span
                            className="pro-cleanup-group-mark"
                            aria-hidden="true"
                          >
                            <GroupIcon size={16} />
                          </span>
                        )}
                        <span className="pro-cleanup-group-copy">
                          <span className="pro-cleanup-group-title">
                            <strong>{groupName}</strong>
                            {browserRunning && browserName ? (
                              <Tooltip
                                hint={t("cleanup.browserRunningHint", {
                                  app: browserName,
                                })}
                              >
                                <Tag tone="warning">
                                  {t("cleanup.browserRunning")}
                                </Tag>
                              </Tooltip>
                            ) : null}
                            {checkedCount > 0 ? (
                              <span className="pro-cleanup-group-selected">
                                {t("runtimes.groupSelected", {
                                  count: checkedCount,
                                  formatted: formatCount(checkedCount, locale),
                                })}
                              </span>
                            ) : null}
                          </span>
                          <span className="pro-cleanup-group-subtitle">
                            <span>
                              {t("runtimes.groupItems", {
                                count: groupItems.length,
                                formatted: formatCount(
                                  groupItems.length,
                                  locale,
                                ),
                              })}
                            </span>
                            {safeBytes > 0 ? (
                              <>
                                <span
                                  className="pro-cleanup-group-dot"
                                  aria-hidden="true"
                                >
                                  ·
                                </span>
                                <span>
                                  {t("cleanup.domainGroupSafe", {
                                    size: formatBytes(safeBytes, locale),
                                  })}
                                </span>
                              </>
                            ) : null}
                          </span>
                        </span>
                      </button>
                      <div className="pro-cleanup-group-actions">
                        {browserRunning && browserApp ? (
                          <span
                            className={cn(
                              "pro-cleanup-group-quit",
                              quitting && "is-busy",
                            )}
                          >
                            <IconButton
                              size="sm"
                              disabled={quitApp.isPending}
                              onClick={() => quitApp.mutate(browserApp)}
                              label={t("cleanup.browserQuit", {
                                app: browserName,
                              })}
                            >
                              {quitting ? <Spinner size={12} /> : <PowerIcon />}
                            </IconButton>
                          </span>
                        ) : null}
                        <SizeFigure
                          className="pro-cleanup-group-size"
                          value={
                            groupSizeUnknown
                              ? "—"
                              : formatBytes(groupTotal, locale)
                          }
                          size="sm"
                        />
                        <DisclosureChevron
                          className="pro-cleanup-group-chevron"
                          open={open}
                        />
                      </div>
                    </div>
                    {browserApp ? (
                      <RowFeedback
                        feedback={rows.items.get(browserApp.id) ?? null}
                        onDismiss={() => rows.clear(browserApp.id)}
                      />
                    ) : null}
                    <Collapse open={open}>
                      <ul className="pro-cleanup-items" id={controlsId}>
                        {groupItems.map((item) => {
                          const checked = selected.has(item.id);
                          const blocked = Boolean(item.blocked_by_running_app);
                          return (
                            <li
                              key={item.id}
                              className={cn(
                                "pro-cleanup-row",
                                checked && "is-selected",
                                blocked && "is-blocked",
                              )}
                              onClick={(event) => {
                                if (blocked) return;
                                if (
                                  (event.target as Element).closest(
                                    "button, input, label, a",
                                  )
                                ) {
                                  return;
                                }
                                toggleItem(item.id);
                              }}
                            >
                              <label className="cleanup-check">
                                <Checkbox
                                  checked={checked}
                                  disabled={blocked}
                                  onChange={() => toggleItem(item.id)}
                                  aria-label={item.label}
                                />
                              </label>
                              <div className="pro-cleanup-row-copy">
                                <div className="pro-cleanup-row-title">
                                  <span>{item.label}</span>
                                  <Tag
                                    tone={
                                      item.safety === "safe"
                                        ? "live"
                                        : item.safety === "risky"
                                          ? "warning"
                                          : "neutral"
                                    }
                                  >
                                    {item.safety === "safe"
                                      ? t("cleanup.safe")
                                      : item.safety === "risky"
                                        ? t("cleanup.risky")
                                        : t("cleanup.reviewLabel")}
                                  </Tag>
                                  {item.action === "sqlite_vacuum" ? (
                                    <Tag tone="quiet">SQLite VACUUM</Tag>
                                  ) : null}
                                  {item.requires_elevation ? (
                                    <Tag tone="warning">
                                      {t("cleanup.adminRequired")}
                                    </Tag>
                                  ) : null}
                                </div>
                                <Tooltip value={item.path}>
                                  <p className="pro-cleanup-row-detail">
                                    {item.detail}
                                  </p>
                                </Tooltip>
                              </div>
                              <span className="pro-cleanup-row-actions">
                                <IconButton
                                  type="button"
                                  size="sm"
                                  label={revealLabel}
                                  onClick={() => void api.revealPath(item.path)}
                                >
                                  <FolderOpenIcon size={14} />
                                </IconButton>
                              </span>
                              <SizeFigure
                                value={
                                  item.sizes_pending && item.bytes === 0
                                    ? "—"
                                    : formatBytes(item.bytes, locale)
                                }
                                size="sm"
                              />
                            </li>
                          );
                        })}
                      </ul>
                    </Collapse>
                  </section>
                );
              })}
            </div>
          )}
        </div>

        <SelectionBar
          className="pro-cleanup-footer"
          label={
            selectedItems.length > 0
              ? undefined
              : allDomainItems.length > 0
                ? t(
                    pluralize(
                      allDomainItems.length,
                      "cleanup.itemCountOne",
                      "cleanup.itemCountMany",
                    ),
                    { count: formatCount(allDomainItems.length, locale) },
                  )
                : undefined
          }
          value={
            selectedItems.length > 0
              ? formatBytes(selectedBytes, locale)
              : allDomainItems.length > 0 && !(sizing && totalDomainBytes === 0)
                ? formatBytes(totalDomainBytes, locale)
                : undefined
          }
          hint={
            selectedItems.length > 0 ? (
              <SelectionSummary
                locale={locale}
                items={selectedGroups.map(([groupName, firstItem]) => {
                  const GroupIcon = domainIcon(firstItem.domain);
                  const browserName =
                    firstItem.domain === "browser"
                      ? (firstItem.metadata?.browser_name ?? null)
                      : null;
                  const browserApp = browserName
                    ? findInstalledApp(appsQuery.data ?? [], browserName)
                    : undefined;
                  return {
                    id: groupName,
                    name: groupName,
                    icon: browserName ? (
                      <AppIcon
                        appId={browserApp?.id ?? null}
                        size="sm"
                        fallback={<GroupIcon size={12} />}
                      />
                    ) : (
                      <SelectionSummaryMark>
                        <GroupIcon size={12} />
                      </SelectionSummaryMark>
                    ),
                  };
                })}
              />
            ) : (
              t("cleanup.selectHint")
            )
          }
        >
          {selectedItems.length > 0 ? (
            <>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={clearSelection}
                disabled={execute.isPending}
              >
                {t("common.clear")}
              </Button>
              <Button
                type="button"
                size="sm"
                variant="primary"
                disabled={execute.isPending}
                loading={execute.isPending}
                onClick={openReview}
              >
                {t("cleanup.review")}
              </Button>
            </>
          ) : null}
        </SelectionBar>
      </section>
      <DeleteReviewDialog
        open={reviewOpen}
        onOpenChange={(next) => {
          if (!next) execute.reset();
          setReviewOpen(next);
        }}
        items={reviewItems}
        groups={reviewGroups}
        totalBytes={selectedBytes}
        warnings={reviewWarnings}
        error={execute.isError ? errorMessage(execute.error) : null}
        executing={execute.isPending}
        onExecute={(mode) => execute.mutate({ mode })}
      />
      <CleanupResultDialog
        open={resultOpen}
        onOpenChange={setResultOpen}
        summary={resultSummary}
      />
    </div>
  );
}

export function TrashBrowserSection({ onChanged }: { onChanged: () => void }) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const feedback = useFeedback();
  const rows = useRowFeedback<string>();
  const queryClient = useQueryClient();
  const [restoringPath, setRestoringPath] = useState<string | null>(null);
  const [emptyingMount, setEmptyingMount] = useState<string | null>(null);
  const [resultSummary, setResultSummary] =
    useState<CleanupResultSummary | null>(null);
  const [resultOpen, setResultOpen] = useState(false);

  const overview = useQuery({
    queryKey: ["trashOverview"],
    queryFn: () =>
      typeof api.trashOverview === "function"
        ? api.trashOverview()
        : Promise.resolve(null),
  });

  const restore = useMutation({
    mutationFn: (pathB64: string) => api.trashRestore(pathB64),
    onSuccess: (_res, pathB64) => {
      setRestoringPath(null);
      rows.clear(pathB64);
      void queryClient.invalidateQueries({ queryKey: ["trashOverview"] });
      void queryClient.invalidateQueries({ queryKey: ["trashInfo"] });
      onChanged();
    },
    onError: (err, pathB64) => {
      setRestoringPath(null);
      rows.report(pathB64, {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      });
    },
  });

  const emptyVolume = useMutation({
    mutationFn: ({ mount }: { mount: string; beforeBytes: number }) =>
      api.trashEmptyVolume(mount, true),
    onSuccess: (res, { beforeBytes }) => {
      setEmptyingMount(null);
      setResultSummary({
        title: t("cleanup.trashEmptiedTitle"),
        removed: res.removed,
        failed: 0,
        bytes: res.bytes,
        beforeBytes: Math.max(beforeBytes, res.bytes),
        mode: "permanent",
        showTrash: false,
      });
      setResultOpen(true);
      void queryClient.invalidateQueries({ queryKey: ["trashOverview"] });
      void queryClient.invalidateQueries({ queryKey: ["trashInfo"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
      onChanged();
    },
    onError: (err) => {
      setEmptyingMount(null);
      feedback.notifySection("trash-empty-volume", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      });
    },
  });

  const data = overview.data;
  if (!data || !data.supported) return null;

  const externalVolumes = data.volumes.filter((v) => v.is_external);

  return (
    <div className="trash-browser">
      <SectionFeedback
        anchor="trash-empty-volume"
        className="cleanup-scan-note"
      />
      {externalVolumes.length > 0 ? (
        <section className="trash-section">
          <SectionHeading
            level={3}
            compact
            title={t("cleanup.externalTrashTitle")}
          />
          <div className="trash-list">
            {externalVolumes.map((vol) => (
              <div key={vol.volume_id} className="trash-row">
                <RowMark>
                  <HardDrivesIcon size={15} />
                </RowMark>
                <div className="trash-row-copy">
                  <span className="trash-row-name">{vol.volume_name}</span>
                  <span className="trash-row-path" dir="ltr">
                    {vol.mount}
                  </span>
                </div>
                <SizeFigure
                  value={formatBytes(vol.bytes, locale)}
                  caption={t("cleanup.trashItemCount", {
                    count: formatCount(vol.items, locale),
                  })}
                  size="sm"
                />
                <Button
                  type="button"
                  size="sm"
                  variant="danger-ghost"
                  disabled={vol.items === 0 || emptyingMount === vol.mount}
                  loading={emptyingMount === vol.mount}
                  onClick={async () => {
                    const ok = await confirmDestructive({
                      title: t("cleanup.emptyTrashConfirmTitle"),
                      message: t("cleanup.emptyTrashConfirmBody", {
                        count: formatCount(vol.items, locale),
                        size: formatBytes(vol.bytes, locale),
                      }),
                      okLabel: t("cleanup.emptyTrash"),
                      cancelLabel: t("common.cancel"),
                      tone: "danger",
                    });
                    if (ok) {
                      setEmptyingMount(vol.mount);
                      emptyVolume.mutate({
                        mount: vol.mount,
                        beforeBytes: vol.bytes,
                      });
                    }
                  }}
                >
                  {t("cleanup.emptyTrash")}
                </Button>
              </div>
            ))}
          </div>
        </section>
      ) : null}

      {data.entries.length > 0 ? (
        <div className="trash-list">
          {data.entries.map((entry) => (
            <Fragment key={entry.path_b64}>
              <div className="trash-row">
                <RowMark>
                  {entry.is_dir ? (
                    <FolderIcon size={15} />
                  ) : (
                    <FileIcon size={15} />
                  )}
                </RowMark>
                <div className="trash-row-copy">
                  <span className="trash-row-name" dir="auto">
                    {entry.name}
                    {entry.is_external ? (
                      <Tag tone="quiet">{entry.volume_name}</Tag>
                    ) : null}
                  </span>
                  {entry.original_path ? (
                    <span className="trash-row-path" dir="ltr">
                      {compactPath(entry.original_path, 72)}
                    </span>
                  ) : null}
                </div>
                <SizeFigure
                  value={formatBytes(entry.bytes, locale)}
                  caption={
                    entry.deleted_at
                      ? formatRelative(
                          new Date(entry.deleted_at * 1000).toISOString(),
                          locale,
                        )
                      : undefined
                  }
                  size="sm"
                />
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={restoringPath === entry.path_b64}
                  loading={restoringPath === entry.path_b64}
                  onClick={() => {
                    setRestoringPath(entry.path_b64);
                    restore.mutate(entry.path_b64);
                  }}
                >
                  {t("cleanup.trashRestore")}
                </Button>
              </div>
              <RowFeedback
                feedback={rows.items.get(entry.path_b64) ?? null}
                onDismiss={() => rows.clear(entry.path_b64)}
              />
            </Fragment>
          ))}
        </div>
      ) : data.restricted ? null : (
        <EmptyState
          illustration={<BrandIllustration kind="clean" />}
          size="large"
          level={3}
          title={t("cleanup.trashEmptyTitle")}
          body={t("cleanup.trashEmptyBody")}
        />
      )}
      <CleanupResultDialog
        open={resultOpen}
        onOpenChange={setResultOpen}
        summary={resultSummary}
      />
    </div>
  );
}

export function AutomationView() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const feedback = useFeedback();
  const queryClient = useQueryClient();

  const settingsQuery = useQuery({
    queryKey: ["settings"],
    queryFn: api.settingsGet,
  });

  const [newName, setNewName] = useState("");
  const [newFolder, setNewFolder] = useState("");
  const [newMinAge, setNewMinAge] = useState("30");
  const [newMinSize, setNewMinSize] = useState("0");
  const [newExtensions, setNewExtensions] = useState("dmg, pkg, zip");
  const [newAction, setNewAction] = useState<RuleAction>("trash");
  const [newRecursive, setNewRecursive] = useState(false);
  const [preview, setPreview] = useState<HygieneRulePreview | null>(null);
  const [resultSummary, setResultSummary] =
    useState<CleanupResultSummary | null>(null);
  const [resultOpen, setResultOpen] = useState(false);

  const settings = settingsQuery.data;
  const schedule = settings?.scheduled_scan ?? DEFAULT_SCHEDULE;
  const rules = settings?.hygiene_rules ?? [];

  const saveSettings = useMutation({
    mutationFn: (next: Settings) => api.settingsSet(next),
    onSuccess: (saved) => {
      queryClient.setQueryData(["settings"], saved);
    },
    onError: (err) => {
      feedback.notifySection("automation-settings", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      });
    },
  });

  const runScheduledNow = useMutation({
    mutationFn: () => api.scheduledScanRunNow(),
    onSuccess: () => {
      feedback.notifySection("automation-schedule", {
        tone: "success",
        title: t("cleanup.scheduledScanRanTitle"),
        message: t("cleanup.scheduledScanRanBody"),
      });
      void queryClient.invalidateQueries({ queryKey: ["settings"] });
      void queryClient.invalidateQueries({ queryKey: ["history"] });
    },
    onError: (err) => {
      feedback.notifySection("automation-schedule", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      });
    },
  });

  const previewRule = useMutation({
    mutationFn: (rule: HygieneRule) => api.hygieneRulePreview(rule),
    onSuccess: (res) => setPreview(res),
    onError: (err) => {
      feedback.notifySection("automation-rules", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      });
    },
  });

  const runRule = useMutation({
    mutationFn: (rule: HygieneRule) => api.hygieneRuleRun(rule, false),
    onSuccess: (res) => {
      if (res.trashed > 0 || res.failed > 0) {
        setResultSummary({
          title: t("cleanup.hygieneRuleRanTitle"),
          removed: res.trashed,
          failed: res.failed,
          bytes: res.bytes,
          mode: "trash",
          errors: res.errors,
        });
        setResultOpen(true);
      } else {
        feedback.notifySection("automation-rules", {
          tone: "success",
          title: t("cleanup.hygieneRuleRanTitle"),
          message: t("cleanup.hygieneRuleRanBody", {
            count: formatCount(res.trashed, locale),
            size: formatBytes(res.bytes, locale),
          }),
        });
      }
      setPreview(null);
      void queryClient.invalidateQueries({ queryKey: ["settings"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
    },
    onError: (err) => {
      feedback.notifySection("automation-rules", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      });
    },
  });

  const updateSchedule = (patch: Partial<ScheduledScanConfig>) => {
    if (!settings) return;
    saveSettings.mutate({
      ...settings,
      scheduled_scan: { ...schedule, ...patch },
    });
  };

  const updateRules = (nextRules: HygieneRule[]) => {
    if (!settings) return;
    saveSettings.mutate({
      ...settings,
      hygiene_rules: nextRules,
    });
  };

  const confirmRunRule = async (rule: HygieneRule) => {
    if (runRule.isPending || rule.action === "preview_only") return;
    const returnFocus =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    const confirmed = await confirmDestructive({
      title: t("cleanup.confirmRunRuleTitle"),
      message: t("cleanup.confirmRunRuleBody", {
        name: rule.name,
        folder: compactPath(rule.folder, 48),
      }),
      okLabel: t("cleanup.runRuleNow"),
      cancelLabel: t("common.cancel"),
      tone: "primary",
      returnFocus,
    });
    if (!confirmed) return;
    runRule.mutate(rule);
  };

  const confirmDeleteRule = async (rule: HygieneRule) => {
    const returnFocus =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    const confirmed = await confirmDestructive({
      title: t("cleanup.confirmDeleteRuleTitle"),
      message: t("cleanup.confirmDeleteRuleBody", { name: rule.name }),
      okLabel: t("cleanup.deleteRule"),
      cancelLabel: t("common.cancel"),
      tone: "danger",
      returnFocus,
    });
    if (!confirmed) return;
    updateRules(rules.filter((r) => r.id !== rule.id));
  };

  const addRule = () => {
    if (!settings || !newFolder.trim()) return;
    const exts = newExtensions
      .split(",")
      .map((e) => e.trim().replace(/^\./, "").toLowerCase())
      .filter(Boolean);
    const rule: HygieneRule = {
      id: `rule-${Date.now()}`,
      name: newName.trim() || compactPath(newFolder.trim(), 32),
      enabled: true,
      folder: newFolder.trim(),
      min_age_days: Math.max(0, Number.parseInt(newMinAge, 10) || 0),
      min_size_mb: Math.max(0, Number.parseInt(newMinSize, 10) || 0),
      extensions: exts,
      name_pattern: null,
      recursive: newRecursive,
      action: newAction,
      last_run_at: null,
    };
    updateRules([...rules, rule]);
    setNewName("");
    setNewFolder("");
  };

  if (settingsQuery.isLoading) {
    return (
      <span className="sr-only" role="status">
        {t("common.loading")}
      </span>
    );
  }

  return (
    <div className="pro-cleanup-view">
      <SectionFeedback
        anchor="automation-settings"
        className="cleanup-scan-note"
      />
      <section className="pro-cleanup-card">
        <header className="pro-cleanup-card-head">
          <div className="pro-cleanup-card-title">
            <RowMark>
              <CalendarBlankIcon size={15} />
            </RowMark>
            <div>
              <strong>{t("cleanup.scheduledScanTitle")}</strong>
              <p className="pro-cleanup-row-detail">
                {t("cleanup.scheduledScanBody")}
              </p>
            </div>
          </div>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            loading={runScheduledNow.isPending}
            onClick={() => runScheduledNow.mutate()}
          >
            {t("cleanup.runScanNow")}
          </Button>
        </header>
        <SectionFeedback anchor="automation-schedule" />
        <div className="pro-automation-grid">
          <label className="pro-cleanup-toggle">
            <Checkbox
              checked={schedule.enabled}
              onChange={(e) => updateSchedule({ enabled: e.target.checked })}
              aria-label={t("cleanup.scheduledScanEnable")}
            />
            <span>{t("cleanup.scheduledScanEnable")}</span>
          </label>
          <div className="pro-automation-field">
            <span>{t("cleanup.scheduledScanCadence")}</span>
            <Select
              aria-label={t("cleanup.scheduledScanCadence")}
              value={String(schedule.interval_hours)}
              onValueChange={(v) =>
                updateSchedule({ interval_hours: Number(v) })
              }
              options={[
                { value: "24", label: t("cleanup.cadenceDaily") },
                { value: "72", label: t("cleanup.cadenceEvery3Days") },
                { value: "168", label: t("cleanup.cadenceWeekly") },
                { value: "720", label: t("cleanup.cadenceMonthly") },
              ]}
            />
          </div>
          {schedule.last_run_at ? (
            <p className="pro-cleanup-row-detail">
              {t("cleanup.lastRan", {
                when: formatRelative(
                  new Date(schedule.last_run_at * 1000).toISOString(),
                  locale,
                ),
              })}
            </p>
          ) : null}
        </div>
      </section>

      <section className="pro-cleanup-card">
        <header className="pro-cleanup-card-head">
          <div className="pro-cleanup-card-title">
            <RowMark>
              <ArrowCounterClockwiseIcon size={15} />
            </RowMark>
            <div>
              <strong>{t("cleanup.hygieneRulesTitle")}</strong>
              <p className="pro-cleanup-row-detail">
                {t("cleanup.hygieneRulesBody")}
              </p>
            </div>
          </div>
        </header>

        <SectionFeedback anchor="automation-rules" />

        <div className="pro-rule-builder">
          <div className="pro-rule-identity">
            <TextField
              value={newName}
              onChange={(e) => setNewName(e.target.value)}
              label={t("cleanup.ruleNameLabel")}
              placeholder={t("cleanup.ruleNamePlaceholder")}
            />
            <TextField
              value={newFolder}
              onChange={(e) => setNewFolder(e.target.value)}
              label={t("cleanup.ruleFolderLabel")}
              placeholder={t("cleanup.ruleFolderPlaceholder")}
              action={
                <IconButton
                  type="button"
                  size="sm"
                  label={t("common.chooseFolder")}
                  onClick={async () => {
                    const picked = await api.pickFolder(
                      t("common.chooseFolder"),
                    );
                    if (picked) setNewFolder(picked);
                  }}
                >
                  <FolderOpenIcon />
                </IconButton>
              }
            />
          </div>
          <div className="pro-rule-params">
            <TextField
              value={newMinAge}
              numeric
              onChange={(e) => setNewMinAge(e.target.value)}
              label={t("cleanup.ruleMinAgeLabel")}
              placeholder="30"
            />
            <TextField
              value={newMinSize}
              numeric
              onChange={(e) => setNewMinSize(e.target.value)}
              label={t("cleanup.ruleMinSizeLabel")}
              placeholder="0"
            />
            <TextField
              value={newExtensions}
              onChange={(e) => setNewExtensions(e.target.value)}
              label={t("cleanup.ruleExtensionsLabel")}
              placeholder="dmg, pkg, zip"
            />
            <FormField as="div" label={t("cleanup.ruleActionLabel")}>
              <Select
                aria-label={t("cleanup.ruleActionLabel")}
                value={newAction}
                onValueChange={(v) => setNewAction(v as RuleAction)}
                options={[
                  { value: "trash", label: t("cleanup.moveToTrash") },
                  {
                    value: "preview_only",
                    label: t("cleanup.rulePreviewOnly"),
                  },
                ]}
              />
            </FormField>
          </div>
          <div className="pro-rule-builder-footer">
            <label className="pro-cleanup-toggle">
              <Checkbox
                checked={newRecursive}
                onChange={(e) => setNewRecursive(e.target.checked)}
                aria-label={t("cleanup.ruleRecursive")}
              />
              <span>{t("cleanup.ruleRecursive")}</span>
            </label>
            <Button
              type="button"
              size="sm"
              variant="primary"
              disabled={!newFolder.trim() || saveSettings.isPending}
              onClick={addRule}
            >
              {t("cleanup.addRule")}
            </Button>
          </div>
        </div>

        {rules.length === 0 ? (
          <EmptyState
            className="pro-rule-empty"
            illustration={<BrandIllustration kind="rules" />}
            title={t("cleanup.hygieneRulesEmptyTitle")}
            body={t("cleanup.hygieneRulesEmptyBody")}
          />
        ) : (
          <div className="pro-cleanup-card-list">
            {rules.map((rule) => (
              <div key={rule.id} className="pro-cleanup-row">
                <label className="cleanup-check">
                  <Checkbox
                    checked={rule.enabled}
                    onChange={(e) =>
                      updateRules(
                        rules.map((r) =>
                          r.id === rule.id
                            ? { ...r, enabled: e.target.checked }
                            : r,
                        ),
                      )
                    }
                    aria-label={rule.name}
                  />
                </label>
                <div className="pro-cleanup-row-copy">
                  <div className="pro-cleanup-row-title">
                    <strong>{rule.name}</strong>
                    <Tag tone={rule.action === "trash" ? "live" : "quiet"}>
                      {rule.action === "trash"
                        ? t("cleanup.moveToTrash")
                        : t("cleanup.rulePreviewOnly")}
                    </Tag>
                  </div>
                  <p className="pro-cleanup-row-path" dir="ltr">
                    {compactPath(rule.folder, 72)}
                  </p>
                  <p className="pro-cleanup-row-detail">
                    {t("cleanup.ruleSummary", {
                      days: rule.min_age_days,
                      mb: rule.min_size_mb,
                      exts:
                        rule.extensions.length > 0
                          ? rule.extensions.join(", ")
                          : "*",
                    })}
                  </p>
                </div>
                <div className="pro-rule-actions">
                  <IconButton
                    type="button"
                    size="sm"
                    label={t("cleanup.previewRule")}
                    disabled={previewRule.isPending || runRule.isPending}
                    onClick={() => previewRule.mutate(rule)}
                  >
                    {previewRule.isPending &&
                    previewRule.variables?.id === rule.id ? (
                      <Spinner size={12} />
                    ) : (
                      <EyeIcon />
                    )}
                  </IconButton>
                  {rule.action !== "preview_only" ? (
                    <IconButton
                      type="button"
                      size="sm"
                      label={t("cleanup.runRuleNow")}
                      disabled={previewRule.isPending || runRule.isPending}
                      onClick={() => void confirmRunRule(rule)}
                    >
                      {runRule.isPending &&
                      runRule.variables?.id === rule.id ? (
                        <Spinner size={12} />
                      ) : (
                        <PlayIcon />
                      )}
                    </IconButton>
                  ) : null}
                  <IconButton
                    type="button"
                    size="sm"
                    label={t("cleanup.deleteRule")}
                    disabled={
                      saveSettings.isPending ||
                      (runRule.isPending && runRule.variables?.id === rule.id)
                    }
                    onClick={() => void confirmDeleteRule(rule)}
                  >
                    <TrashIcon />
                  </IconButton>
                </div>
              </div>
            ))}
          </div>
        )}

        {preview ? (
          <div className="pro-rule-preview">
            <Notice variant="note">
              {t("cleanup.rulePreviewSummary", {
                name: preview.rule_name,
                count: formatCount(preview.matched_items.length, locale),
                size: formatBytes(preview.total_bytes, locale),
              })}
            </Notice>
            {preview.matched_items.slice(0, 12).map((item) => (
              <div key={item.path} className="pro-rule-preview-item">
                <span dir="auto">{item.name}</span>
                <SizeFigure
                  value={formatBytes(item.bytes, locale)}
                  caption={t("cleanup.daysCount", { count: item.age_days })}
                  size="sm"
                />
              </div>
            ))}
          </div>
        ) : null}
      </section>
      <CleanupResultDialog
        open={resultOpen}
        onOpenChange={setResultOpen}
        summary={resultSummary}
      />
    </div>
  );
}
