import {
  Fragment,
  memo,
  useCallback,
  useDeferredValue,
  useEffect,
  useLayoutEffect,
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
  EyeIcon,
  FolderOpenIcon,
  InfoIcon,
  PowerIcon,
  SortAscendingIcon,
  TrashIcon,
  WarningIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import Page from "@/app/Page";
import { orphanedLeftoversQuery } from "./orphanedLeftoversQuery";
import { api, isTauri } from "@/lib/api";
import { confirmDestructive } from "@/lib/confirm";
import { errorMessage } from "@/lib/errors";
import { useFeedback, type FeedbackItem } from "@/lib/feedback";
import {
  cn,
  compactPath,
  formatBytes,
  formatCount,
  formatRelative,
  parentPath,
  shortName,
} from "@/lib/format";
import { canQuickLook } from "@/lib/quickLook";
import { useAppStore } from "@/lib/store";
import { useHeldValue } from "@/lib/useHeldValue";
import { useRowFeedback } from "@/lib/useRowFeedback";
import type {
  AppActionMode,
  AppActionPlan,
  AppArtifact,
  AppArtifactKind,
  DeleteMode,
  InstalledAppRecord,
} from "@/lib/types";
import { useRevealLabel } from "@/lib/useNativeLabels";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import CleanupResultDialog, {
  type CleanupResultSummary,
} from "@/components/CleanupResultDialog";
import SelectionBar, { SelectionSummary } from "@/components/SelectionBar";
import Checkbox from "@/components/Checkbox";
import Collapse from "@/components/Collapse";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import LoadingState from "@/components/LoadingState";
import Notice from "@/components/Notice";
import PageHeader from "@/components/PageHeader";
import RetryAction from "@/components/RetryAction";
import RowFeedback from "@/components/RowFeedback";
import SearchField from "@/components/SearchField";
import SectionFeedback from "@/components/SectionFeedback";
import Select from "@/components/Select";
import Spinner from "@/components/Spinner";
import Tag from "@/components/Tag";
import DialogShell from "@/components/DialogShell";
import DialogActions from "@/components/DialogActions";
import SegmentedControl from "@/components/SegmentedControl";
import {
  AppSpaceToolsDialog,
  OrphanedLeftoversView,
} from "./AppMaintenanceViews";
import AppIcon from "./AppIcon";
import InlineLoading from "@/components/InlineLoading";
import {
  DeleteModeField,
  ReviewError,
  ReviewLedger,
  ReviewList,
  ReviewPath,
  ReviewRow,
  ReviewSummary,
  ReviewWarning,
} from "@/components/Review";
import { DisclosureChevron } from "@/components/Disclosure";
import Toolbar, { ToolbarSkeleton } from "@/components/Toolbar";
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
/** A collapsed row as laid out; rows are still measured, this only seeds them. */
const ROW_HEIGHT = 60;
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
  "user_data",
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
  user_data: "apps.kindUserData",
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

function artifactGroups(artifacts: AppArtifact[]) {
  return artifactKindOrder
    .map((kind) => ({
      kind,
      artifacts: artifacts.filter((artifact) => artifact.kind === kind),
    }))
    .filter((group) => group.artifacts.length > 0);
}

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

function effectiveSelection(
  app: InstalledAppRecord,
  selection: ReadonlySet<string>,
): ReadonlySet<string> {
  if (selection.size > 0) return selection;
  return new Set(
    app.artifacts
      .filter((artifact) => artifact.default_selected)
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
  const active = effectiveSelection(app, selection);
  const paths = [...active].filter(
    (pathB64) => mode === "uninstall" || !bundles.has(pathB64),
  );
  if (mode === "uninstall") {
    for (const pathB64 of bundles) {
      if (!paths.includes(pathB64)) paths.push(pathB64);
    }
  }
  return paths;
}

function SelectedAppsSummary({
  apps,
  locale,
}: {
  apps: InstalledAppRecord[];
  locale: string;
}) {
  return (
    <SelectionSummary
      locale={locale}
      items={apps.map((app) => ({
        id: app.id,
        name: app.name,
        icon: <AppIcon appId={app.id} size="sm" />,
      }))}
    />
  );
}

interface BatchReviewEntry {
  app: InstalledAppRecord;
  artifacts: AppArtifact[];
  bytes: number;
  bundleBytes: number;
  dataBytes: number;
}

function selectedArtifactsForUninstall(
  app: InstalledAppRecord,
  selection: ReadonlySet<string>,
): AppArtifact[] {
  const included = new Set(pathsForMode(app, selection, "uninstall"));
  return app.artifacts.filter((artifact) => included.has(artifact.path_b64));
}

function buildBatchEntry(
  app: InstalledAppRecord,
  selection: ReadonlySet<string>,
): BatchReviewEntry {
  const artifacts = selectedArtifactsForUninstall(app, selection);
  if (artifacts.length === 0) {
    return {
      app,
      artifacts,
      bytes: app.total_bytes,
      bundleBytes: app.bundle_bytes,
      dataBytes: app.data_bytes,
    };
  }
  let bundleBytes = 0;
  let dataBytes = 0;
  for (const artifact of artifacts) {
    if (artifact.kind === "bundle") bundleBytes += artifact.allocated;
    else dataBytes += artifact.allocated;
  }
  return {
    app,
    artifacts,
    bytes: bundleBytes + dataBytes,
    bundleBytes,
    dataBytes,
  };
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
  onReveal: (path: string, pathB64: string) => void;
  onQuickLook: (path: string, pathB64: string) => void;
}) {
  const { t } = useTranslation();
  const name = shortName(artifact.path);
  const grouped = (artifact.members?.length ?? 0) > 0;
  const location = grouped ? parentPath(artifact.path) : artifact.path;
  return (
    <div
      className={cn(
        "apps-artifact-row",
        artifact.safety === "risky" && "is-risky",
        !locked && "is-toggleable",
      )}
      onClick={(event) => {
        if (locked) return;
        if ((event.target as Element).closest("button, input, label, a")) {
          return;
        }
        onToggle(artifact.path_b64);
      }}
    >
      <label className="apps-artifact-check">
        <Checkbox
          checked={checked}
          disabled={locked}
          onChange={() => onToggle(artifact.path_b64)}
          aria-label={t("apps.selectArtifact", { name })}
        />
      </label>
      <div className="apps-artifact-copy">
        <ReviewPath
          tooltip={false}
          className="apps-artifact-path"
          path={artifact.path}
          display={compactPath(artifact.path, 64)}
        />
        <span className="apps-artifact-marks">
          {artifact.safety === "risky" ? (
            <Tag tone="danger">{t("apps.safetyRisky")}</Tag>
          ) : !artifact.default_selected &&
            artifact.shared_with.length === 0 ? (
            <Tag tone="quiet">{t("apps.possibleMatch")}</Tag>
          ) : null}
          {artifact.shared_with.length > 0 ? (
            <Tag tone="warning" className="apps-shared-tag">
              {t("apps.sharedWith", {
                names: artifact.shared_with.join(" · "),
              })}
            </Tag>
          ) : null}
          {grouped ? (
            <Tag tone="quiet">
              {t("apps.groupCount", { count: artifact.members?.length })}
            </Tag>
          ) : null}
        </span>
      </div>
      <span className="apps-artifact-actions">
        <IconButton
          size="sm"
          label={`${revealLabel} — ${name}`}
          onClick={() => onReveal(location, artifact.path_b64)}
        >
          <FolderOpenIcon />
        </IconButton>
        {showQuickLook && !grouped ? (
          <IconButton
            size="sm"
            label={`${t("common.quickLook")} — ${name}`}
            onClick={() => onQuickLook(artifact.path, artifact.path_b64)}
          >
            <EyeIcon />
          </IconButton>
        ) : null}
      </span>
      <span className="apps-artifact-size">
        {artifact.unmeasured
          ? t("apps.notMeasured")
          : formatBytes(artifact.allocated, locale)}
      </span>
    </div>
  );
}

function AppReviewDialog({
  request,
  totalInventoryBytes,
  onClose,
  onCompleted,
  onResult,
}: {
  request: AppReviewRequest | null;
  totalInventoryBytes: number;
  onClose: () => void;
  onCompleted: (appId: string) => void;
  onResult: (summary: CleanupResultSummary) => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const defaultDeleteMode = useAppStore((state) => state.deleteMode);
  const queryClient = useQueryClient();
  const [planState, setPlanState] = useState<{
    request: AppReviewRequest;
    plan: AppActionPlan;
  } | null>(null);
  const plan =
    request && planState?.request === request ? planState.plan : null;
  const shownRequest = useHeldValue(Boolean(request), request);
  const shownPlan = useHeldValue(Boolean(request), plan);
  const [planError, setPlanError] = useState<string | null>(null);
  const [executeError, setExecuteError] = useState<string | null>(null);
  const [deleteMode, setDeleteMode] = useState<DeleteMode>(defaultDeleteMode);
  const lastRequest = useRef<AppReviewRequest | null>(null);

  const planMutation = useMutation({
    mutationFn: (next: AppReviewRequest) =>
      api.appsPlan(next.app.id, next.mode, next.selectedPathsB64),
    onMutate: () => {
      setPlanState(null);
      setPlanError(null);
      setExecuteError(null);
      setDeleteMode(defaultDeleteMode);
    },
    onSuccess: (next, variables) =>
      setPlanState({ request: variables, plan: next }),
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
    onMutate: () => {
      void api.setBusy?.("apps-execute", true)?.catch(() => {});
    },
    onSettled: () => {
      void api.setBusy?.("apps-execute", false)?.catch(() => {});
    },
    onSuccess: (result) => {
      const uninstall = request?.mode !== "reset";
      if (request) onCompleted(request.app.id);
      void queryClient.invalidateQueries({ queryKey: ["apps"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
      setPlanState(null);
      onClose();
      onResult({
        title: t(uninstall ? "apps.uninstalled" : "apps.resetDone", {
          name: request?.app.name ?? "",
        }),
        removed: result.removed,
        failed: result.failed,
        bytes: result.bytes,
        beforeBytes: totalInventoryBytes,
        mode: deleteMode,
        errors: result.errors,
      });
    },
    onError: (error) => setExecuteError(errorMessage(error)),
  });

  const caskMutation = useMutation({
    mutationFn: () => api.appsUninstallCask(request!.app.id),
    onMutate: () => {
      setExecuteError(null);
      void api.setBusy?.("apps-cask", true)?.catch(() => {});
    },
    onSettled: () => {
      void api.setBusy?.("apps-cask", false)?.catch(() => {});
    },
    onSuccess: () => {
      if (request) onCompleted(request.app.id);
      void queryClient.invalidateQueries({ queryKey: ["apps"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
      setPlanState(null);
      onClose();
      onResult({
        title: t("apps.uninstalled", { name: request?.app.name ?? "" }),
        description: request?.app.cask_name
          ? `brew uninstall --cask ${request.app.cask_name}`
          : undefined,
        removed: 1,
        failed: 0,
        bytes: request?.app.total_bytes ?? 0,
        beforeBytes: totalInventoryBytes,
        mode: "permanent",
        showTrash: false,
      });
    },
    onError: (error) => setExecuteError(errorMessage(error)),
  });

  const app = shownRequest?.app ?? null;
  const running = Boolean(app?.running);
  const size = formatBytes(shownPlan?.total_allocated ?? 0, locale);
  const actionLabel = shownPlan
    ? t(
        shownRequest?.mode === "reset"
          ? deleteMode === "permanent"
            ? "apps.executeResetPermanent"
            : "apps.executeReset"
          : deleteMode === "permanent"
            ? "apps.executeUninstallPermanent"
            : "apps.executeUninstall",
        { size },
      )
    : t(shownRequest?.mode === "reset" ? "apps.reset" : "apps.uninstall");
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

  const requestCaskUninstall = async () => {
    if (
      !app?.cask_name ||
      running ||
      executeMutation.isPending ||
      caskMutation.isPending
    ) {
      return;
    }
    const returnFocusTarget =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    const confirmed = await confirmDestructive({
      title: t("apps.confirmCaskTitle"),
      message: t("apps.confirmCaskBody", {
        name: app.name,
        cask: app.cask_name,
      }),
      okLabel: t("apps.uninstallCask"),
      cancelLabel: t("common.cancel"),
      tone: "danger",
      returnFocus: returnFocusTarget,
    });
    if (!confirmed) return;
    caskMutation.mutate();
  };

  const reviewBusy = executeMutation.isPending || caskMutation.isPending;

  return (
    <Dialog.Root
      open={Boolean(request)}
      onOpenChange={(next) => {
        if (!next && !reviewBusy) onClose();
      }}
    >
      <DialogShell
        title={
          app
            ? t(
                shownRequest?.mode === "reset"
                  ? "apps.resetTitle"
                  : "apps.uninstallTitle",
                { name: app.name },
              )
            : undefined
        }
        description={
          app
            ? t(
                shownRequest?.mode === "reset"
                  ? "apps.resetExplanation"
                  : "apps.uninstallExplanation",
              )
            : undefined
        }
        className="cleanup-dialog apps-review-dialog"
        busy={reviewBusy}
      >
        {app ? (
          <>
            <div className="dialog-body review-dialog-body">
              <ReviewSummary
                visual={<AppIcon appId={app.id} size="lg" />}
                title={<span dir="auto">{app.name}</span>}
                subtitle={
                  app.version
                    ? t("apps.versionLabel", { version: app.version })
                    : t("apps.versionUnknown")
                }
                trailingLabel={t("apps.installPathLabel")}
                trailingMeta={
                  <ReviewPath
                    className="apps-review-install-path"
                    path={app.install_path}
                    display={compactPath(app.install_path, 42)}
                  />
                }
              />

              {running ? (
                <Notice variant="inline" tone="warning" icon={WarningIcon}>
                  {t("apps.runningBlocked", { name: app.name })}
                </Notice>
              ) : null}

              {planError ? (
                <ReviewError
                  message={t("apps.planFailed")}
                  detail={planError}
                  onRetry={() => request && requestNext(request)}
                />
              ) : shownPlan ? (
                <>
                  <ReviewLedger>
                    {t(
                      shownPlan.items.length === 1
                        ? "cleanup.ledgerOne"
                        : "cleanup.ledgerMany",
                      {
                        count: formatCount(shownPlan.items.length, locale),
                        size: formatBytes(shownPlan.total_allocated, locale),
                        mode:
                          deleteMode === "permanent"
                            ? t("cleanup.deletePermanently")
                            : t("cleanup.moveToTrash"),
                      },
                    )}
                  </ReviewLedger>
                  <ReviewList className="apps-review-list">
                    {shownPlan.items.map((item) => (
                      <ReviewRow
                        key={item.path_b64 || item.path}
                        safety={item.safety}
                        path={<ReviewPath path={item.path} />}
                        tag={
                          <span className="apps-review-item-kind">
                            {item.members?.length
                              ? `${t(artifactKindKey[item.kind])} · ${t(
                                  "apps.groupCount",
                                  { count: item.members.length },
                                )}`
                              : t(artifactKindKey[item.kind])}
                          </span>
                        }
                        size={
                          item.unmeasured
                            ? t("apps.notMeasured")
                            : formatBytes(item.allocated, locale)
                        }
                      />
                    ))}
                  </ReviewList>
                  {shownPlan.warnings.map((warning) => (
                    <ReviewWarning key={warning}>{warning}</ReviewWarning>
                  ))}
                  <DeleteModeField
                    value={deleteMode}
                    onChange={setDeleteMode}
                  />
                </>
              ) : (
                <InlineLoading label={t("apps.planProgress")} />
              )}

              {executeError ? (
                <p className="form-error" role="alert">
                  {executeError}
                </p>
              ) : null}
            </div>
            <DialogActions>
              <Dialog.Close asChild>
                <Button type="button" variant="ghost" disabled={reviewBusy}>
                  {t("common.cancel")}
                </Button>
              </Dialog.Close>
              {shownRequest?.mode === "uninstall" &&
              app.source === "homebrew_cask" &&
              app.cask_name ? (
                <Button
                  type="button"
                  variant="ghost"
                  disabled={running || reviewBusy}
                  loading={caskMutation.isPending}
                  onClick={() => void requestCaskUninstall()}
                >
                  {t("apps.uninstallCask")}
                </Button>
              ) : null}
              <Button
                variant={deleteMode === "permanent" ? "danger" : "primary"}
                disabled={!canConfirm || caskMutation.isPending}
                loading={executeMutation.isPending}
                onClick={() => void requestExecute()}
              >
                {actionLabel}
              </Button>
            </DialogActions>
          </>
        ) : null}
      </DialogShell>
    </Dialog.Root>
  );
}

const MAX_BATCH_SUMMARY_ICONS = 4;

function AppBatchReviewDialog({
  open,
  onOpenChange,
  entries,
  error = null,
  executing,
  onExecute,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  entries: BatchReviewEntry[];
  error?: string | null;
  executing: boolean;
  onExecute: (mode: DeleteMode) => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const defaultDeleteMode = useAppStore((state) => state.deleteMode);
  const [deleteMode, setDeleteMode] = useState<DeleteMode>(defaultDeleteMode);
  const [expandedIds, setExpandedIds] = useState<Set<string>>(() => new Set());
  const shownEntries = useHeldValue(open && entries.length > 0, entries);

  useEffect(() => {
    if (!open) return;
    setDeleteMode(defaultDeleteMode);
    setExpandedIds(new Set());
  }, [defaultDeleteMode, open]);

  const toggleExpanded = (appId: string) => {
    setExpandedIds((current) => {
      const next = new Set(current);
      if (next.has(appId)) next.delete(appId);
      else next.add(appId);
      return next;
    });
  };

  const totalBytes = shownEntries.reduce((sum, entry) => sum + entry.bytes, 0);
  const bundleBytes = shownEntries.reduce(
    (sum, entry) => sum + entry.bundleBytes,
    0,
  );
  const dataBytes = shownEntries.reduce(
    (sum, entry) => sum + entry.dataBytes,
    0,
  );
  const totalFiles = shownEntries.reduce(
    (sum, entry) => sum + entry.artifacts.length,
    0,
  );
  const riskyCount = shownEntries.reduce(
    (sum, entry) =>
      sum +
      entry.artifacts.filter(
        (artifact) =>
          artifact.safety === "risky" || artifact.shared_with.length > 0,
      ).length,
    0,
  );

  const size = formatBytes(totalBytes, locale);
  const actionLabel = t(
    deleteMode === "permanent"
      ? "apps.executeUninstallPermanent"
      : "apps.executeUninstall",
    { size },
  );

  const requestExecute = async () => {
    if (entries.length === 0 || executing) return;
    if (deleteMode === "permanent") {
      const returnFocusTarget =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      const confirmed = await confirmDestructive({
        title: t("cleanup.confirmPermanentTitle"),
        message: t("cleanup.confirmPermanentBody", {
          count: totalFiles > 0 ? totalFiles : entries.length,
          size,
        }),
        okLabel: t("cleanup.deletePermanently"),
        cancelLabel: t("common.cancel"),
        tone: "danger",
        returnFocus: returnFocusTarget,
      });
      if (!confirmed) return;
    }
    onExecute(deleteMode);
  };

  const iconEntries = shownEntries.slice(0, MAX_BATCH_SUMMARY_ICONS);
  const extraIcons = Math.max(0, shownEntries.length - iconEntries.length);

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        if (!next && executing) return;
        onOpenChange(next);
      }}
    >
      <DialogShell
        title={
          shownEntries.length > 0
            ? t("apps.batchConfirmTitle", {
                count: shownEntries.length,
                formatted: formatCount(shownEntries.length, locale),
              })
            : undefined
        }
        description={
          shownEntries.length > 0 ? t("apps.batchExplanation") : undefined
        }
        className="cleanup-dialog apps-review-dialog apps-batch-review-dialog"
        busy={executing}
      >
        {shownEntries.length > 0 ? (
          <>
            <div className="dialog-body review-dialog-body">
              <ReviewSummary
                visual={
                  <div className="review-summary-stack" aria-hidden="true">
                    {iconEntries.map((entry) => (
                      <AppIcon
                        key={entry.app.id}
                        appId={entry.app.id}
                        size="sm"
                      />
                    ))}
                    {extraIcons > 0 ? (
                      <span className="review-summary-stack-more">
                        +{formatCount(extraIcons, locale)}
                      </span>
                    ) : null}
                  </div>
                }
                title={t("apps.batchAppCount", {
                  count: shownEntries.length,
                  formatted: formatCount(shownEntries.length, locale),
                })}
                subtitle={
                  totalFiles > 0
                    ? t("apps.groupCount", { count: totalFiles })
                    : undefined
                }
                trailingValue={size}
                trailingMeta={t("apps.footprintSplit", {
                  app: formatBytes(bundleBytes, locale),
                  data: formatBytes(dataBytes, locale),
                })}
              />

              <ReviewLedger>
                {t("apps.batchLedger", {
                  count: totalFiles > 0 ? totalFiles : shownEntries.length,
                  formatted: formatCount(
                    totalFiles > 0 ? totalFiles : shownEntries.length,
                    locale,
                  ),
                  size,
                  mode:
                    deleteMode === "permanent"
                      ? t("cleanup.deletePermanently")
                      : t("cleanup.moveToTrash"),
                })}
              </ReviewLedger>

              <ul className="apps-batch-list">
                {shownEntries.map((entry) => {
                  const expanded = expandedIds.has(entry.app.id);
                  const expandable = entry.artifacts.length > 0;
                  return (
                    <li
                      key={entry.app.id}
                      className={cn("apps-batch-item", expanded && "is-open")}
                    >
                      <button
                        type="button"
                        className="apps-batch-row-toggle"
                        aria-expanded={expandable ? expanded : undefined}
                        disabled={!expandable}
                        onClick={() => toggleExpanded(entry.app.id)}
                      >
                        <AppIcon appId={entry.app.id} size="md" />
                        <span className="apps-batch-row-copy">
                          <span className="apps-batch-row-head">
                            <strong className="apps-batch-row-name" dir="auto">
                              {entry.app.name}
                            </strong>
                            {entry.app.version ? (
                              <span className="apps-batch-row-version">
                                {entry.app.version}
                              </span>
                            ) : null}
                          </span>
                          <span className="apps-batch-row-meta">
                            <span className="apps-batch-row-path" dir="ltr">
                              {compactPath(entry.app.install_path, 48)}
                            </span>
                            {expandable ? (
                              <span className="apps-batch-row-count">
                                {t("apps.groupCount", {
                                  count: entry.artifacts.length,
                                })}
                              </span>
                            ) : null}
                          </span>
                        </span>
                        <span className="apps-batch-row-trailing">
                          <span className="apps-batch-row-size">
                            {formatBytes(entry.bytes, locale)}
                          </span>
                          <DisclosureChevron
                            open={expanded}
                            idle={!expandable}
                            size={14}
                          />
                        </span>
                      </button>
                      {expandable ? (
                        <Collapse open={expanded}>
                          <div className="apps-batch-artifacts">
                            {entry.artifacts.map((artifact) => (
                              <ReviewRow
                                key={artifact.path_b64 || artifact.path}
                                safety={artifact.safety}
                                path={<ReviewPath path={artifact.path} />}
                                tag={
                                  <span className="apps-review-item-kind">
                                    {artifact.members?.length
                                      ? `${t(artifactKindKey[artifact.kind])} · ${t(
                                          "apps.groupCount",
                                          { count: artifact.members.length },
                                        )}`
                                      : t(artifactKindKey[artifact.kind])}
                                  </span>
                                }
                                size={
                                  artifact.unmeasured
                                    ? t("apps.notMeasured")
                                    : formatBytes(artifact.allocated, locale)
                                }
                              />
                            ))}
                          </div>
                        </Collapse>
                      ) : null}
                    </li>
                  );
                })}
              </ul>

              {riskyCount > 0 ? (
                <ReviewWarning>
                  {t("apps.batchRiskyWarning", {
                    count: riskyCount,
                    formatted: formatCount(riskyCount, locale),
                  })}
                </ReviewWarning>
              ) : null}

              <DeleteModeField value={deleteMode} onChange={setDeleteMode} />
              {error ? (
                <p className="form-error" role="alert">
                  {error}
                </p>
              ) : null}
            </div>
            <DialogActions>
              <Dialog.Close asChild>
                <Button type="button" variant="ghost" disabled={executing}>
                  {t("common.cancel")}
                </Button>
              </Dialog.Close>
              <Button
                variant={deleteMode === "permanent" ? "danger" : "primary"}
                disabled={entries.length === 0 || executing}
                loading={executing}
                onClick={() => void requestExecute()}
              >
                {actionLabel}
              </Button>
            </DialogActions>
          </>
        ) : null}
      </DialogShell>
    </Dialog.Root>
  );
}

function filterAndSortApps(
  apps: InstalledAppRecord[],
  normalizedQuery: string,
  filter: AppFilter,
  sort: AppSort,
  locale: string,
): InstalledAppRecord[] {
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
}

const EMPTY_ARTIFACT_REPORTS: ReadonlyMap<string, FeedbackItem> = new Map();

interface AppRowProps {
  app: InstalledAppRecord;
  expanded: boolean;
  selection: ReadonlySet<string>;
  batchChecked: boolean;
  feedback: FeedbackItem | null;
  artifactReports: ReadonlyMap<string, FeedbackItem>;
  quitDisabled: boolean;
  quitting: boolean;
  locale: string;
  revealLabel: string;
  quickLookVisible: boolean;
  spaceToolsAvailable: boolean;
  onToggleExpanded: (appId: string) => void;
  onToggleBatch: (appId: string) => void;
  onQuit: (app: InstalledAppRecord) => void;
  onOpenReview: (app: InstalledAppRecord, mode: AppActionMode) => void;
  onDismissFeedback: (appId: string) => void;
  onToggleArtifact: (appId: string, pathB64: string) => void;
  onRevealArtifact: (path: string, pathB64: string) => void;
  onQuickLookArtifact: (path: string, pathB64: string) => void;
  onDismissArtifactFeedback: (pathB64: string) => void;
  onSpaceTools: (app: InstalledAppRecord) => void;
}

/**
 * One app in the virtual list. Memoized so a scroll, which re-renders the
 * list on every frame, only renders the rows that newly come into view.
 */
const AppRow = memo(function AppRow({
  app,
  expanded,
  selection,
  batchChecked,
  feedback,
  artifactReports,
  quitDisabled,
  quitting,
  locale,
  revealLabel,
  quickLookVisible,
  spaceToolsAvailable,
  onToggleExpanded,
  onToggleBatch,
  onQuit,
  onOpenReview,
  onDismissFeedback,
  onToggleArtifact,
  onRevealArtifact,
  onQuickLookArtifact,
  onDismissArtifactFeedback,
  onSpaceTools,
}: AppRowProps) {
  const { t } = useTranslation();
  const lastUsed = lastUsedIso(app.last_used);
  const sourceLabel =
    app.source !== "app_bundle"
      ? t(sourceKey[app.source] ?? "apps.sourceOther")
      : null;
  const blockedReasons: string[] = [];
  if (app.running)
    blockedReasons.push(t("apps.runningBlocked", { name: app.name }));
  if (app.protected) blockedReasons.push(t("apps.protectedBlocked"));
  const blocked = blockedReasons.length > 0;
  const blockedId = `apps-blocked-${app.id}`;
  const sizePendingOnly = Boolean(app.sizes_pending) && app.total_bytes === 0;
  // The drawer stays mounted once opened (Collapse), so only build it then.
  const [drawerWanted, setDrawerWanted] = useState(expanded);
  if (expanded && !drawerWanted) setDrawerWanted(true);
  const groups = drawerWanted ? artifactGroups(app.artifacts) : [];
  const toggleArtifact = (pathB64: string) => onToggleArtifact(app.id, pathB64);

  return (
    <div className={cn("apps-item", expanded && "is-open")}>
      <div className="apps-row">
        <label className="apps-row-check">
          <Checkbox
            checked={batchChecked}
            indeterminate={!batchChecked && selection.size > 0}
            disabled={blocked}
            aria-label={t("apps.selectForBatch", { name: app.name })}
            onChange={() => onToggleBatch(app.id)}
          />
        </label>
        <button
          type="button"
          className="apps-row-main"
          aria-expanded={expanded}
          aria-controls={`apps-files-${app.id}`}
          aria-describedby={blocked ? blockedId : undefined}
          aria-label={t(expanded ? "apps.collapseRow" : "apps.expandRow", {
            name: app.name,
          })}
          onClick={() => onToggleExpanded(app.id)}
        >
          <AppIcon appId={app.id} />
          <span className="apps-row-identity">
            <span className="apps-row-title">
              <span className="apps-row-name" dir="auto">
                {app.name}
              </span>
              {app.version ? (
                <span className="apps-row-version">{app.version}</span>
              ) : null}
              {sourceLabel ? <Tag tone="quiet">{sourceLabel}</Tag> : null}
              {app.running ? (
                <Tooltip hint={t("apps.runningBlocked", { name: app.name })}>
                  <Tag tone="warning">{t("apps.running")}</Tag>
                </Tooltip>
              ) : null}
              {app.protected ? (
                <Tooltip hint={t("apps.protectedBlocked")}>
                  <Tag tone="danger">{t("apps.protected")}</Tag>
                </Tooltip>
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
              {blocked ? (
                <span className="sr-only" id={blockedId}>
                  {blockedReasons.join(" ")}
                </span>
              ) : null}
            </span>
          </span>
          <span className="apps-row-footprint">
            <span className="apps-row-total">
              {sizePendingOnly ? "—" : formatBytes(app.total_bytes, locale)}
            </span>
            <span className="apps-row-split">
              {sizePendingOnly
                ? t("apps.measuring")
                : t(
                    app.review_bytes > 0
                      ? "apps.footprintSplitReview"
                      : "apps.footprintSplit",
                    {
                      app: formatBytes(app.bundle_bytes, locale),
                      data: formatBytes(app.data_bytes, locale),
                      review: formatBytes(app.review_bytes, locale),
                    },
                  )}
            </span>
          </span>
          <DisclosureChevron className="apps-row-chevron" open={expanded} />
        </button>
        <div className="apps-row-actions">
          {app.running ? (
            <IconButton
              size="sm"
              disabled={quitDisabled}
              onClick={() => onQuit(app)}
              label={t("apps.quit")}
            >
              {quitting ? <Spinner size={12} /> : <PowerIcon />}
            </IconButton>
          ) : null}
          <IconButton
            size="sm"
            disabled={blocked}
            aria-describedby={blocked ? blockedId : undefined}
            onClick={() => onOpenReview(app, "reset")}
            label={t("apps.reset")}
          >
            <ArrowCounterClockwiseIcon />
          </IconButton>
          <IconButton
            size="sm"
            tone="danger"
            disabled={blocked}
            aria-describedby={blocked ? blockedId : undefined}
            onClick={() => onOpenReview(app, "uninstall")}
            label={t("apps.uninstall")}
          >
            <TrashIcon />
          </IconButton>
        </div>
      </div>
      <RowFeedback
        feedback={feedback}
        onDismiss={() => onDismissFeedback(app.id)}
      />
      <Collapse open={expanded}>
        <div className="apps-drawer" id={`apps-files-${app.id}`}>
          {groups.length === 0 ? (
            <p className="apps-drawer-note">{t("apps.noArtifacts")}</p>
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
                        (sum, artifact) => sum + artifact.allocated,
                        0,
                      ),
                      locale,
                    )}
                  </span>
                </header>
                {group.artifacts.map((artifact) => (
                  <Fragment key={`${artifact.kind}-${artifact.path_b64}`}>
                    <ArtifactRow
                      artifact={artifact}
                      checked={selection.has(artifact.path_b64)}
                      locked={artifact.kind === "bundle"}
                      locale={locale}
                      revealLabel={revealLabel}
                      showQuickLook={quickLookVisible}
                      onToggle={toggleArtifact}
                      onReveal={onRevealArtifact}
                      onQuickLook={onQuickLookArtifact}
                    />
                    <RowFeedback
                      feedback={artifactReports.get(artifact.path_b64) ?? null}
                      onDismiss={() =>
                        onDismissArtifactFeedback(artifact.path_b64)
                      }
                    />
                  </Fragment>
                ))}
              </section>
            ))
          )}
          {app.artifacts.some((artifact) => artifact.kind === "bundle") ? (
            <div className="apps-drawer-footer">
              <p className="apps-drawer-note">
                <InfoIcon size={12} aria-hidden="true" />{" "}
                {t("apps.bundleLocked")}
              </p>
              {spaceToolsAvailable && !app.protected && !app.running ? (
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  onClick={() => onSpaceTools(app)}
                >
                  {t("apps.spaceTools")}
                </Button>
              ) : null}
            </div>
          ) : null}
        </div>
      </Collapse>
    </div>
  );
});

type AppsListProps = Omit<
  AppRowProps,
  | "app"
  | "expanded"
  | "selection"
  | "batchChecked"
  | "feedback"
  | "artifactReports"
  | "quitting"
> & {
  apps: InstalledAppRecord[];
  /** Scrolls back to the top whenever it changes (new search, filter, sort). */
  resetKey: string;
  label: string;
  expandedId: string | null;
  selectedByApp: Record<string, Set<string>>;
  batchIds: ReadonlySet<string>;
  rowFeedback: ReadonlyMap<string, FeedbackItem>;
  artifactReports: ReadonlyMap<string, FeedbackItem>;
  quittingId: string | null;
};

/**
 * The scrolling list. Kept apart from the page so the virtualizer's
 * per-frame scroll updates re-render only the list, not the toolbar, footer
 * and dialogs around it.
 */
const AppsList = memo(function AppsList({
  apps,
  resetKey,
  label,
  expandedId,
  selectedByApp,
  batchIds,
  rowFeedback,
  artifactReports,
  quittingId,
  ...rowProps
}: AppsListProps) {
  const listRef = useRef<HTMLDivElement>(null);

  // TanStack Virtual owns its subscriptions; the compiler cannot memoize its
  // return value, and this component does not rely on that.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: apps.length,
    getScrollElement: () => listRef.current,
    estimateSize: () => ROW_HEIGHT,
    gap: 2,
    paddingEnd: 8,
    overscan: 6,
    getItemKey: (index) => apps[index]?.id ?? index,
    // Prefer the ResizeObserver's own box size: reading layout for every row
    // that scrolls into view forces a synchronous reflow each time.
    measureElement: (element, entry) => {
      const box = entry?.borderBoxSize?.[0];
      const size = box ? box.blockSize : element.getBoundingClientRect().height;
      return size ? Math.round(size) : ROW_HEIGHT;
    },
  });

  const prevResetKey = useRef(resetKey);
  useLayoutEffect(() => {
    if (prevResetKey.current === resetKey) return;
    prevResetKey.current = resetKey;
    virtualizer.scrollToOffset(0);
  }, [resetKey, virtualizer]);

  return (
    <div className="apps-list" role="list" aria-label={label} ref={listRef}>
      <div
        className="apps-list-inner"
        style={{ blockSize: `${virtualizer.getTotalSize()}px` }}
      >
        {virtualizer.getVirtualItems().map((row) => {
          const app = apps[row.index];
          if (!app) return null;
          const expanded = app.id === expandedId;
          return (
            <div
              key={row.key}
              className="apps-row-slot"
              role="listitem"
              data-app-id={app.id}
              aria-posinset={row.index + 1}
              aria-setsize={apps.length}
              ref={virtualizer.measureElement}
              data-index={row.index}
              style={{ transform: `translateY(${row.start}px)` }}
            >
              <AppRow
                app={app}
                expanded={expanded}
                selection={selectedByApp[app.id] ?? EMPTY_SELECTION}
                batchChecked={batchIds.has(app.id)}
                feedback={rowFeedback.get(app.id) ?? null}
                artifactReports={
                  expanded ? artifactReports : EMPTY_ARTIFACT_REPORTS
                }
                quitting={quittingId === app.id}
                {...rowProps}
              />
            </div>
          );
        })}
      </div>
    </div>
  );
});

function AppsContent() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const feedback = useFeedback();
  const appRows = useRowFeedback<string>();
  const {
    items: artifactReports,
    report: reportArtifactRow,
    clear: clearArtifactRow,
  } = useRowFeedback<string>();
  const queryClient = useQueryClient();
  const [search, setSearch] = useState("");
  const deferredSearch = useDeferredValue(search);
  const [sort, setSort] = useState<AppSort>("total");
  const [filter, setFilter] = useState<AppFilter>("all");
  const [expandedId, setExpandedId] = useState<string | null>(null);
  const [selectedByApp, setSelectedByApp] = useState<
    Record<string, Set<string>>
  >({});
  const [batchIds, setBatchIds] = useState<Set<string>>(() => new Set());
  const [batchReviewOpen, setBatchReviewOpen] = useState(false);
  const [review, setReview] = useState<AppReviewRequest | null>(null);
  const [resultSummary, setResultSummary] =
    useState<CleanupResultSummary | null>(null);
  const [resultOpen, setResultOpen] = useState(false);
  const [spaceToolsApp, setSpaceToolsApp] = useState<InstalledAppRecord | null>(
    null,
  );
  const platform = useAppStore((state) => state.platform);
  const revealLabel = useRevealLabel();
  const quickLookVisible = canQuickLook();

  const appsQuery = useQuery({
    queryKey: ["apps"],
    queryFn: () => api.appsList(false),
    staleTime: 60_000,
  });

  const refresh = useMutation({
    mutationFn: () => api.appsList(true),
    onSuccess: (next) => {
      queryClient.setQueryData(["apps"], next);
      feedback.notifySection("apps.refresh", {
        tone: "success",
        message: t("apps.refreshed"),
      });
    },
    onError: (error) =>
      feedback.notifySection("apps.refresh", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(error),
      }),
  });

  const apps = useMemo(() => appsQuery.data ?? [], [appsQuery.data]);
  const totalBytes = useMemo(
    () => apps.reduce((sum, app) => sum + app.total_bytes, 0),
    [apps],
  );

  const hasLastUsedData = useMemo(
    () => apps.some((app) => Boolean(app.last_used && app.last_used > 0)),
    [apps],
  );
  const anySizing = useMemo(
    () => apps.some((app) => Boolean(app.sizes_pending)),
    [apps],
  );

  const quitMutation = useMutation({
    mutationFn: (app: InstalledAppRecord) => api.appsQuit(app.id),
    onSuccess: (updated, app) => {
      queryClient.setQueryData<InstalledAppRecord[]>(["apps"], (current) =>
        current?.map((entry) => (entry.id === updated.id ? updated : entry)),
      );
      if (!updated.running) return;
      appRows.report(app.id, {
        tone: "error",
        title: t("apps.quit"),
        message: t("apps.quitStillRunning", { name: app.name }),
      });
    },
    onError: (error, app) =>
      appRows.report(app.id, {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(error),
      }),
  });

  const batchApps = useMemo(
    () =>
      apps.filter(
        (app) => batchIds.has(app.id) && !app.running && !app.protected,
      ),
    [apps, batchIds],
  );
  const batchEntries = useMemo(
    () =>
      batchApps.map((app) =>
        buildBatchEntry(app, selectedByApp[app.id] ?? EMPTY_SELECTION),
      ),
    [batchApps, selectedByApp],
  );
  const batchTotalBytes = useMemo(
    () => batchEntries.reduce((sum, entry) => sum + entry.bytes, 0),
    [batchEntries],
  );

  const batchMutation = useMutation({
    mutationFn: async ({
      targets,
      mode,
    }: {
      targets: InstalledAppRecord[];
      mode: DeleteMode;
    }) => {
      const tokens: string[] = [];
      for (const app of targets) {
        const selection = selectedByApp[app.id] ?? EMPTY_SELECTION;
        const paths = pathsForMode(app, selection, "uninstall");
        const plan = await api.appsPlan(app.id, "uninstall", paths);
        tokens.push(plan.token);
      }
      const result = await api.appsExecuteBatch(tokens, mode, true);
      return {
        count: targets.length,
        removed: result.removed,
        bytes: result.bytes,
        failed: result.failed,
        errors: result.errors,
        mode,
      };
    },
    onMutate: () => {
      void api.setBusy?.("apps-batch", true)?.catch(() => {});
    },
    onSettled: () => {
      void api.setBusy?.("apps-batch", false)?.catch(() => {});
    },
    onSuccess: (summary, { targets }) => {
      setBatchReviewOpen(false);
      setBatchIds(new Set());
      setSelectedByApp((current) => {
        const next = { ...current };
        for (const target of targets) delete next[target.id];
        return next;
      });
      setResultSummary({
        title: t("apps.batchDoneTitle", {
          count: summary.count,
          formatted: formatCount(summary.count, locale),
        }),
        removed: summary.removed,
        failed: summary.failed,
        bytes: summary.bytes,
        beforeBytes: totalBytes,
        mode: summary.mode,
        errors: summary.errors,
      });
      setResultOpen(true);
      void queryClient.invalidateQueries({ queryKey: ["apps"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
    },
    onError: () => {},
  });

  const normalizedQuery = deferredSearch.trim().toLowerCase();
  const visibleApps = useMemo(
    () => filterAndSortApps(apps, normalizedQuery, filter, sort, locale),
    [apps, filter, locale, normalizedQuery, sort],
  );

  useEffect(() => {
    if (!expandedId) return;
    if (!visibleApps.some((app) => app.id === expandedId)) setExpandedId(null);
  }, [expandedId, visibleApps]);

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
    (path: string, pathB64: string) => {
      void api.revealPath(path).catch((error: unknown) =>
        reportArtifactRow(pathB64, {
          tone: "error",
          title: t("errors.generic"),
          message: errorMessage(error),
        }),
      );
    },
    [reportArtifactRow, t],
  );

  const quickLookArtifact = useCallback(
    (path: string, pathB64: string) => {
      void api.quickLook([path], 0).catch((error: unknown) =>
        reportArtifactRow(pathB64, {
          tone: "error",
          title: t("errors.generic"),
          message: errorMessage(error),
        }),
      );
    },
    [reportArtifactRow, t],
  );

  // Read through refs so callbacks stay stable and selecting a file or app
  // does not re-render every visible row.
  const selectedByAppRef = useRef(selectedByApp);
  const appsRef = useRef(apps);
  const batchIdsRef = useRef(batchIds);
  useLayoutEffect(() => {
    selectedByAppRef.current = selectedByApp;
    appsRef.current = apps;
    batchIdsRef.current = batchIds;
  }, [apps, batchIds, selectedByApp]);

  const openReview = useCallback(
    (app: InstalledAppRecord, mode: AppActionMode) => {
      if (app.running || app.protected) return;
      const selection = selectedByAppRef.current[app.id] ?? EMPTY_SELECTION;
      setReview({
        app,
        mode,
        selectedPathsB64: pathsForMode(app, selection, mode),
      });
    },
    [],
  );

  const toggleBatch = useCallback((appId: string) => {
    const selecting = !batchIdsRef.current.has(appId);
    setBatchIds((current) => {
      const next = new Set(current);
      if (selecting) next.add(appId);
      else next.delete(appId);
      return next;
    });
    const app = appsRef.current.find((entry) => entry.id === appId);
    setSelectedByApp((current) => {
      const next = { ...current };
      if (selecting && app) {
        next[appId] = new Set(pathsForMode(app, EMPTY_SELECTION, "uninstall"));
      } else {
        delete next[appId];
      }
      return next;
    });
  }, []);

  const quitApp = quitMutation.mutate;
  const quittingId = quitMutation.isPending
    ? (quitMutation.variables?.id ?? null)
    : null;

  const openBatchReview = () => {
    if (batchApps.length === 0 || batchMutation.isPending) return;
    if (batchApps.length === 1) {
      openReview(batchApps[0]!, "uninstall");
      return;
    }
    setBatchReviewOpen(true);
  };

  const handleCompleted = useCallback((appId: string) => {
    setSelectedByApp((current) => {
      if (!(appId in current)) return current;
      const next = { ...current };
      delete next[appId];
      return next;
    });
    setBatchIds((current) => {
      if (!current.has(appId)) return current;
      const next = new Set(current);
      next.delete(appId);
      return next;
    });
    setExpandedId((current) => (current === appId ? null : current));
  }, []);

  const toolbar = (
    <>
      <Toolbar className="apps-toolbar">
        <SearchField
          containerClassName="cleanup-search"
          value={search}
          onChange={setSearch}
          placeholder={t("apps.searchPlaceholder")}
          label={t("apps.searchLabel")}
          clearLabel={t("common.clear")}
        />
        <SegmentedControl
          className="apps-filters"
          label={t("apps.filterLabel")}
          value={filter}
          onChange={setFilter}
          options={(["all", "large", "unused"] as AppFilter[]).map((value) => ({
            value,
            label: t(filterKey[value]),
          }))}
        />
        <Select
          className="compact"
          icon={SortAscendingIcon}
          aria-label={t("apps.sortLabel")}
          value={sort}
          onValueChange={(value) => setSort(value as AppSort)}
          options={sortOptions(t)}
        />
        <IconButton
          type="button"
          size="sm"
          disabled={refresh.isPending}
          onClick={() => refresh.mutate()}
          label={t("apps.refresh")}
        >
          {refresh.isPending ? <Spinner size={12} /> : <ArrowsClockwiseIcon />}
        </IconButton>
      </Toolbar>
      <SectionFeedback className="apps-stale" anchor="apps.refresh" />
    </>
  );

  if (appsQuery.isPending) {
    return (
      <div className="apps-view">
        <section
          className="apps-panel"
          aria-label={t("apps.title")}
          aria-busy="true"
        >
          <ToolbarSkeleton
            className="apps-toolbar"
            start={[{ flex: true, height: 32 }]}
            end={[
              { width: 248, height: 32 },
              { width: 112, height: 28 },
              { width: 28, height: 28, round: true },
            ]}
          />
          <div className="apps-list">
            <LoadingState
              className="apps-skeleton"
              rows={8}
              label={t("common.loading")}
            />
          </div>
          <SelectionBar
            className="apps-footer"
            density="compact"
            hint={t("apps.footerIdle")}
          />
        </section>
      </div>
    );
  }

  if (appsQuery.isError && !appsQuery.data) {
    return (
      <div className="apps-view">
        <EmptyState
          size="large"
          illustration={<BrandIllustration kind="error" />}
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
        <SectionFeedback className="apps-stale" anchor="apps.refresh" />
        <EmptyState
          size="large"
          illustration={<BrandIllustration kind="dev-runtimes" />}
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
        {toolbar}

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
              illustration={<BrandIllustration kind="search-empty" />}
              title={
                filter === "unused" && !hasLastUsedData && !normalizedQuery
                  ? t("apps.unusedUnavailable")
                  : t("apps.noMatches")
              }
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
          <AppsList
            apps={visibleApps}
            resetKey={`${filter}\u0000${sort}\u0000${normalizedQuery}`}
            label={t("apps.title")}
            expandedId={expandedId}
            selectedByApp={selectedByApp}
            batchIds={batchIds}
            rowFeedback={appRows.items}
            artifactReports={artifactReports}
            quittingId={quittingId}
            quitDisabled={quitMutation.isPending}
            locale={locale}
            revealLabel={revealLabel}
            quickLookVisible={quickLookVisible}
            spaceToolsAvailable={platform === "macos"}
            onToggleExpanded={toggleExpanded}
            onToggleBatch={toggleBatch}
            onQuit={quitApp}
            onOpenReview={openReview}
            onDismissFeedback={appRows.clear}
            onToggleArtifact={toggleArtifact}
            onRevealArtifact={revealArtifact}
            onQuickLookArtifact={quickLookArtifact}
            onDismissArtifactFeedback={clearArtifactRow}
            onSpaceTools={setSpaceToolsApp}
          />
        )}

        <SectionFeedback className="apps-stale" anchor="apps.batch" />

        <SelectionBar
          className="apps-footer"
          density="compact"
          label={
            batchApps.length > 0 ||
            (expandedApp && selectedArtifacts.length > 0)
              ? undefined
              : t("apps.appCount", {
                  count: apps.length,
                  formatted: formatCount(apps.length, locale),
                })
          }
          value={
            batchApps.length > 0
              ? formatBytes(batchTotalBytes, locale)
              : expandedApp && selectedArtifacts.length > 0
                ? formatBytes(selectedBytes, locale)
                : formatBytes(totalBytes, locale)
          }
          hint={
            batchApps.length > 0 ? (
              <SelectedAppsSummary apps={batchApps} locale={locale} />
            ) : expandedApp && selectedArtifacts.length > 0 ? (
              <SelectedAppsSummary apps={[expandedApp]} locale={locale} />
            ) : expandedApp ? (
              t("apps.footerHint")
            ) : anySizing ? (
              <span className="apps-summary-measuring">
                <Spinner size={12} />
                <span>{t("apps.measuring")}</span>
              </span>
            ) : (
              t("apps.footerIdle")
            )
          }
        >
          {batchApps.length > 0 ? (
            <>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                disabled={batchMutation.isPending}
                onClick={() => {
                  const cleared = batchIdsRef.current;
                  setBatchIds(new Set());
                  setSelectedByApp((current) => {
                    const next = { ...current };
                    for (const id of cleared) delete next[id];
                    return next;
                  });
                }}
              >
                {t("common.clear")}
              </Button>
              <Button
                type="button"
                size="sm"
                variant="primary"
                loading={batchMutation.isPending}
                onClick={openBatchReview}
              >
                {t("apps.batchUninstall")}
              </Button>
            </>
          ) : expandedApp && selectedArtifacts.length > 0 ? (
            <>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={() =>
                  setSelectedByApp((current) => {
                    if (!(expandedApp.id in current)) return current;
                    const next = { ...current };
                    delete next[expandedApp.id];
                    return next;
                  })
                }
              >
                {t("common.clear")}
              </Button>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                disabled={
                  expandedApp.protected ||
                  expandedApp.running ||
                  !selectedArtifacts.some(
                    (artifact) => artifact.kind !== "bundle",
                  )
                }
                onClick={() => openReview(expandedApp, "reset")}
              >
                {t("apps.reset")}
              </Button>
              <Button
                type="button"
                size="sm"
                variant="primary"
                disabled={expandedApp.protected || expandedApp.running}
                onClick={() => openReview(expandedApp, "uninstall")}
              >
                {t("apps.uninstall")}
              </Button>
            </>
          ) : null}
        </SelectionBar>
      </section>

      <AppReviewDialog
        request={review}
        totalInventoryBytes={totalBytes}
        onClose={() => setReview(null)}
        onCompleted={handleCompleted}
        onResult={(summary) => {
          setResultSummary(summary);
          setResultOpen(true);
        }}
      />
      <AppBatchReviewDialog
        open={batchReviewOpen}
        onOpenChange={(next) => {
          if (!next) batchMutation.reset();
          setBatchReviewOpen(next);
        }}
        entries={batchEntries}
        error={batchMutation.isError ? errorMessage(batchMutation.error) : null}
        executing={batchMutation.isPending}
        onExecute={(mode) => batchMutation.mutate({ targets: batchApps, mode })}
      />
      <CleanupResultDialog
        open={resultOpen}
        onOpenChange={setResultOpen}
        summary={resultSummary}
      />
      <AppSpaceToolsDialog
        app={spaceToolsApp}
        onClose={() => setSpaceToolsApp(null)}
      />
    </div>
  );
}

