import { useMemo, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowsClockwiseIcon,
  FolderOpenIcon,
  PackageIcon,
  WarningIcon,
  XIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { orphanedLeftoversQuery } from "./orphanedLeftoversQuery";
import { api } from "@/lib/api";
import { confirmDestructive } from "@/lib/confirm";
import { errorMessage } from "@/lib/errors";
import { useFeedback, useFeedbackState } from "@/lib/feedback";
import {
  cn,
  compactPath,
  formatBytes,
  formatCount,
  pluralize,
} from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { useHeldValue } from "@/lib/useHeldValue";
import { useRevealLabel } from "@/lib/useNativeLabels";
import type { DeleteMode, InstalledAppRecord } from "@/lib/types";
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
import DialogActions from "@/components/DialogActions";
import DialogShell from "@/components/DialogShell";
import { DisclosureChevron } from "@/components/Disclosure";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import InlineLoading from "@/components/InlineLoading";
import LoadingState from "@/components/LoadingState";
import Notice from "@/components/Notice";
import RetryAction from "@/components/RetryAction";
import { ReviewPath } from "@/components/Review";
import SearchField from "@/components/SearchField";
import SectionFeedback from "@/components/SectionFeedback";
import SelectionBar, {
  SelectionSummary,
  SelectionSummaryMark,
} from "@/components/SelectionBar";
import SizeFigure from "@/components/SizeFigure";
import Spinner from "@/components/Spinner";
import Tag from "@/components/Tag";
import Toolbar, { ToolbarSkeleton } from "@/components/Toolbar";

export function OrphanedLeftoversView() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const leftoversNotice = useAppStore((state) => state.appsLeftoversNotice);
  const clearLeftoversNotice = useAppStore(
    (state) => state.clearAppsLeftoversNotice,
  );
  const queryClient = useQueryClient();
  const feedback = useFeedback();
  const revealLabel = useRevealLabel();
  const [search, setSearch] = useState("");
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  const [reviewOpen, setReviewOpen] = useState(false);
  const [resultSummary, setResultSummary] =
    useState<CleanupResultSummary | null>(null);
  const [resultOpen, setResultOpen] = useState(false);

  const query = useQuery(orphanedLeftoversQuery());

  const groups = useMemo(() => query.data ?? [], [query.data]);
  const totalLeftoverBytes = useMemo(
    () => groups.reduce((sum, group) => sum + group.total_bytes, 0),
    [groups],
  );

  const cleanMutation = useMutation({
    mutationFn: ({ paths, mode }: { paths: string[]; mode: DeleteMode }) =>
      api.appsCleanOrphanedLeftovers(paths, mode, true),
    onSuccess: (result, { mode }) => {
      setReviewOpen(false);
      setSelected(new Set());
      setResultSummary({
        removed: result.removed,
        failed: result.failed,
        bytes: result.bytes,
        beforeBytes: totalLeftoverBytes,
        mode,
        errors: result.errors,
      });
      setResultOpen(true);
      void queryClient.invalidateQueries({
        queryKey: ["appsOrphanedLeftovers"],
      });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
    },
    onError: () => {},
  });

  const q = search.trim().toLowerCase();
  const visible = useMemo(
    () =>
      q
        ? groups.filter(
            (group) =>
              group.name.toLowerCase().includes(q) ||
              group.id.toLowerCase().includes(q) ||
              group.items.some((item) => item.path.toLowerCase().includes(q)),
          )
        : groups,
    [groups, q],
  );

  const allLeftoverItems = useMemo(
    () => groups.flatMap((group) => group.items),
    [groups],
  );
  const selectedItems = useMemo(
    () => allLeftoverItems.filter((item) => selected.has(item.path)),
    [allLeftoverItems, selected],
  );
  const selectedGroups = useMemo(
    () =>
      groups.filter((group) =>
        group.items.some((item) => selected.has(item.path)),
      ),
    [groups, selected],
  );
  const selectedBytes = selectedItems.reduce((s, i) => s + i.allocated, 0);

  const togglePath = (path: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const toggleGroup = (paths: string[]) => {
    setSelected((prev) => {
      const next = new Set(prev);
      const allSelected = paths.every((p) => next.has(p));
      for (const p of paths) {
        if (allSelected) next.delete(p);
        else next.add(p);
      }
      return next;
    });
  };

  const toggleExpanded = (id: string) => {
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const reviewItems = useMemo<DeleteReviewItem[]>(
    () =>
      selectedItems.map((item) => ({
        key: item.path,
        path: item.path,
        safety: "review",
        tag: <Tag tone="quiet">{item.location}</Tag>,
        size: formatBytes(item.allocated, locale),
      })),
    [locale, selectedItems],
  );

  const reviewGroups = useMemo<DeleteReviewGroup[]>(() => {
    const out: DeleteReviewGroup[] = [];
    for (const group of groups) {
      const picked = group.items.filter((item) => selected.has(item.path));
      if (picked.length === 0) continue;
      const bytes = picked.reduce((sum, item) => sum + item.allocated, 0);
      out.push({
        key: group.id,
        title: group.name,
        subtitle: <span dir="ltr">{group.id}</span>,
        visual: (
          <span className="review-group-mark" aria-hidden="true">
            <PackageIcon size={16} />
          </span>
        ),
        size: formatBytes(bytes, locale),
        items: picked.map((item) => ({
          key: item.path,
          path: item.path,
          safety: "review",
          tag: <Tag tone="quiet">{item.location}</Tag>,
          size: formatBytes(item.allocated, locale),
        })),
      });
    }
    return out;
  }, [groups, locale, selected]);

  const openReview = () => {
    if (selectedItems.length === 0 || cleanMutation.isPending) return;
    setReviewOpen(true);
  };

  return (
    <div className="apps-view">
      <section
        className="apps-panel"
        aria-label={t("apps.viewLeftovers")}
        aria-busy={query.isPending || undefined}
      >
        {query.isPending ? (
          <ToolbarSkeleton
            className="apps-toolbar"
            start={[{ flex: true, height: 32 }]}
            end={[{ width: 28, height: 28, round: true }]}
          />
        ) : (
          <Toolbar className="apps-toolbar">
            <SearchField
              containerClassName="cleanup-search"
              value={search}
              onChange={setSearch}
              placeholder={t("apps.searchPlaceholder")}
              label={t("apps.searchLabel")}
              clearLabel={t("common.clear")}
            />
            <IconButton
              size="sm"
              label={t("apps.refresh")}
              disabled={query.isFetching}
              onClick={() => {
                void query.refetch().then((result) => {
                  if (!result.error) {
                    feedback.notifySection("apps.leftovers", {
                      tone: "success",
                      message: t("apps.leftoversRefreshed"),
                    });
                  }
                });
              }}
            >
              {query.isFetching ? (
                <Spinner size={12} />
              ) : (
                <ArrowsClockwiseIcon />
              )}
            </IconButton>
          </Toolbar>
        )}
        <SectionFeedback className="apps-stale" anchor="apps.leftovers" />
        {leftoversNotice ? (
          <Notice
            variant="inline"
            tone="neutral"
            icon={PackageIcon}
            className="apps-stale"
            title={t("apps.smartDeleteTitle", { name: leftoversNotice.app })}
            actions={
              <IconButton
                type="button"
                size="sm"
                label={t("common.dismiss")}
                onClick={() => clearLeftoversNotice()}
              >
                <XIcon />
              </IconButton>
            }
          >
            {t("apps.smartDeleteBody", { count: leftoversNotice.count })}
          </Notice>
        ) : null}
        <div className="apps-maint-scroll">
          {query.isPending ? (
            <LoadingState
              className="apps-maint-skeleton"
              rows={6}
              label={t("apps.measuring")}
            />
          ) : query.isError ? (
            <EmptyState
              size="large"
              illustration={<BrandIllustration kind="error" />}
              title={t("errors.generic")}
              body={errorMessage(query.error)}
              action={{
                label: t("common.retry"),
                primary: true,
                onClick: () => void query.refetch(),
              }}
            />
          ) : visible.length === 0 ? (
            <EmptyState
              size="large"
              illustration={
                <BrandIllustration
                  kind={groups.length > 0 && q ? "search-empty" : "clean"}
                />
              }
              title={
                groups.length > 0 && q
                  ? t("cleanup.historyNoMatches")
                  : t("apps.leftoversEmpty")
              }
              body={
                groups.length > 0 && q
                  ? undefined
                  : t("apps.leftoversEmptyBody")
              }
              action={
                groups.length > 0 && q
                  ? { label: t("common.clear"), onClick: () => setSearch("") }
                  : undefined
              }
            />
          ) : (
            <div className="apps-maint-list">
              {visible.map((group, index) => {
                const groupPaths = group.items.map((i) => i.path);
                const checkedCount = groupPaths.filter((p) =>
                  selected.has(p),
                ).length;
                const open =
                  expanded.has(group.id) ||
                  (Boolean(q) &&
                    !group.name.toLowerCase().includes(q) &&
                    !group.id.toLowerCase().includes(q));
                const controlsId = `apps-leftover-${index}`;
                return (
                  <div
                    className={cn("apps-maint-group", open && "is-open")}
                    key={group.id}
                  >
                    <div className="apps-maint-group-head">
                      <label className="apps-maint-group-check">
                        <Checkbox
                          checked={
                            checkedCount > 0 &&
                            checkedCount === groupPaths.length
                          }
                          indeterminate={
                            checkedCount > 0 && checkedCount < groupPaths.length
                          }
                          onChange={() => toggleGroup(groupPaths)}
                          aria-label={group.name}
                        />
                      </label>
                      <button
                        type="button"
                        className="apps-maint-group-main"
                        aria-expanded={open}
                        aria-controls={controlsId}
                        onClick={() => toggleExpanded(group.id)}
                      >
                        <span
                          className="apps-maint-group-mark"
                          aria-hidden="true"
                        >
                          <PackageIcon size={16} />
                        </span>
                        <span className="apps-maint-group-copy">
                          <span className="apps-maint-group-title">
                            <strong>{group.name}</strong>
                            {checkedCount > 0 ? (
                              <span className="apps-maint-group-selected">
                                {t("runtimes.groupSelected", {
                                  count: checkedCount,
                                  formatted: formatCount(checkedCount, locale),
                                })}
                              </span>
                            ) : null}
                          </span>
                          <span className="apps-maint-group-subtitle">
                            <span>
                              {t("runtimes.groupItems", {
                                count: group.items.length,
                                formatted: formatCount(
                                  group.items.length,
                                  locale,
                                ),
                              })}
                            </span>
                            <span
                              className="apps-maint-group-dot"
                              aria-hidden="true"
                            >
                              ·
                            </span>
                            <span className="apps-maint-id" dir="ltr">
                              {group.id}
                            </span>
                          </span>
                        </span>
                        <SizeFigure
                          className="apps-maint-size"
                          value={formatBytes(group.total_bytes, locale)}
                        />
                        <DisclosureChevron
                          className="apps-maint-group-chevron"
                          open={open}
                        />
                      </button>
                    </div>
                    <Collapse open={open}>
                      <ul
                        className="apps-maint-items apps-maint-group-items"
                        id={controlsId}
                      >
                        {group.items.map((item) => (
                          <li className="apps-maint-row" key={item.path}>
                            <label className="apps-maint-check">
                              <Checkbox
                                checked={selected.has(item.path)}
                                onChange={() => togglePath(item.path)}
                                aria-label={item.path}
                              />
                            </label>
                            <div className="apps-maint-row-copy">
                              <ReviewPath
                                path={item.path}
                                display={compactPath(item.path, 72)}
                              />
                              <Tag tone="quiet">{item.location}</Tag>
                            </div>
                            <span className="apps-maint-actions">
                              <IconButton
                                size="sm"
                                label={revealLabel}
                                onClick={() =>
                                  void api.revealPath(item.path).catch((err) =>
                                    feedback.notifySection("apps.leftovers", {
                                      tone: "error",
                                      message: errorMessage(err),
                                    }),
                                  )
                                }
                              >
                                <FolderOpenIcon size={14} />
                              </IconButton>
                            </span>
                            <SizeFigure
                              className="apps-maint-size"
                              value={formatBytes(item.allocated, locale)}
                            />
                          </li>
                        ))}
                      </ul>
                    </Collapse>
                  </div>
                );
              })}
            </div>
          )}
        </div>
        <SelectionBar
          className="apps-footer"
          density="compact"
          label={
            selectedItems.length > 0
              ? undefined
              : allLeftoverItems.length > 0
                ? t(
                    pluralize(
                      allLeftoverItems.length,
                      "cleanup.itemCountOne",
                      "cleanup.itemCountMany",
                    ),
                    { count: formatCount(allLeftoverItems.length, locale) },
                  )
                : undefined
          }
          value={
            selectedItems.length > 0
              ? formatBytes(selectedBytes, locale)
              : allLeftoverItems.length > 0
                ? formatBytes(totalLeftoverBytes, locale)
                : undefined
          }
          hint={
            selectedItems.length > 0 ? (
              <SelectionSummary
                locale={locale}
                items={selectedGroups.map((group) => ({
                  id: group.id,
                  name: group.name,
                  icon: (
                    <SelectionSummaryMark>
                      <PackageIcon size={12} />
                    </SelectionSummaryMark>
                  ),
                }))}
              />
            ) : (
              t("apps.footerHint")
            )
          }
        >
          {selectedItems.length > 0 ? (
            <>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                disabled={cleanMutation.isPending}
                onClick={() => setSelected(new Set())}
              >
                {t("common.clear")}
              </Button>
              <Button
                type="button"
                size="sm"
                variant="primary"
                loading={cleanMutation.isPending}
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
          if (!next) cleanMutation.reset();
          setReviewOpen(next);
        }}
        items={reviewItems}
        groups={reviewGroups}
        totalBytes={selectedBytes}
        error={cleanMutation.isError ? errorMessage(cleanMutation.error) : null}
        executing={cleanMutation.isPending}
        onExecute={(mode) =>
          cleanMutation.mutate({
            paths: selectedItems.map((item) => item.path),
            mode,
          })
        }
      />
      <CleanupResultDialog
        open={resultOpen}
        onOpenChange={setResultOpen}
        summary={resultSummary}
      />
    </div>
  );
}

export function AppSpaceToolsDialog({
  app,
  onClose,
}: {
  app: InstalledAppRecord | null;
  onClose: () => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const feedback = useFeedbackState();
  const deleteMode = useAppStore((state) => state.deleteMode);
  const queryClient = useQueryClient();
  const shownApp = useHeldValue(Boolean(app), app);
  const [confirmSig, setConfirmSig] = useState(false);
  const [resultSummary, setResultSummary] =
    useState<CleanupResultSummary | null>(null);
  const [resultOpen, setResultOpen] = useState(false);

  const reportQuery = useQuery({
    queryKey: ["appsSpaceTools", app?.id],
    queryFn: () => api.appsSpaceToolsInspect(app!.id),
    enabled: Boolean(app),
  });

  const thinMutation = useMutation({
    mutationFn: () =>
      api.appsThinBinaries(
        app!.id,
        reportQuery.data?.host_arch ?? "arm64",
        true,
      ),
    onSuccess: (res) => {
      setConfirmSig(false);
      setResultSummary({
        title: t("apps.universalTitle"),
        removed: res.processed,
        failed: res.failed,
        bytes: res.bytes_reclaimed,
        beforeBytes: app?.total_bytes,
        mode: "permanent",
        errors: res.errors.map((message) => ({ path: "", message })),
        showTrash: false,
      });
      setResultOpen(true);
      void queryClient.invalidateQueries({ queryKey: ["apps"] });
      void queryClient.invalidateQueries({
        queryKey: ["appsSpaceTools", app?.id],
      });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
    },
    onError: (err) =>
      feedback.notifySection("apps.spaceTools.thin", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      }),
  });

  const stripMutation = useMutation({
    mutationFn: () =>
      api.appsStripLocalizations(app!.id, [locale], deleteMode, true),
    onSuccess: (res) => {
      setResultSummary({
        title: t("apps.lprojTitle"),
        removed: res.processed,
        failed: res.failed,
        bytes: res.bytes_reclaimed,
        beforeBytes: app?.total_bytes,
        mode: deleteMode,
        errors: res.errors.map((message) => ({ path: "", message })),
      });
      setResultOpen(true);
      void queryClient.invalidateQueries({ queryKey: ["apps"] });
      void queryClient.invalidateQueries({
        queryKey: ["appsSpaceTools", app?.id],
      });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
    },
    onError: (err) =>
      feedback.notifySection("apps.spaceTools.lproj", {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      }),
  });

  const report = reportQuery.data;
  const removableLocs = useMemo(
    () => (report?.localizations ?? []).filter((loc) => !loc.protected),
    [report],
  );
  const busy = thinMutation.isPending || stripMutation.isPending;

  const requestStripLocalizations = async () => {
    if (
      !shownApp ||
      !report ||
      busy ||
      shownApp.running ||
      shownApp.protected
    ) {
      return;
    }
    const returnFocus =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    const confirmed = await confirmDestructive({
      title: t("apps.lprojConfirmTitle"),
      message: t("apps.lprojConfirmBody", {
        locale,
        count: formatCount(removableLocs.length, locale),
        size: formatBytes(report.localizations_reclaimable_bytes, locale),
      }),
      okLabel: t("apps.lprojAction"),
      cancelLabel: t("common.cancel"),
      tone: "danger",
      returnFocus,
    });
    if (!confirmed) return;
    stripMutation.mutate();
  };

  return (
    <>
      <Dialog.Root
        open={Boolean(app)}
        onOpenChange={(next) => {
          if (!next && !busy) {
            setConfirmSig(false);
            onClose();
          }
        }}
      >
        <DialogShell
          title={
            shownApp
              ? t("apps.spaceToolsTitle", { name: shownApp.name })
              : undefined
          }
          description={shownApp ? t("apps.spaceToolsBody") : undefined}
          className="apps-space-tools-dialog"
          busy={busy}
          feedback={feedback}
        >
          {shownApp ? (
            <>
              <div className="dialog-body apps-space-tools-body">
                {reportQuery.isPending ? (
                  <InlineLoading label={t("apps.measuring")} />
                ) : reportQuery.isError ? (
                  <Notice
                    variant="inline"
                    tone="warning"
                    icon={WarningIcon}
                    actions={
                      <RetryAction
                        label={t("common.retry")}
                        onClick={() => void reportQuery.refetch()}
                      />
                    }
                  >
                    {errorMessage(reportQuery.error)}
                  </Notice>
                ) : report ? (
                  <>
                    <section className="apps-space-tools-section">
                      <h3>{t("apps.universalTitle")}</h3>
                      {report.universal_binaries > 0 ? (
                        <>
                          <p>
                            {t("apps.universalStats", {
                              count: formatCount(
                                report.universal_binaries,
                                locale,
                              ),
                              size: formatBytes(
                                report.universal_reclaimable_bytes,
                                locale,
                              ),
                              arch: report.host_arch,
                            })}
                          </p>
                          <Notice
                            variant="inline"
                            tone="warning"
                            icon={WarningIcon}
                          >
                            {report.code_signature_warning}
                          </Notice>
                          <label className="apps-space-tools-confirm">
                            <Checkbox
                              checked={confirmSig}
                              disabled={busy}
                              onChange={(event) =>
                                setConfirmSig(event.target.checked)
                              }
                            />
                            <span>{t("apps.universalConfirm")}</span>
                          </label>
                          <div>
                            <Button
                              type="button"
                              variant="danger"
                              disabled={
                                !confirmSig ||
                                busy ||
                                shownApp.running ||
                                shownApp.protected
                              }
                              loading={thinMutation.isPending}
                              onClick={() => thinMutation.mutate()}
                            >
                              {t("apps.universalAction", {
                                arch: report.host_arch,
                              })}
                            </Button>
                          </div>
                          <SectionFeedback anchor="apps.spaceTools.thin" />
                        </>
                      ) : (
                        <p className="apps-space-tools-muted">
                          {t("apps.universalNone")}
                        </p>
                      )}
                    </section>

                    <section className="apps-space-tools-section">
                      <h3>{t("apps.lprojTitle")}</h3>
                      {removableLocs.length > 0 ? (
                        <>
                          <p>
                            {t("apps.lprojStats", {
                              count: formatCount(removableLocs.length, locale),
                              size: formatBytes(
                                report.localizations_reclaimable_bytes,
                                locale,
                              ),
                            })}
                          </p>
                          <Notice
                            variant="inline"
                            tone="warning"
                            icon={WarningIcon}
                          >
                            {report.code_signature_warning}
                          </Notice>
                          <div>
                            <Button
                              type="button"
                              variant="danger"
                              disabled={
                                busy || shownApp.running || shownApp.protected
                              }
                              loading={stripMutation.isPending}
                              onClick={() => void requestStripLocalizations()}
                            >
                              {t("apps.lprojAction")}
                            </Button>
                          </div>
                          <SectionFeedback anchor="apps.spaceTools.lproj" />
                        </>
                      ) : (
                        <p className="apps-space-tools-muted">
                          {t("apps.lprojNone")}
                        </p>
                      )}
                    </section>
                  </>
                ) : null}
              </div>
              <DialogActions>
                <Dialog.Close asChild>
                  <Button type="button" variant="ghost" disabled={busy}>
                    {t("common.close")}
                  </Button>
                </Dialog.Close>
              </DialogActions>
            </>
          ) : null}
        </DialogShell>
      </Dialog.Root>
      <CleanupResultDialog
        open={resultOpen}
        onOpenChange={setResultOpen}
        summary={resultSummary}
      />
    </>
  );
}
