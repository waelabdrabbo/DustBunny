import { useMemo, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowsClockwiseIcon,
  ClockCounterClockwiseIcon,
  FolderOpenIcon,
  LockKeyIcon,
  PuzzlePieceIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api, isTauri } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { outcomeTone, useFeedback, useFeedbackState } from "@/lib/feedback";
import { signalIfInBackground } from "@/lib/window";
import { cn, compactPath, formatCount, pluralize } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useRowFeedback } from "@/lib/useRowFeedback";
import type {
  DeleteMode,
  InstalledAppRecord,
  StartupChangeRequest,
  StartupItem,
  StartupKind,
  StartupPlan,
  SystemExtensionItem,
  SystemExtensionKind,
} from "@/lib/types";
import AppIcon from "@/features/apps/AppIcon";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import CleanupResultDialog, {
  type CleanupResultSummary,
} from "@/components/CleanupResultDialog";
import DeleteReviewDialog from "@/components/DeleteReviewDialog";
import DialogActions from "@/components/DialogActions";
import DialogShell from "@/components/DialogShell";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import LoadingState from "@/components/LoadingState";
import Notice from "@/components/Notice";
import Spinner from "@/components/Spinner";
import {
  ReviewItemsSummary,
  ReviewList,
  ReviewPath,
  ReviewRow,
} from "@/components/Review";
import RowFeedback from "@/components/RowFeedback";
import SearchField from "@/components/SearchField";
import SectionFeedback from "@/components/SectionFeedback";
import SegmentedControl, {
  type SegmentedOption,
} from "@/components/SegmentedControl";
import SelectionBar, { SelectionSummary } from "@/components/SelectionBar";
import Switch from "@/components/Switch";
import Tag from "@/components/Tag";
import Toolbar, { ToolbarSkeleton } from "@/components/Toolbar";
import Tooltip from "@/components/Tooltip";

type StartupFilter = "all" | "enabled" | "extensions" | "orphaned" | "admin";

type UnifiedRow =
  | {
      kind: "startup";
      id: string;
      sortKey: string;
      item: StartupItem;
    }
  | {
      kind: "extension";
      id: string;
      sortKey: string;
      item: SystemExtensionItem;
      isExtensionPlugin: boolean;
    };

const extensionKindKey: Record<SystemExtensionKind, string> = {
  login_item: "apps.extensionKindLoginItem",
  launch_agent: "apps.extensionKindLaunchAgent",
  launch_daemon: "apps.extensionKindLaunchDaemon",
  safari_extension: "apps.extensionKindSafari",
  quick_look_extension: "apps.extensionKindQuickLook",
  finder_extension: "apps.extensionKindFinder",
  spotlight_extension: "apps.extensionKindSpotlight",
  audio_plugin: "apps.extensionKindAudio",
  preference_pane: "apps.extensionKindPrefPane",
  app_extension: "apps.extensionKindApp",
};

function kindLabelKey(kind: StartupKind): string {
  switch (kind) {
    case "mac_launch_agent":
      return "debloat.startup.kind.mac_launch_agent";
    case "mac_launch_daemon":
      return "debloat.startup.kind.mac_launch_daemon";
    case "mac_login_item":
      return "debloat.startup.kind.mac_login_item";
    case "windows_run_key":
      return "debloat.startup.kind.windows_run_key";
    case "windows_startup_folder":
      return "debloat.startup.kind.windows_startup_folder";
    case "windows_scheduled_task":
      return "debloat.startup.kind.windows_scheduled_task";
    case "windows_packaged_app":
      return "debloat.startup.kind.windows_packaged_app";
    case "linux_autostart":
      return "debloat.startup.kind.linux_autostart";
    case "linux_user_systemd":
      return "debloat.startup.kind.linux_user_systemd";
  }
}

function enclosingAppPath(raw?: string | null): string | null {
  if (!raw) return null;
  let cleaned = raw.trim();
  if (cleaned.startsWith("file://")) {
    try {
      cleaned = decodeURIComponent(cleaned.slice("file://".length));
    } catch {
      cleaned = cleaned.slice("file://".length);
    }
  }
  const match = cleaned.match(/^(.*?\.app)(?:\/|$)/i);
  return match?.[1] ? match[1].replace(/\/+$/, "").toLowerCase() : null;
}