type AppsViewMode = "apps" | "leftovers";

function readInitialAppsView(): AppsViewMode {
  if (typeof window === "undefined") return "apps";
  const hash = window.location.hash;
  if (hash.includes("view=leftovers")) return "leftovers";
  return "apps";
}

export default function AppsPage() {
  const { t } = useTranslation();
  const desktop = isTauri();
  const platform = useAppStore((state) => state.platform);
  const [view, setView] = useState<AppsViewMode>(readInitialAppsView);
  const queryClient = useQueryClient();
  const leftoversAvailable = desktop && platform === "macos";

  // Have the Leftovers view ready before it is opened; it shares the app
  // inventory the Apps list loads anyway.
  useEffect(() => {
    if (leftoversAvailable) {
      void queryClient.prefetchQuery(orphanedLeftoversQuery());
    }
  }, [leftoversAvailable, queryClient]);

  useEffect(() => {
    const onHash = () => setView(readInitialAppsView());
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, []);

  return (
    <Page
      className="apps-page"
      mode="fill"
      header={
        <PageHeader
          title={t("apps.title")}
          actions={
            desktop && platform === "macos" ? (
              <SegmentedControl
                label={t("apps.title")}
                value={view}
                onChange={setView}
                options={[
                  { value: "apps", label: t("apps.viewApps") },
                  { value: "leftovers", label: t("apps.viewLeftovers") },
                ]}
              />
            ) : undefined
          }
        />
      }
    >
      {desktop ? (
        view === "leftovers" ? (
          <OrphanedLeftoversView />
        ) : (
          <AppsContent />
        )
      ) : (
        <div className="apps-view">
          <EmptyState
            size="large"
            illustration={<BrandIllustration kind="desktop-only" />}
            title={t("errors.notTauri")}
            body={t("errors.notTauriBody")}
          />
        </div>
      )}
    </Page>
  );
}
