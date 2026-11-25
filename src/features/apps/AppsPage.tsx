import {
  useCallback,
  useDeferredValue,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ArrowCounterClockwiseIcon,
  ArrowsClockwiseIcon,
  CaretDownIcon,
  EyeIcon,
  FolderOpenIcon,
  InfoIcon,
  LaptopIcon,
  MagnifyingGlassIcon,
  PackageIcon,
  ShieldCheckIcon,
  TrashIcon,
  WarningIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import Page from "@/app/Page";
import { api, isTauri } from "@/lib/api";
import { confirmDestructive } from "@/lib/confirm";
import { errorMessage } from "@/lib/errors";
import {
  cn,
  compactPath,
  formatBytes,
  formatCount,
  formatRelative,
  shortName,
} from "@/lib/format";
import { canQuickLook } from "@/lib/quickLook";
import { useAppStore } from "@/lib/store";
import type {
  AppActionMode,
  AppActionPlan,
  AppArtifact,
  AppArtifactKind,
  DeleteMode,
  InstalledAppRecord,
} from "@/lib/types";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useReturnFocus } from "@/lib/useReturnFocus";
import Button from "@/components/Button";
import DialogCloseButton from "@/components/DialogCloseButton";
import DialogHeader from "@/components/DialogHeader";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import Notice from "@/components/Notice";
import PageFooter from "@/components/PageFooter";
import PageHeader from "@/components/PageHeader";
import RetryAction from "@/components/RetryAction";
import SearchField from "@/components/SearchField";
import Select from "@/components/Select";
import Spinner from "@/components/Spinner";
import Tag from "@/components/Tag";
import Tooltip from "@/components/Tooltip";

type AppSort = "total" | "data" | "recent" | "name";
type AppFilter = "all" | "large" | "unused";

interface AppReviewRequest {
  app: InstalledAppRecord;
  mode: AppActionMode;
  selectedPathsB64: string[];
}

const EMPTY_SELECTION: ReadonlySet<string> = new Set<string>();
const EMPTY_ARTIFACTS: AppArtifact[] = [];
const ROW_HEIGHT = 78;
const LARGE_APP_BYTES = 500 * 1024 * 1024;
const UNUSED_SECONDS = 90 * 24 * 60 * 60;

const artifactKindOrder: AppArtifactKind[] = [
  "bundle",
  "support",
  "cache",
  "container",
  "preferences",
  "logs",
  "saved_state",
  "launch_agent",
  "other",
];

const artifactKindKey: Record<AppArtifactKind, string> = {
  bundle: "apps.kindBundle",
  support: "apps.kindSupport",
  cache: "apps.kindCache",
  container: "apps.kindContainer",
  preferences: "apps.kindPreferences",
  logs: "apps.kindLogs",
  saved_state: "apps.kindSavedState",
  launch_agent: "apps.kindLaunchAgent",
  other: "apps.kindOther",
};

const sourceKey: Record<string, string> = {
  homebrew_cask: "apps.sourceCask",
  win_installer: "apps.sourceWindows",
  msix: "apps.sourceMsix",
  flatpak: "apps.sourceFlatpak",
  snap: "apps.sourceSnap",
  desktop: "apps.sourceDesktop",
};

const filterKey: Record<AppFilter, string> = {
  all: "apps.filterAll",
  large: "apps.filterLarge",
  unused: "apps.filterUnused",
};

const sortOptions = (t: (key: string) => string) => [
  { value: "total", label: t("apps.sortTotal") },
  { value: "data", label: t("apps.sortData") },
  { value: "recent", label: t("apps.sortRecent") },
  { value: "name", label: t("apps.sortName") },
];

function lastUsedIso(lastUsed: number | null): string | null {
  return lastUsed && lastUsed > 0
    ? new Date(lastUsed * 1000).toISOString()
    : null;
}

function bundlePaths(app: InstalledAppRecord): Set<string> {
  return new Set(
    app.artifacts
      .filter((artifact) => artifact.kind === "bundle")
      .map((artifact) => artifact.path_b64),
  );
}

/**
 * Selected paths for one app action. Uninstall always carries the bundle so a
 * row can never be removed without the app itself; Reset never carries it.
 */
function pathsForMode(
  app: InstalledAppRecord,
  selection: ReadonlySet<string>,
  mode: AppActionMode,
): string[] {
  const bundles = bundlePaths(app);
  const paths = [...selection].filter(
    (pathB64) => mode === "uninstall" || !bundles.has(pathB64),
  );
  if (mode === "uninstall") {
    for (const pathB64 of bundles) {
      if (!paths.includes(pathB64)) paths.push(pathB64);
    }
  }
  return paths;
}