export function resolveOwnerAppId(
  paths: Array<string | null | undefined>,
  bundleOrLabel: string | null | undefined,
  appName: string | null | undefined,
  apps: InstalledAppRecord[],
): string | null {
  if (apps.length === 0) return null;
  for (const candidatePath of paths) {
    const bundlePath = enclosingAppPath(candidatePath);
    if (bundlePath) {
      const byPath = apps.find(
        (app) =>
          app.install_path.replace(/\/+$/, "").toLowerCase() === bundlePath,
      );
      if (byPath) return byPath.id;
    }
  }
  const bundleId = bundleOrLabel?.trim().toLowerCase();
  if (bundleId) {
    const exact = apps.find((app) => app.id.toLowerCase() === bundleId);
    if (exact) return exact.id;
    let best: InstalledAppRecord | null = null;
    for (const app of apps) {
      const candidate = app.id.toLowerCase();
      if (
        bundleId.startsWith(`${candidate}.`) &&
        (!best || candidate.length > best.id.length)
      ) {
        best = app;
      }
    }
    if (best) return best.id;
  }
  if (appName) {
    const normalized = appName.trim().toLowerCase();
    const byName = apps.find(
      (app) => app.name.trim().toLowerCase() === normalized,
    );
    if (byName) return byName.id;
  }
  return null;
}