function AppIcon({
  appId,
  size = "md",
}: {
  appId: string;
  size?: "md" | "lg";
}) {
  const iconQuery = useQuery({
    queryKey: ["appIcon", appId],
    queryFn: () => api.appsIcon(appId, 64),
    enabled: isTauri() && Boolean(appId),
    staleTime: Number.POSITIVE_INFINITY,
    gcTime: 30 * 60_000,
    retry: false,
  });
  const src = iconQuery.data ?? null;
  return (
    <span
      className={cn(
        "apps-row-icon",
        size === "lg" && "is-lg",
        src && "has-image",
      )}
      aria-hidden="true"
    >
      {src ? (
        <img
          src={src}
          alt=""
          className="apps-row-icon-img"
          decoding="async"
          draggable={false}
        />
      ) : (
        <PackageIcon size={size === "lg" ? 20 : 18} />
      )}
    </span>
  );
}

function ArtifactRow({
  artifact,
  checked,
  locked,
  locale,
  revealLabel,
  showQuickLook,
  onToggle,
  onReveal,
  onQuickLook,
}: {
  artifact: AppArtifact;
  checked: boolean;
  locked: boolean;
  locale: string;
  revealLabel: string;
  showQuickLook: boolean;
  onToggle: (pathB64: string) => void;
  onReveal: (path: string) => void;
  onQuickLook: (path: string) => void;
}) {
  const { t } = useTranslation();
  const name = shortName(artifact.path);
  return (
    <div
      className={cn(
        "apps-artifact-row",
        artifact.safety === "risky" && "is-risky",
      )}
    >
      <label className="apps-artifact-check">
        <input
          type="checkbox"
          checked={locked || checked}
          disabled={locked}
          onChange={() => onToggle(artifact.path_b64)}
          aria-label={t("apps.selectArtifact", { name })}
        />
      </label>
      <div className="apps-artifact-copy">
        <Tooltip value={artifact.path}>
          <span
            className="cleanup-review-path apps-artifact-path"
            dir="ltr"
            tabIndex={0}
          >
            {compactPath(artifact.path, 64)}
          </span>
        </Tooltip>
        <span className="apps-artifact-marks">
          {artifact.safety === "risky" ? (
            <Tag tone="danger">{t("apps.safetyRisky")}</Tag>
          ) : artifact.safety === "review" ? (
            <Tag tone="warning">{t("apps.safetyReview")}</Tag>
          ) : null}
          {artifact.shared_with.length > 0 ? (
            <Tag tone="warning" className="apps-shared-tag">
              {t("apps.sharedWith", {
                names: artifact.shared_with.join(" · "),
              })}
            </Tag>
          ) : null}
        </span>
      </div>
      <span className="apps-artifact-size">
        {formatBytes(artifact.allocated, locale)}
      </span>
      <span className="apps-artifact-actions">
        <IconButton
          size="sm"
          label={`${revealLabel} — ${name}`}
          onClick={() => onReveal(artifact.path)}
        >
          <FolderOpenIcon />
        </IconButton>
        {showQuickLook ? (
          <IconButton
            size="sm"
            label={`${t("common.quickLook")} — ${name}`}
            onClick={() => onQuickLook(artifact.path)}
          >
            <EyeIcon />
          </IconButton>
        ) : null}
      </span>
    </div>
  );
}

function AppReviewDialog({
  request,
  onClose,
  onCompleted,
}: {
  request: AppReviewRequest | null;
  onClose: () => void;
  onCompleted: (appId: string) => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const toast = useAppStore((state) => state.toast);
  const queryClient = useQueryClient();
  const returnFocus = useReturnFocus();
  const [plan, setPlan] = useState<AppActionPlan | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [executeError, setExecuteError] = useState<string | null>(null);
  const [deleteMode, setDeleteMode] = useState<DeleteMode>("trash");
  const lastRequest = useRef<AppReviewRequest | null>(null);

  const planMutation = useMutation({
    mutationFn: (next: AppReviewRequest) =>
      api.appsPlan(next.app.id, next.mode, next.selectedPathsB64),
    onMutate: () => {
      setPlan(null);
      setPlanError(null);
      setExecuteError(null);
      setDeleteMode("trash");
    },
    onSuccess: (next) => setPlan(next),
    onError: (error) => setPlanError(errorMessage(error)),
  });

  const requestNext = planMutation.mutate;
  useEffect(() => {
    if (!request || lastRequest.current === request) return;
    lastRequest.current = request;
    requestNext(request);
  }, [request, requestNext]);

  const executeMutation = useMutation({
    mutationFn: () => api.appsExecute(plan!.token, deleteMode, true),
    onSuccess: (result) => {
      const uninstall = request?.mode !== "reset";
      const message = t(
        deleteMode === "permanent"
          ? "apps.resultPermanent"
          : "apps.resultTrash",
        {
          count: formatCount(result.removed, locale),
          size: formatBytes(result.bytes, locale),
        },
      );
      toast({
        title: t(uninstall ? "apps.uninstalled" : "apps.resetDone", {
          name: request?.app.name ?? "",
        }),
        message:
          result.failed > 0
            ? `${message} · ${t("cleanup.resultFailed", {
                count: result.failed,
              })}`
            : message,
        tone: "success",
      });
      if (request) onCompleted(request.app.id);
      void queryClient.invalidateQueries({ queryKey: ["apps"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
      setPlan(null);
      onClose();
    },
    onError: (error) => setExecuteError(errorMessage(error)),
  });

  const app = request?.app ?? null;
  const running = Boolean(app?.running);
  const size = formatBytes(plan?.total_allocated ?? 0, locale);
  const actionLabel = plan
    ? t(
        request?.mode === "reset"
          ? deleteMode === "permanent"
            ? "apps.executeResetPermanent"
            : "apps.executeReset"
          : deleteMode === "permanent"
            ? "apps.executeUninstallPermanent"
            : "apps.executeUninstall",
        { size },
      )
    : t(request?.mode === "reset" ? "apps.reset" : "apps.uninstall");
  const canConfirm = Boolean(
    plan && plan.items.length > 0 && !running && !executeMutation.isPending,
  );

  const requestExecute = async () => {
    if (!plan || !canConfirm) return;
    if (deleteMode === "permanent") {
      const returnFocusTarget =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      const confirmed = await confirmDestructive({
        title: t("cleanup.confirmPermanentTitle"),
        message: t("cleanup.confirmPermanentBody", {
          count: plan.items.length,
          size: formatBytes(plan.total_allocated, locale),
        }),
        okLabel: t("cleanup.deletePermanently"),
        cancelLabel: t("common.cancel"),
        tone: "danger",
        returnFocus: returnFocusTarget,
      });
      if (!confirmed) return;
    }
    executeMutation.mutate();
  };

  return (
    <Dialog.Root
      open={Boolean(request)}
      onOpenChange={(next) => {
        if (!next && !executeMutation.isPending) onClose();
      }}
    >
      {app ? (
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content
            className="dialog-content cleanup-dialog apps-review-dialog"
            {...returnFocus}
          >
            <DialogHeader
              title={t(
                request?.mode === "reset"
                  ? "apps.resetTitle"
                  : "apps.uninstallTitle",
                { name: app.name },
              )}
              description={t(
                request?.mode === "reset"
                  ? "apps.resetExplanation"
                  : "apps.uninstallExplanation",
              )}
              actions={<DialogCloseButton />}
            />
            <div className="dialog-body apps-review-body">
              <div className="cleanup-review-summary apps-review-summary">
                <div className="apps-review-identity">
                  <AppIcon appId={app.id} size="lg" />
                  <div>
                    <span className="field-label">{t("apps.appDetails")}</span>
                    <strong dir="auto">{app.name}</strong>
                    <small>
                      {app.version
                        ? t("apps.versionLabel", { version: app.version })
                        : t("apps.versionUnknown")}
                    </small>
                  </div>
                </div>
                <div>
                  <span className="field-label">
                    {t("apps.installPathLabel")}
                  </span>
                  <Tooltip value={app.install_path}>
                    <span
                      className="cleanup-review-path apps-review-install-path"
                      dir="ltr"
                      tabIndex={0}
                    >
                      {compactPath(app.install_path, 42)}
                    </span>
                  </Tooltip>
                </div>
              </div>

              {running ? (
                <Notice variant="inline" tone="warning" icon={WarningIcon}>
                  {t("apps.runningBlocked", { name: app.name })}
                </Notice>
              ) : null}

              {planError ? (
                <div className="apps-review-error" role="alert">
                  <p className="form-error">{t("apps.planFailed")}</p>
                  <small>{planError}</small>
                  <RetryAction
                    label={t("common.retry")}
                    onClick={() => request && requestNext(request)}
                  />
                </div>
              ) : plan ? (
                <>
                  <p className="cleanup-review-ledger">
                    <ShieldCheckIcon size={14} aria-hidden="true" />
                    <span>
                      {t(
                        plan.items.length === 1
                          ? "cleanup.ledgerOne"
                          : "cleanup.ledgerMany",
                        {
                          count: formatCount(plan.items.length, locale),
                          size: formatBytes(plan.total_allocated, locale),
                          mode:
                            deleteMode === "permanent"
                              ? t("cleanup.deletePermanently")
                              : t("cleanup.moveToTrash"),
                        },
                      )}
                    </span>
                  </p>
                  <div className="cleanup-review-list apps-review-list">
                    {plan.items.map((item) => (
                      <div
                        className="cleanup-review-row"
                        key={item.path_b64 || item.path}
                      >
                        <span
                          className={cn("safety-dot", item.safety)}
                          aria-hidden="true"
                        />
                        <span
                          className="cleanup-review-path"
                          dir="ltr"
                          tabIndex={0}
                        >
                          {item.path}
                        </span>
                        <span className="apps-review-item-kind">
                          {t(artifactKindKey[item.kind])}
                        </span>
                        <span>{formatBytes(item.allocated, locale)}</span>
                      </div>
                    ))}
                  </div>
                  {plan.warnings.map((warning) => (
                    <p className="cleanup-warning" key={warning}>
                      <WarningIcon size={14} aria-hidden="true" /> {warning}
                    </p>
                  ))}
                  <div className="cleanup-mode">
                    <span className="field-label">{t("cleanup.mode")}</span>
                    <div
                      className="segmented wide"
                      role="group"
                      aria-label={t("cleanup.mode")}
                    >
                      <button
                        type="button"
                        className={deleteMode === "trash" ? "is-active" : ""}
                        aria-pressed={deleteMode === "trash"}
                        onClick={() => setDeleteMode("trash")}
                      >
                        <TrashIcon size={13} aria-hidden="true" />{" "}
                        {t("cleanup.moveToTrash")}
                      </button>
                      <button
                        type="button"
                        className={
                          deleteMode === "permanent" ? "is-active danger" : ""
                        }
                        aria-pressed={deleteMode === "permanent"}
                        onClick={() => setDeleteMode("permanent")}
                      >
                        {t("cleanup.deletePermanently")}
                      </button>
                    </div>
                  </div>
                  {deleteMode === "permanent" ? (
                    <div className="permanent-warning">
                      <WarningIcon size={16} aria-hidden="true" />
                      <div>
                        <strong>{t("cleanup.permanentWarning")}</strong>
                      </div>
                    </div>
                  ) : null}
                </>
              ) : (
                <div className="cleanup-loading">
                  <Spinner size={18} /> {t("apps.planProgress")}
                </div>
              )}

              {executeError ? (
                <p className="form-error" role="alert">
                  {executeError}
                </p>
              ) : null}
            </div>
            <div className="dialog-actions">
              <Dialog.Close asChild>
                <Button type="button" variant="ghost">
                  {t("common.cancel")}
                </Button>
              </Dialog.Close>
              <Button
                variant={deleteMode === "permanent" ? "danger" : "primary"}
                disabled={!canConfirm}
                loading={executeMutation.isPending}
                icon={
                  request?.mode === "reset" ? (
                    <ArrowCounterClockwiseIcon size={15} />
                  ) : (
                    <TrashIcon size={15} />
                  )
                }
                onClick={() => void requestExecute()}
              >
                {actionLabel}
              </Button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      ) : null}
    </Dialog.Root>
  );
}

function AppsContent() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const toast = useAppStore((state) => state.toast);
  const queryClient = useQueryClient();
  const [search, setSearch] = useState("");
  const deferredSearch = useDeferredValue(search);
  const [sort, setSort] = useState<AppSort>("total");
  const [filter, setFilter] = useState<AppFilter>("all");
  const [expandedId, setExpandedId] = useState<string | null>(null);
  const [selectedByApp, setSelectedByApp] = useState<
    Record<string, Set<string>>
  >({});
  const [review, setReview] = useState<AppReviewRequest | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const forceNextFetch = useRef(false);
  const revealLabel = useRevealLabel();
  const quickLookVisible = canQuickLook();

  const appsQuery = useQuery({
    queryKey: ["apps"],
    queryFn: () => {
      const force = forceNextFetch.current;
      forceNextFetch.current = false;
      return api.appsList(force);
    },
    staleTime: 60_000,
  });

  const refresh = useMutation({
    mutationFn: () => api.appsList(true),
    onSuccess: (next) => {
      queryClient.setQueryData(["apps"], next);
      toast({ title: t("apps.refreshed"), tone: "success" });
    },
    onError: (error) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      }),
  });

  const apps = useMemo(() => appsQuery.data ?? [], [appsQuery.data]);
  const anySizing = useMemo(
    () => apps.some((app) => Boolean(app.sizes_pending)),
    [apps],
  );

  useEffect(() => {
    if (!appsQuery.data) return;
    setSelectedByApp((current) => {
      let changed = false;
      const next = { ...current };
      for (const entry of appsQuery.data) {
        if (next[entry.id]) continue;
        next[entry.id] = new Set(
          entry.artifacts
            .filter((artifact) => artifact.default_selected)
            .map((artifact) => artifact.path_b64),
        );
        changed = true;
      }
      return changed ? next : current;
    });
  }, [appsQuery.data]);

  const normalizedQuery = deferredSearch.trim().toLowerCase();
  const visibleApps = useMemo(() => {
    const now = Date.now() / 1000;
    const filtered = apps.filter((app) => {
      if (
        normalizedQuery &&
        !`${app.name} ${app.publisher ?? ""} ${app.id}`
          .toLowerCase()
          .includes(normalizedQuery)
      ) {
        return false;
      }
      if (filter === "large" && app.total_bytes <= LARGE_APP_BYTES) {
        return false;
      }
      if (
        filter === "unused" &&
        (!app.last_used ||
          app.last_used <= 0 ||
          now - app.last_used <= UNUSED_SECONDS)
      ) {
        return false;
      }
      return true;
    });
    const lastUsed = (app: InstalledAppRecord) =>
      app.last_used && app.last_used > 0
        ? app.last_used
        : Number.POSITIVE_INFINITY;
    return filtered.sort((left, right) => {
      if (sort === "name") return left.name.localeCompare(right.name, locale);
      if (sort === "data") return right.data_bytes - left.data_bytes;
      if (sort === "recent") return lastUsed(left) - lastUsed(right);
      return right.total_bytes - left.total_bytes;
    });
  }, [apps, filter, locale, normalizedQuery, sort]);

  // TanStack Virtual owns its subscriptions; the compiler cannot memoize its
  // return value, and this component does not rely on that.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: visibleApps.length,
    getScrollElement: () => listRef.current,
    estimateSize: () => ROW_HEIGHT,
    overscan: 8,
    getItemKey: (index) => visibleApps[index]?.id ?? index,
    measureElement: (element) =>
      element.getBoundingClientRect().height || ROW_HEIGHT,
  });

  useEffect(() => {
    virtualizer.scrollToOffset(0);
  }, [filter, normalizedQuery, sort, virtualizer]);

  useEffect(() => {
    if (!expandedId) return;
    if (!visibleApps.some((app) => app.id === expandedId)) setExpandedId(null);
  }, [expandedId, visibleApps]);

  const totalBytes = useMemo(
    () => apps.reduce((sum, app) => sum + app.total_bytes, 0),
    [apps],
  );

  const expandedApp = useMemo(
    () => apps.find((app) => app.id === expandedId) ?? null,
    [apps, expandedId],
  );

  const expandedSelection =
    (expandedApp && selectedByApp[expandedApp.id]) || EMPTY_SELECTION;
  const expandedArtifacts = expandedApp?.artifacts ?? EMPTY_ARTIFACTS;
  const selectedArtifacts = expandedArtifacts.filter((artifact) =>
    expandedSelection.has(artifact.path_b64),
  );
  const selectedBytes = selectedArtifacts.reduce(
    (sum, artifact) => sum + artifact.allocated,
    0,
  );

  const groups = useMemo(
    () =>
      artifactKindOrder
        .map((kind) => ({
          kind,
          artifacts: expandedArtifacts.filter(
            (artifact) => artifact.kind === kind,
          ),
        }))
        .filter((group) => group.artifacts.length > 0),
    [expandedArtifacts],
  );

  const toggleExpanded = useCallback((appId: string) => {
    setExpandedId((current) => (current === appId ? null : appId));
  }, []);

  const toggleArtifact = useCallback((appId: string, pathB64: string) => {
    setSelectedByApp((current) => {
      const selection = new Set(current[appId] ?? []);
      if (selection.has(pathB64)) selection.delete(pathB64);
      else selection.add(pathB64);
      return { ...current, [appId]: selection };
    });
  }, []);

  const revealArtifact = useCallback(
    (path: string) => {
      void api.revealPath(path).catch((error: unknown) =>
        toast({
          title: t("errors.generic"),
          message: errorMessage(error),
          tone: "danger",
        }),
      );
    },
    [t, toast],
  );

  const quickLookArtifact = useCallback(
    (path: string) => {
      void api.quickLook([path], 0).catch((error: unknown) =>
        toast({
          title: t("errors.generic"),
          message: errorMessage(error),
          tone: "danger",
        }),
      );
    },
    [t, toast],
  );

  const openReview = useCallback(
    (app: InstalledAppRecord, mode: AppActionMode) => {
      if (app.running || app.protected) return;
      const selection = selectedByApp[app.id] ?? EMPTY_SELECTION;
      setReview({
        app,
        mode,
        selectedPathsB64: pathsForMode(app, selection, mode),
      });
    },
    [selectedByApp],
  );

  const handleCompleted = useCallback((appId: string) => {
    forceNextFetch.current = true;
    setSelectedByApp((current) => {
      if (!(appId in current)) return current;
      const next = { ...current };
      delete next[appId];
      return next;
    });
    setExpandedId((current) => (current === appId ? null : current));
  }, []);

  if (appsQuery.isPending) {
    return <div className="apps-view" aria-busy="true" />;
  }

  if (appsQuery.isError && !appsQuery.data) {
    return (
      <div className="apps-view">
        <EmptyState
          size="large"
          icon={WarningIcon}
          title={t("apps.errorTitle")}
          body={t("apps.errorBody")}
          detail={errorMessage(appsQuery.error)}
          action={{
            label: t("common.retry"),
            primary: true,
            onClick: () => refresh.mutate(),
          }}
        />
      </div>
    );
  }

  if (apps.length === 0) {
    return (
      <div className="apps-view">
        <EmptyState
          size="large"
          icon={PackageIcon}
          title={t("apps.emptyTitle")}
          body={t("apps.emptyBody")}
          action={{
            label: t("apps.refresh"),
            primary: true,
            onClick: () => refresh.mutate(),
          }}
        />
      </div>
    );
  }

  return (
    <div className="apps-view">
      <section className="apps-panel" aria-label={t("apps.title")}>
        <div className="apps-toolbar">
          <SearchField
            containerClassName="cleanup-search"
            value={search}
            onChange={setSearch}
            placeholder={t("apps.searchPlaceholder")}
            label={t("apps.searchLabel")}
            clearLabel={t("common.clear")}
          />
          <div
            className="segmented apps-filters"
            role="group"
            aria-label={t("apps.filterLabel")}
          >
            {(["all", "large", "unused"] as AppFilter[]).map((value) => (
              <button
                key={value}
                type="button"
                data-apps-filter={value}
                className={filter === value ? "is-active" : ""}
                aria-pressed={filter === value}
                onClick={() => setFilter(value)}
              >
                {t(filterKey[value])}
              </button>
            ))}
          </div>
          <div className="apps-sort">
            <span className="field-label">{t("apps.sortLabel")}</span>
            <Select
              aria-label={t("apps.sortLabel")}
              value={sort}
              onValueChange={(value) => setSort(value as AppSort)}
              options={sortOptions(t)}
            />
          </div>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            disabled={refresh.isPending}
            loading={refresh.isPending}
            icon={<ArrowsClockwiseIcon size={13} />}
            onClick={() => refresh.mutate()}
          >
            {t("apps.refresh")}
          </Button>
        </div>
        <p className="apps-summary">
          <span>
            {t("apps.summary", {
              count: formatCount(apps.length, locale),
              size: formatBytes(totalBytes, locale),
            })}
          </span>
          {anySizing ? (
            <span className="apps-summary-measuring">
              <Spinner size={12} />
              <span>{t("apps.measuring")}</span>
            </span>
          ) : null}
        </p>

        {appsQuery.isRefetchError ? (
          <Notice
            variant="inline"
            tone="warning"
            icon={WarningIcon}
            title={t("apps.staleTitle")}
            className="apps-stale"
            actions={
              <RetryAction
                label={t("common.retry")}
                onClick={() => refresh.mutate()}
                loading={refresh.isPending}
              />
            }
          >
            {t("apps.staleBody")}
          </Notice>
        ) : null}

        {visibleApps.length === 0 ? (
          <div className="apps-list-empty">
            <EmptyState
              icon={MagnifyingGlassIcon}
              title={t("apps.noMatches")}
              action={{
                label: t("apps.clearFilters"),
                onClick: () => {
                  setSearch("");
                  setFilter("all");
                },
              }}
            />
          </div>
        ) : (
          <div
            className="apps-list"
            role="list"
            aria-label={t("apps.title")}
            ref={listRef}
          >
            <div
              className="apps-list-inner"
              style={{ blockSize: `${virtualizer.getTotalSize()}px` }}
            >
              {virtualizer.getVirtualItems().map((row) => {
                const app = visibleApps[row.index];
                if (!app) return null;
                const expanded = app.id === expandedId;
                const selection = selectedByApp[app.id] ?? EMPTY_SELECTION;
                const lastUsed = lastUsedIso(app.last_used);
                const sourceLabel =
                  app.source !== "app_bundle"
                    ? t(sourceKey[app.source] ?? "apps.sourceOther")
                    : null;
                const blockedReasons: string[] = [];
                if (app.running)
                  blockedReasons.push(
                    t("apps.runningBlocked", { name: app.name }),
                  );
                if (app.protected)
                  blockedReasons.push(t("apps.protectedBlocked"));
                const blocked = blockedReasons.length > 0;
                const blockedId = `apps-blocked-${app.id}`;
                const total = Math.max(app.total_bytes, 1);
                const sizePendingOnly =
                  Boolean(app.sizes_pending) && app.total_bytes === 0;
                return (
                  <div
                    key={row.key}
                    className="apps-row-slot"
                    role="listitem"
                    data-app-id={app.id}
                    aria-posinset={row.index + 1}
                    aria-setsize={visibleApps.length}
                    ref={virtualizer.measureElement}
                    data-index={row.index}
                    style={{ transform: `translateY(${row.start}px)` }}
                  >
                    <div>
                      <div
                        className={cn("apps-row", expanded && "is-expanded")}
                      >
                        <button
                          type="button"
                          className="apps-row-main"
                          aria-expanded={expanded}
                          aria-controls={`apps-files-${app.id}`}
                          aria-label={t(
                            expanded ? "apps.collapseRow" : "apps.expandRow",
                            { name: app.name },
                          )}
                          onClick={() => toggleExpanded(app.id)}
                        >
                          <AppIcon appId={app.id} />
                          <span className="apps-row-identity">
                            <span className="apps-row-title">
                              <span className="apps-row-name" dir="auto">
                                {app.name}
                              </span>
                              {app.version ? (
                                <span className="apps-row-version">
                                  {app.version}
                                </span>
                              ) : null}
                              {sourceLabel ? (
                                <Tag tone="quiet">{sourceLabel}</Tag>
                              ) : null}
                              {app.running ? (
                                <Tag tone="warning">{t("apps.running")}</Tag>
                              ) : null}
                              {app.protected ? (
                                <Tag tone="danger">{t("apps.protected")}</Tag>
                              ) : null}
                            </span>
                            <span className="apps-row-meta">
                              {app.publisher ? (
                                <span className="apps-row-publisher" dir="auto">
                                  {app.publisher}
                                </span>
                              ) : null}
                              <span className="apps-row-id" dir="ltr">
                                {app.id}
                              </span>
                              <span>
                                {lastUsed
                                  ? t("apps.lastUsed", {
                                      when: formatRelative(lastUsed, locale),
                                    })
                                  : t("apps.neverUsed")}
                              </span>
                            </span>
                          </span>
                          <span className="apps-row-footprint">
                            <span className="apps-row-total">
                              {sizePendingOnly
                                ? "—"
                                : formatBytes(app.total_bytes, locale)}
                            </span>
                            <span className="apps-stack-bar" aria-hidden="true">
                              <span
                                className="apps-stack-app"
                                style={{
                                  inlineSize: sizePendingOnly
                                    ? "0%"
                                    : `${Math.round((app.bundle_bytes / total) * 100)}%`,
                                }}
                              />
                              <span
                                className="apps-stack-data"
                                style={{
                                  inlineSize: sizePendingOnly
                                    ? "0%"
                                    : `${Math.round((app.data_bytes / total) * 100)}%`,
                                }}
                              />
                            </span>
                            <span className="apps-row-split">
                              {sizePendingOnly
                                ? t("apps.measuring")
                                : t("apps.footprintSplit", {
                                    app: formatBytes(app.bundle_bytes, locale),
                                    data: formatBytes(app.data_bytes, locale),
                                  })}
                            </span>
                          </span>
                          <CaretDownIcon
                            size={15}
                            className={cn(
                              "apps-row-chevron",
                              expanded && "is-open",
                            )}
                            aria-hidden="true"
                          />
                        </button>
                        <div className="apps-row-actions">
                          <Button
                            size="sm"
                            variant="ghost"
                            icon={<ArrowCounterClockwiseIcon size={13} />}
                            disabled={blocked}
                            aria-describedby={blocked ? blockedId : undefined}
                            onClick={() => openReview(app, "reset")}
                          >
                            {t("apps.reset")}
                          </Button>
                          <Button
                            size="sm"
                            variant="danger-ghost"
                            icon={<TrashIcon size={13} />}
                            disabled={blocked}
                            aria-describedby={blocked ? blockedId : undefined}
                            onClick={() => openReview(app, "uninstall")}
                          >
                            {t("apps.uninstall")}
                          </Button>
                        </div>
                        {blocked ? (
                          <p className="apps-row-blocked" id={blockedId}>
                            {blockedReasons.join(" ")}
                          </p>
                        ) : null}
                      </div>
                      {expanded ? (
                        <div
                          className="apps-drawer"
                          id={`apps-files-${app.id}`}
                        >
                          {groups.length === 0 ? (
                            <p className="apps-drawer-note">
                              {t("apps.noArtifacts")}
                            </p>
                          ) : (
                            groups.map((group) => (
                              <section
                                className="apps-artifact-group"
                                key={group.kind}
                                aria-label={t(artifactKindKey[group.kind])}
                              >
                                <header className="apps-artifact-group-head">
                                  <span className="micro-label">
                                    {t(artifactKindKey[group.kind])}
                                  </span>
                                  <span className="apps-artifact-group-size">
                                    {formatBytes(
                                      group.artifacts.reduce(
                                        (sum, artifact) =>
                                          sum + artifact.allocated,
                                        0,
                                      ),
                                      locale,
                                    )}
                                  </span>
                                </header>
                                {group.artifacts.map((artifact) => (
                                  <ArtifactRow
                                    key={`${artifact.kind}-${artifact.path_b64}`}
                                    artifact={artifact}
                                    checked={selection.has(artifact.path_b64)}
                                    locked={artifact.kind === "bundle"}
                                    locale={locale}
                                    revealLabel={revealLabel}
                                    showQuickLook={quickLookVisible}
                                    onToggle={(pathB64) =>
                                      toggleArtifact(app.id, pathB64)
                                    }
                                    onReveal={revealArtifact}
                                    onQuickLook={quickLookArtifact}
                                  />
                                ))}
                              </section>
                            ))
                          )}
                          {app.artifacts.some(
                            (artifact) => artifact.kind === "bundle",
                          ) ? (
                            <p className="apps-drawer-note">
                              <InfoIcon size={12} aria-hidden="true" />{" "}
                              {t("apps.bundleLocked")}
                            </p>
                          ) : null}
                        </div>
                      ) : null}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        )}

        <div className="apps-footer">
          {expandedApp ? (
            <>
              <span className="apps-footer-figure">
                <strong>{formatBytes(selectedBytes, locale)}</strong>
                <small>
                  {t("apps.footerSelected", {
                    count: formatCount(selectedArtifacts.length, locale),
                  })}
                </small>
              </span>
              <span className="apps-footer-hint">
                {selectedArtifacts.length === 0 ? (
                  t("apps.footerHint")
                ) : (
                  <span dir="auto">{expandedApp.name}</span>
                )}
              </span>
            </>
          ) : (
            <span className="apps-footer-hint">{t("apps.footerIdle")}</span>
          )}
        </div>
      </section>

      <AppReviewDialog
        request={review}
        onClose={() => setReview(null)}
        onCompleted={handleCompleted}
      />
    </div>
  );
}

export default function AppsPage() {
  const { t } = useTranslation();
  const desktop = isTauri();
  return (
    <Page
      className="apps-page"
      mode="fill"
      header={
        <PageHeader title={t("apps.title")} subtitle={t("apps.subtitle")} />
      }
    >
      {desktop ? (
        <AppsContent />
      ) : (
        <div className="apps-view">
          <EmptyState
            size="large"
            icon={LaptopIcon}
            title={t("errors.notTauri")}
            body={t("errors.notTauriBody")}
          />
        </div>
      )}
      {desktop ? (
        <PageFooter icon={ShieldCheckIcon} note={t("apps.safetyShort")} />
      ) : null}
    </Page>
  );
}