export default function StartupItemsView({
  onHistoryUpdated,
  onOpenHistory,
  historyCount = 0,
}: {
  onHistoryUpdated?: () => void;
  onOpenHistory?: () => void;
  historyCount?: number;
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const queryClient = useQueryClient();
  const feedback = useFeedback();
  const rows = useRowFeedback<string>();
  const platform = useAppStore((state) => state.platform);
  const revealLabel = useRevealLabel();

  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<StartupFilter>("all");
  const [pending, setPending] = useState<Record<string, boolean>>({});
  const [plan, setPlan] = useState<StartupPlan | null>(null);
  const [reviewOpen, setReviewOpen] = useState(false);
  const [planBusy, setPlanBusy] = useState(false);
  const [applyBusy, setApplyBusy] = useState(false);
  const [applyError, setApplyError] = useState<string | null>(null);
  const [trashOpen, setTrashOpen] = useState(false);
  const [trashBusy, setTrashBusy] = useState(false);
  const [trashError, setTrashError] = useState<string | null>(null);
  const [removeExtTarget, setRemoveExtTarget] =
    useState<SystemExtensionItem | null>(null);
  const [resultSummary, setResultSummary] =
    useState<CleanupResultSummary | null>(null);
  const [resultOpen, setResultOpen] = useState(false);
  const [resultBackup, setResultBackup] = useState<string | null>(null);
  const resultFeedback = useFeedbackState();

  const startupQuery = useQuery({
    queryKey: ["startupItems"],
    queryFn: api.startupList,
    enabled: isTauri(),
    staleTime: 60_000,
  });

  const extensionsQuery = useQuery({
    queryKey: ["appsExtensions"],
    queryFn: api.appsExtensionsList,
    enabled: isTauri() && platform === "macos",
    staleTime: 60_000,
  });

  // macOS asks for an administrator password to read these, so they load only
  // on request and stay for the session.
  const loginItemsQuery = useQuery({
    queryKey: ["appsLoginItems"],
    queryFn: api.appsLoginItemsList,
    enabled: false,
    retry: false,
    staleTime: Infinity,
    gcTime: Infinity,
  });

  const appsQuery = useQuery({
    queryKey: ["apps"],
    queryFn: () => api.appsList(),
    enabled: isTauri(),
    staleTime: 60_000,
  });
  const installedApps = useMemo(() => appsQuery.data ?? [], [appsQuery.data]);

  const toggleExtensionMutation = useMutation({
    mutationFn: (ext: SystemExtensionItem) =>
      api.appsExtensionToggle(ext.id, !ext.enabled),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["appsExtensions"] });
    },
    onError: (err, ext) =>
      rows.report(`ext:${ext.id}`, {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      }),
  });

  const removeExtensionMutation = useMutation({
    mutationFn: ({ path, mode }: { path: string; mode: DeleteMode }) =>
      api.appsExtensionRemove(path, mode, true),
    onSuccess: (result, { mode }) => {
      setRemoveExtTarget(null);
      setResultSummary({
        removed: result.removed,
        failed: result.failed,
        bytes: result.bytes,
        mode,
        errors: result.errors,
        hideZeroBytes: true,
      });
      setResultOpen(true);
      void queryClient.invalidateQueries({ queryKey: ["appsExtensions"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
    },
    onError: () => {},
  });

  const startupItems = useMemo(
    () => startupQuery.data ?? [],
    [startupQuery.data],
  );
  const extensionItems = useMemo(
    () =>
      [...(extensionsQuery.data ?? []), ...(loginItemsQuery.data ?? [])].filter(
        (ext) => ext.kind !== "launch_agent" && ext.kind !== "launch_daemon",
      ),
    [extensionsQuery.data, loginItemsQuery.data],
  );

  const hasExtensions = useMemo(
    () => extensionItems.some((ext) => ext.kind !== "login_item"),
    [extensionItems],
  );
  const effectiveFilter: StartupFilter =
    filter === "extensions" && !hasExtensions ? "all" : filter;

  const userOrphans = useMemo(
    () => startupItems.filter((item) => item.orphaned && item.scope === "user"),
    [startupItems],
  );
  const orphansInRegistry = userOrphans.some(
    (item) => item.kind === "windows_run_key",
  );

  const unifiedRows = useMemo<UnifiedRow[]>(() => {
    const out: UnifiedRow[] = [];
    for (const item of startupItems) {
      out.push({
        kind: "startup",
        id: item.id,
        sortKey: (item.app_name || item.label).toLowerCase(),
        item,
      });
    }
    for (const ext of extensionItems) {
      out.push({
        kind: "extension",
        id: `ext:${ext.id}`,
        sortKey: ext.name.toLowerCase(),
        item: ext,
        isExtensionPlugin: ext.kind !== "login_item",
      });
    }
    out.sort((a, b) => a.sortKey.localeCompare(b.sortKey));
    return out;
  }, [startupItems, extensionItems]);

  const visible = useMemo(() => {
    const q = search.trim().toLowerCase();
    return unifiedRows.filter((row) => {
      if (effectiveFilter === "enabled") {
        if (!row.item.enabled) return false;
      } else if (effectiveFilter === "extensions") {
        if (row.kind !== "extension" || !row.isExtensionPlugin) return false;
      } else if (effectiveFilter === "orphaned") {
        if (row.kind !== "startup" || !row.item.orphaned) return false;
      } else if (effectiveFilter === "admin") {
        if (row.kind === "startup") {
          if (!row.item.requires_admin) return false;
        } else if (row.item.scope !== "system") {
          return false;
        }
      }
      if (!q) return true;
      if (row.kind === "startup") {
        return [
          row.item.app_name ?? "",
          row.item.label,
          row.item.definition_path,
          row.item.executable_path ?? "",
        ]
          .join("\n")
          .toLowerCase()
          .includes(q);
      }
      return [
        row.item.name,
        row.item.detail ?? "",
        row.item.path ?? "",
        row.item.bundle_id ?? "",
      ]
        .join("\n")
        .toLowerCase()
        .includes(q);
    });
  }, [unifiedRows, effectiveFilter, search]);

  const pendingEntries = useMemo<StartupChangeRequest[]>(
    () => Object.entries(pending).map(([id, enabled]) => ({ id, enabled })),
    [pending],
  );

  const pendingSummaryItems = useMemo(() => {
    const byId = new Map(startupItems.map((item) => [item.id, item]));
    return pendingEntries.map((entry) => {
      const item = byId.get(entry.id);
      const ownerId = item
        ? resolveOwnerAppId(
            [item.executable_path, item.definition_path],
            item.label,
            item.app_name,
            installedApps,
          )
        : null;
      return {
        id: entry.id,
        name: item ? item.app_name || item.label : entry.id,
        icon: (
          <AppIcon
            appId={ownerId}
            size="sm"
            fallback={<PuzzlePieceIcon size={12} />}
          />
        ),
      };
    });
  }, [installedApps, pendingEntries, startupItems]);

  const toggleStartupItem = (item: StartupItem, nextEnabled: boolean) => {
    setPending((current) => {
      const next = { ...current };
      if (nextEnabled === item.enabled) {
        delete next[item.id];
      } else {
        next[item.id] = nextEnabled;
      }
      return next;
    });
  };

  const requestRemoveExtension = (item: SystemExtensionItem) => {
    if (!item.path) return;
    setRemoveExtTarget(item);
  };

  const openReview = async () => {
    if (pendingEntries.length === 0) return;
    setPlanBusy(true);
    setApplyError(null);
    try {
      const nextPlan = await api.startupPlan(pendingEntries);
      if (nextPlan.items.length === 0) {
        setPending({});
        return;
      }
      setPlan(nextPlan);
      setReviewOpen(true);
    } catch (error) {
      feedback.notifySection("debloat.startup.plan", {
        tone: "error",
        title: t("debloat.startup.planError"),
        message: errorMessage(error),
      });
    } finally {
      setPlanBusy(false);
    }
  };

  const confirmApply = async () => {
    if (!plan) return;
    setApplyBusy(true);
    setApplyError(null);
    try {
      const record = await api.startupApply(plan.token);
      const changed = record.items.filter((i) => i.status === "changed").length;
      const failed = record.items.filter((i) => i.status === "failed").length;
      setReviewOpen(false);
      setPlan(null);
      setPending({});
      await queryClient.invalidateQueries({ queryKey: ["startupItems"] });
      onHistoryUpdated?.();
      signalIfInBackground(t("debloat.startup.appliedTitle"));
      feedback.notifySection("debloat.startup.apply", {
        title: t("debloat.startup.appliedTitle"),
        message:
          failed > 0
            ? t("debloat.startup.appliedPartial", {
                changed: formatCount(changed, locale),
                failed: formatCount(failed, locale),
              })
            : t("debloat.startup.appliedCount", {
                count: changed,
                formatted: formatCount(changed, locale),
              }),
        tone: outcomeTone(changed, failed),
      });
    } catch (error) {
      setApplyError(errorMessage(error));
    } finally {
      setApplyBusy(false);
    }
  };

  const confirmTrashOrphans = async () => {
    if (userOrphans.length === 0) return;
    setTrashBusy(true);
    setTrashError(null);
    try {
      const result = await api.startupTrashOrphans(
        userOrphans.map((item) => item.id),
      );
      setTrashOpen(false);
      await queryClient.invalidateQueries({ queryKey: ["startupItems"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
      setResultSummary({
        title: t(
          result.failed === 0
            ? "debloat.startup.orphansCleanedTitle"
            : result.removed > 0
              ? "debloat.startup.orphansPartialTitle"
              : "debloat.startup.orphansError",
        ),
        description:
          result.trashed === result.removed && result.removed > 0
            ? undefined
            : t("debloat.startup.orphansRemoved", {
                count: result.removed,
                formatted: formatCount(result.removed, locale),
              }),
        removed: result.removed,
        failed: result.failed,
        bytes: result.bytes,
        mode: "trash",
        errors: result.errors,
        hideZeroBytes: true,
        showTrash: result.trashed > 0,
      });
      setResultBackup(result.backup_path);
      setResultOpen(true);
    } catch (error) {
      setTrashError(errorMessage(error));
    } finally {
      setTrashBusy(false);
    }
  };

  const revealBackup = (path: string) => {
    void api.revealPath(path).catch((error) =>
      resultFeedback.notify({
        tone: "error",
        title: t("errors.pathMissing"),
        message: errorMessage(error),
      }),
    );
  };

  const reveal = (path: string, rowId: string) => {
    void api.revealPath(path).catch((error) =>
      rows.report(rowId, {
        tone: "error",
        title: t("errors.pathMissing"),
        message: errorMessage(error),
      }),
    );
  };

  const showLoginItems = async () => {
    feedback.dismissSection("debloat.startup.loginItems");
    const result = await loginItemsQuery.refetch();
    if (result.isError) {
      feedback.notifySection("debloat.startup.loginItems", {
        tone: "error",
        title: t("debloat.startup.loginItemsErrorTitle"),
        message: t("debloat.startup.loginItemsErrorBody"),
      });
    } else if (result.data?.length === 0) {
      feedback.notifySection("debloat.startup.loginItems", {
        tone: "success",
        message: t("debloat.startup.loginItemsNone"),
      });
    }
  };

  const refreshAll = () => {
    const tasks: Promise<{ error: unknown }>[] = [startupQuery.refetch()];
    if (platform === "macos") {
      tasks.push(extensionsQuery.refetch());
      if (loginItemsQuery.data) tasks.push(loginItemsQuery.refetch());
    }
    void Promise.all(tasks).then((results) => {
      if (results.every((result) => !result.error)) {
        feedback.notifySection("debloat.startup.refresh", {
          tone: "success",
          message: t("debloat.startupRefreshed"),
        });
      }
    });
  };

  const filterOptions = useMemo<SegmentedOption<StartupFilter>[]>(() => {
    const opts: SegmentedOption<StartupFilter>[] = [
      { value: "all", label: t("debloat.filterAll") },
      { value: "enabled", label: t("debloat.filterEnabled") },
    ];
    if (hasExtensions) {
      opts.push({
        value: "extensions",
        label: t("debloat.startup.filterExtensions"),
      });
    }
    opts.push(
      { value: "orphaned", label: t("debloat.startup.filterOrphaned") },
      { value: "admin", label: t("debloat.startup.filterAdmin") },
    );
    return opts;
  }, [hasExtensions, t]);

  const isLoading =
    startupQuery.isPending &&
    (platform !== "macos" || extensionsQuery.isPending);
  const isFetching = startupQuery.isFetching || extensionsQuery.isFetching;

  return (
    <section
      className="startup-panel"
      aria-label={t("debloat.startup.tabStartup")}
      aria-busy={isLoading || undefined}
    >
      {isLoading ? (
        <ToolbarSkeleton
          className="startup-toolbar"
          start={[{ flex: true, height: 32 }]}
          end={[
            { width: 220, height: 32 },
            ...(onOpenHistory ? [{ width: 28, height: 28, round: true }] : []),
            { width: 28, height: 28, round: true },
          ]}
        />
      ) : (
        <Toolbar className="startup-toolbar">
          <SearchField
            containerClassName="debloat-search"
            value={search}
            onChange={setSearch}
            placeholder={t("debloat.startup.searchPlaceholder")}
            label={t("debloat.startup.searchPlaceholder")}
            clearLabel={t("common.clear")}
          />
          <SegmentedControl
            label={t("debloat.startup.filterLabel")}
            value={effectiveFilter}
            options={filterOptions}
            onChange={setFilter}
          />
          <div className="startup-toolbar-actions">
            {platform === "macos" && !loginItemsQuery.data ? (
              <Tooltip hint={t("debloat.startup.showLoginItemsHint")}>
                <Button
                  type="button"
                  size="sm"
                  loading={loginItemsQuery.isFetching}
                  onClick={() => void showLoginItems()}
                >
                  {t("debloat.startup.showLoginItems")}
                </Button>
              </Tooltip>
            ) : null}
            {userOrphans.length > 0 ? (
              <Button
                type="button"
                size="sm"
                onClick={() => setTrashOpen(true)}
                disabled={trashBusy}
              >
                {t("debloat.startup.cleanOrphans", {
                  count: userOrphans.length,
                  formatted: formatCount(userOrphans.length, locale),
                })}
              </Button>
            ) : null}
            {onOpenHistory ? (
              <IconButton
                type="button"
                size="sm"
                label={
                  historyCount > 0
                    ? t("debloat.historyActionCount", { count: historyCount })
                    : t("debloat.historyAction")
                }
                onClick={onOpenHistory}
              >
                <ClockCounterClockwiseIcon size={15} />
              </IconButton>
            ) : null}
            <IconButton
              type="button"
              size="sm"
              label={t("debloat.refresh")}
              onClick={refreshAll}
              disabled={isFetching}
            >
              <ArrowsClockwiseIcon
                size={15}
                className={cn(isFetching && "is-spinning")}
              />
            </IconButton>
          </div>
        </Toolbar>
      )}

      <SectionFeedback
        className="debloat-inline-feedback"
        anchor="debloat.startup.apply"
      />
      <SectionFeedback
        className="debloat-inline-feedback"
        anchor="debloat.startup.plan"
      />
      <SectionFeedback
        className="debloat-inline-feedback"
        anchor="debloat.startup.extension"
      />
      <SectionFeedback
        className="debloat-inline-feedback"
        anchor="debloat.startup.orphans"
      />
      <SectionFeedback
        className="debloat-inline-feedback"
        anchor="debloat.startup.refresh"
      />
      <SectionFeedback
        className="debloat-inline-feedback"
        anchor="debloat.startup.loginItems"
      />

      <div className="startup-scroll">
        {startupQuery.isError ? (
          <EmptyState
            illustration={<BrandIllustration kind="error" />}
            title={t("debloat.startup.errorTitle")}
            body={errorMessage(startupQuery.error)}
            action={{
              label: t("common.retry"),
              onClick: refreshAll,
            }}
          />
        ) : isLoading ? (
          <LoadingState
            className="apps-maint-skeleton"
            rows={6}
            label={t("apps.measuring")}
          />
        ) : visible.length === 0 ? (
          <EmptyState
            size="large"
            illustration={<BrandIllustration kind="search-empty" />}
            title={t("debloat.startup.emptyTitle")}
            body={t("debloat.startup.emptyBody")}
          />
        ) : (
          <ul className="startup-list">
            {visible.map((row) => {
              if (row.kind === "startup") {
                const item = row.item;
                const effectiveEnabled = pending[item.id] ?? item.enabled;
                const isQueued = item.id in pending;
                const ownerId = resolveOwnerAppId(
                  [item.executable_path, item.definition_path],
                  item.label,
                  item.app_name,
                  installedApps,
                );
                const title = item.app_name || item.label;
                const detailParts: string[] = [];
                if (item.app_name && item.app_name !== item.label) {
                  detailParts.push(item.label);
                }
                if (item.executable_path) {
                  detailParts.push(compactPath(item.executable_path, 72));
                }
                const detailLine = detailParts.join(" · ");
                return (
                  <li key={row.id} className="startup-item">
                    <div
                      className={cn(
                        "startup-row",
                        isQueued && "is-queued",
                        item.orphaned && "is-orphaned",
                      )}
                    >
                      <AppIcon
                        appId={ownerId}
                        fallback={<PuzzlePieceIcon size={18} />}
                      />
                      <div className="startup-row-main">
                        <div className="startup-row-head">
                          <span className="startup-row-title" dir="auto">
                            {title}
                          </span>
                          {isQueued ? (
                            <Tag tone="neutral">{t("debloat.pending")}</Tag>
                          ) : null}
                          <Tag tone="quiet">{t(kindLabelKey(item.kind))}</Tag>
                          {item.requires_admin ? (
                            <Tooltip hint={t("debloat.startup.adminHint")}>
                              <Tag tone="neutral" tabIndex={0}>
                                {t("debloat.startup.scopeSystem")}
                              </Tag>
                            </Tooltip>
                          ) : null}
                          {item.keep_alive ? (
                            <Tag tone="neutral">
                              {t("debloat.startup.keepAlive")}
                            </Tag>
                          ) : null}
                          {item.orphaned ? (
                            <Tooltip hint={t("debloat.startup.orphanedHint")}>
                              <Tag tone="warning" tabIndex={0}>
                                {t("debloat.startup.orphaned")}
                              </Tag>
                            </Tooltip>
                          ) : null}
                        </div>
                        {detailLine ? (
                          <span className="startup-row-detail" dir="ltr">
                            {detailLine}
                          </span>
                        ) : null}
                      </div>
                      <div className="startup-row-controls">
                        <span className="startup-row-actions">
                          <IconButton
                            type="button"
                            size="sm"
                            label={revealLabel}
                            onClick={() => reveal(item.definition_path, row.id)}
                          >
                            <FolderOpenIcon size={14} />
                          </IconButton>
                        </span>
                        <Switch
                          checked={effectiveEnabled}
                          aria-label={t("debloat.startup.toggleItem", {
                            name: title,
                          })}
                          onCheckedChange={(checked) =>
                            toggleStartupItem(item, checked)
                          }
                        />
                      </div>
                    </div>
                    <RowFeedback
                      feedback={rows.items.get(row.id) ?? null}
                      onDismiss={() => rows.clear(row.id)}
                    />
                  </li>
                );
              }

              const ext = row.item;
              const ownerId = resolveOwnerAppId(
                [ext.path, ext.detail],
                ext.bundle_id,
                ext.name,
                installedApps,
              );
              return (
                <li key={row.id} className="startup-item">
                  <div className="startup-row">
                    <AppIcon
                      appId={ownerId}
                      fallback={<PuzzlePieceIcon size={18} />}
                    />
                    <div className="startup-row-main">
                      <div className="startup-row-head">
                        <span className="startup-row-title" dir="auto">
                          {ext.name}
                        </span>
                        <Tag tone="quiet">{t(extensionKindKey[ext.kind])}</Tag>
                        {ext.toggleable ? (
                          <Tag tone="quiet">
                            {t("debloat.startup.appliesImmediately")}
                          </Tag>
                        ) : null}
                        {ext.scope === "system" ? (
                          <Tag tone="neutral">
                            {t("debloat.startup.scopeSystem")}
                          </Tag>
                        ) : null}
                      </div>
                      {ext.detail ? (
                        <span className="startup-row-detail" dir="ltr">
                          {compactPath(ext.detail, 76)}
                        </span>
                      ) : null}
                    </div>
                    <div className="startup-row-controls">
                      <span className="startup-row-actions">
                        {ext.path ? (
                          <IconButton
                            type="button"
                            size="sm"
                            label={revealLabel}
                            onClick={() => reveal(ext.path!, row.id)}
                          >
                            <FolderOpenIcon size={14} />
                          </IconButton>
                        ) : null}
                        {ext.removable && ext.path ? (
                          <IconButton
                            type="button"
                            size="sm"
                            tone="danger"
                            label={t("apps.extensionRemove", {
                              name: ext.name,
                            })}
                            disabled={removeExtensionMutation.isPending}
                            onClick={() => void requestRemoveExtension(ext)}
                          >
                            <TrashIcon size={14} />
                          </IconButton>
                        ) : null}
                      </span>
                      {toggleExtensionMutation.isPending &&
                      toggleExtensionMutation.variables?.id === ext.id ? (
                        <Spinner size={12} />
                      ) : null}
                      <Switch
                        checked={ext.enabled}
                        disabled={
                          !ext.toggleable || toggleExtensionMutation.isPending
                        }
                        aria-label={t("apps.extensionToggle", {
                          name: ext.name,
                        })}
                        onCheckedChange={() =>
                          toggleExtensionMutation.mutate(ext)
                        }
                      />
                    </div>
                  </div>
                  <RowFeedback
                    feedback={rows.items.get(row.id) ?? null}
                    onDismiss={() => rows.clear(row.id)}
                  />
                </li>
              );
            })}
          </ul>
        )}
      </div>

      {pendingEntries.length > 0 ? (
        <SelectionBar
          className="debloat-selection-bar"
          hint={
            <SelectionSummary locale={locale} items={pendingSummaryItems} />
          }
        >
          <Button
            type="button"
            size="sm"
            variant="ghost"
            onClick={() => setPending({})}
          >
            {t("common.clear")}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="primary"
            disabled={planBusy}
            loading={planBusy}
            onClick={() => void openReview()}
          >
            {t("debloat.review")}
          </Button>
        </SelectionBar>
      ) : !isLoading && !startupQuery.isError && unifiedRows.length > 0 ? (
        <SelectionBar
          className="debloat-selection-bar"
          label={t(
            pluralize(
              unifiedRows.length,
              "cleanup.itemCountOne",
              "cleanup.itemCountMany",
            ),
            { count: formatCount(unifiedRows.length, locale) },
          )}
        />
      ) : null}

      <Dialog.Root
        open={reviewOpen}
        onOpenChange={(next) => {
          if (!next && applyBusy) return;
          if (!next) setApplyError(null);
          setReviewOpen(next);
        }}
      >
        <DialogShell
          title={t("debloat.startup.reviewTitle")}
          description={t("debloat.startup.reviewBody")}
          className="cleanup-dialog"
          busy={applyBusy}
        >
          <div className="dialog-body review-dialog-body">
            {plan?.requires_admin ? (
              <Notice tone="warning" icon={LockKeyIcon}>
                {t("debloat.startup.adminPromptNotice")}
              </Notice>
            ) : null}
            <ReviewList>
              {(plan?.items ?? []).map((step) => (
                <ReviewRow
                  key={step.id}
                  safety={step.requires_admin ? "risky" : "safe"}
                  path={
                    <ReviewPath
                      path={step.definition_path}
                      display={step.app_name || step.label}
                    />
                  }
                  size={
                    step.desired_enabled
                      ? t("debloat.state.enabled")
                      : t("debloat.state.disabled")
                  }
                />
              ))}
            </ReviewList>
            {applyError ? (
              <p className="form-error" role="alert">
                {applyError}
              </p>
            ) : null}
          </div>
          <DialogActions>
            <Button
              type="button"
              variant="ghost"
              onClick={() => setReviewOpen(false)}
              disabled={applyBusy}
            >
              {t("common.cancel")}
            </Button>
            <Button
              type="button"
              variant="primary"
              disabled={applyBusy}
              loading={applyBusy}
              onClick={() => void confirmApply()}
            >
              {t("debloat.applyChanges")}
            </Button>
          </DialogActions>
        </DialogShell>
      </Dialog.Root>

      <Dialog.Root
        open={trashOpen}
        onOpenChange={(next) => {
          if (!next && trashBusy) return;
          if (!next) setTrashError(null);
          setTrashOpen(next);
        }}
      >
        <DialogShell
          title={t(
            orphansInRegistry
              ? "debloat.startup.removeOrphansTitle"
              : "debloat.startup.cleanOrphansTitle",
          )}
          description={t(
            orphansInRegistry
              ? "debloat.startup.removeOrphansBody"
              : "debloat.startup.cleanOrphansBody",
          )}
          className="cleanup-dialog"
          busy={trashBusy}
        >
          <div className="dialog-body review-dialog-body">
            <ReviewItemsSummary
              items={userOrphans.map((item) => ({
                path: item.definition_path,
                display: item.app_name || item.label,
                safety: "safe",
              }))}
              mode="trash"
              destination={
                orphansInRegistry
                  ? t("debloat.startup.removeOrphansAction")
                  : undefined
              }
              locale={locale}
            />
            <ReviewList>
              {userOrphans.map((item) => (
                <ReviewRow
                  key={item.id}
                  safety="safe"
                  path={
                    <ReviewPath
                      path={item.definition_path}
                      display={item.app_name || item.label}
                    />
                  }
                  size={t("debloat.startup.orphaned")}
                />
              ))}
            </ReviewList>
            {trashError ? (
              <p className="form-error" role="alert">
                {trashError}
              </p>
            ) : null}
          </div>
          <DialogActions>
            <Button
              type="button"
              variant="ghost"
              onClick={() => setTrashOpen(false)}
              disabled={trashBusy}
            >
              {t("common.cancel")}
            </Button>
            <Button
              type="button"
              variant="primary"
              disabled={trashBusy}
              loading={trashBusy}
              onClick={() => void confirmTrashOrphans()}
            >
              {t(
                orphansInRegistry
                  ? "debloat.startup.removeOrphansAction"
                  : "cleanup.moveToTrash",
              )}
            </Button>
          </DialogActions>
        </DialogShell>
      </Dialog.Root>
      <DeleteReviewDialog
        open={Boolean(removeExtTarget)}
        onOpenChange={(open) => {
          if (!open) {
            removeExtensionMutation.reset();
            setRemoveExtTarget(null);
          }
        }}
        title={
          removeExtTarget
            ? t("apps.extensionRemove", { name: removeExtTarget.name })
            : undefined
        }
        items={
          removeExtTarget?.path
            ? [
                {
                  key: removeExtTarget.id,
                  path: removeExtTarget.path,
                  display: removeExtTarget.name,
                  safety: "review",
                  size: "",
                },
              ]
            : []
        }
        totalBytes={0}
        error={
          removeExtensionMutation.isError
            ? errorMessage(removeExtensionMutation.error)
            : null
        }
        executing={removeExtensionMutation.isPending}
        onExecute={(mode) => {
          if (removeExtTarget?.path) {
            removeExtensionMutation.mutate({
              path: removeExtTarget.path,
              mode,
            });
          }
        }}
        executeLabel={(mode) =>
          mode === "permanent"
            ? t("cleanup.deletePermanently")
            : t("cleanup.moveToTrash")
        }
      />
      <CleanupResultDialog
        open={resultOpen}
        onOpenChange={(open) => {
          setResultOpen(open);
          if (!open) setResultBackup(null);
        }}
        summary={resultSummary}
        feedback={resultFeedback}
        details={
          resultBackup ? (
            <p className="result-note">
              {t("debloat.startup.orphansBackupNote")}
            </p>
          ) : null
        }
        actions={
          resultBackup ? (
            <Button type="button" onClick={() => revealBackup(resultBackup)}>
              {t("debloat.startup.orphansShowBackup")}
            </Button>
          ) : null
        }
      />
    </section>
  );
}
