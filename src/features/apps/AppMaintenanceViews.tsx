import { useMemo, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowsClockwiseIcon,
  FolderOpenIcon,
  PackageIcon,
  PuzzlePieceIcon,
  TrashIcon,
  WarningIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { confirmDestructive } from "@/lib/confirm";
import { errorMessage } from "@/lib/errors";
import { cn, compactPath, formatBytes, formatCount } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { useHeldValue } from "@/lib/useHeldValue";
import { useRevealLabel } from "@/lib/useNativeLabels";
import type {
  InstalledAppRecord,
  SystemExtensionItem,
  SystemExtensionKind,
} from "@/lib/types";
import Button from "@/components/Button";
import Checkbox from "@/components/Checkbox";
import Collapse from "@/components/Collapse";
import DialogActions from "@/components/DialogActions";
import DialogShell from "@/components/DialogShell";
import { DisclosureChevron } from "@/components/Disclosure";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import InlineLoading from "@/components/InlineLoading";
import LoadingState from "@/components/LoadingState";
import Notice from "@/components/Notice";
import SearchField from "@/components/SearchField";
import SelectionBar from "@/components/SelectionBar";
import Spinner from "@/components/Spinner";
import Tag from "@/components/Tag";
import Toolbar from "@/components/Toolbar";
import AppIcon from "./AppIcon";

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

export function resolveExtensionAppId(
  item: SystemExtensionItem,
  apps: InstalledAppRecord[],
): string | null {
  if (apps.length === 0) return null;
  const targetBundlePath =
    enclosingAppPath(item.path) ?? enclosingAppPath(item.detail);
  if (targetBundlePath) {
    const byPath = apps.find(
      (app) =>
        app.install_path.replace(/\/+$/, "").toLowerCase() === targetBundlePath,
    );
    if (byPath) return byPath.id;
  }
  const bundleId = item.bundle_id?.trim().toLowerCase();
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
  if (item.kind === "login_item") {
    const name = item.name.trim().toLowerCase();
    const byName = apps.find((app) => app.name.trim().toLowerCase() === name);
    if (byName) return byName.id;
  }
  return null;
}

export function OrphanedLeftoversView() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const toast = useAppStore((state) => state.toast);
  const deleteMode = useAppStore((state) => state.deleteMode);
  const queryClient = useQueryClient();
  const revealLabel = useRevealLabel();
  const [search, setSearch] = useState("");
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());

  const query = useQuery({
    queryKey: ["appsOrphanedLeftovers"],
    queryFn: api.appsOrphanedLeftovers,
    staleTime: 60_000,
  });

  const cleanMutation = useMutation({
    mutationFn: (paths: string[]) =>
      api.appsCleanOrphanedLeftovers(paths, deleteMode, true),
    onSuccess: (result) => {
      setSelected(new Set());
      toast({
        title: t("apps.leftoversRemoved", {
          count: formatCount(result.removed, locale),
          size: formatBytes(result.bytes, locale),
        }),
        tone: result.failed > 0 ? "neutral" : "success",
      });
      void queryClient.invalidateQueries({
        queryKey: ["appsOrphanedLeftovers"],
      });
    },
    onError: (err) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(err),
        tone: "danger",
      }),
  });

  const groups = useMemo(() => query.data ?? [], [query.data]);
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

  const selectedItems = useMemo(
    () =>
      groups
        .flatMap((group) => group.items)
        .filter((item) => selected.has(item.path)),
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

  const handleClean = async () => {
    if (selectedItems.length === 0) return;
    const ok = await confirmDestructive({
      title: t("apps.leftoversRemove"),
      message: `${formatCount(selectedItems.length, locale)} (${formatBytes(selectedBytes, locale)})`,
      okLabel: t("apps.leftoversRemove"),
      cancelLabel: t("common.cancel"),
      tone: deleteMode === "permanent" ? "danger" : undefined,
    });
    if (ok) cleanMutation.mutate(selectedItems.map((i) => i.path));
  };

  return (
    <div className="apps-view">
      <section
        className="apps-panel"
        aria-label={t("apps.viewLeftovers")}
        aria-busy={query.isPending || undefined}
      >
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
            onClick={() => void query.refetch()}
          >
            {query.isFetching ? <Spinner size={12} /> : <ArrowsClockwiseIcon />}
          </IconButton>
        </Toolbar>
        <div className="apps-maint-scroll">
          {query.isPending ? (
            <LoadingState
              className="apps-maint-skeleton"
              rows={6}
              label={t("apps.measuring")}
            />
          ) : visible.length === 0 ? (
            <EmptyState
              size="large"
              icon={PackageIcon}
              title={t("apps.leftoversEmpty")}
              body={t("apps.leftoversEmptyBody")}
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
                          <PackageIcon size={18} />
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
                        <span className="apps-maint-size">
                          {formatBytes(group.total_bytes, locale)}
                        </span>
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
                              <span className="review-path" dir="ltr">
                                {compactPath(item.path, 72)}
                              </span>
                              <Tag tone="quiet">{item.location}</Tag>
                            </div>
                            <span className="apps-maint-actions">
                              <IconButton
                                size="sm"
                                label={revealLabel}
                                onClick={() => void api.revealPath(item.path)}
                              >
                                <FolderOpenIcon size={14} />
                              </IconButton>
                            </span>
                            <span className="apps-maint-size">
                              {formatBytes(item.allocated, locale)}
                            </span>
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
              ? t("apps.footerSelected", {
                  count: formatCount(selectedItems.length, locale),
                })
              : undefined
          }
          value={
            selectedItems.length > 0
              ? formatBytes(selectedBytes, locale)
              : undefined
          }
          hint={selectedItems.length === 0 ? t("apps.footerHint") : undefined}
        >
          {selectedItems.length > 0 ? (
            <Button
              type="button"
              size="sm"
              variant={deleteMode === "permanent" ? "danger" : "primary"}
              loading={cleanMutation.isPending}
              onClick={() => void handleClean()}
            >
              {t("apps.leftoversRemove")}
            </Button>
          ) : null}
        </SelectionBar>
      </section>
    </div>
  );
}

export function SystemExtensionsView() {
  const { t } = useTranslation();
  const toast = useAppStore((state) => state.toast);
  const deleteMode = useAppStore((state) => state.deleteMode);
  const queryClient = useQueryClient();
  const revealLabel = useRevealLabel();
  const [search, setSearch] = useState("");

  const query = useQuery({
    queryKey: ["appsExtensions"],
    queryFn: api.appsExtensionsList,
    staleTime: 60_000,
  });

  const appsQuery = useQuery({
    queryKey: ["apps"],
    queryFn: () => api.appsList(),
    staleTime: 60_000,
  });
  const installedApps = useMemo(() => appsQuery.data ?? [], [appsQuery.data]);

  const toggleMutation = useMutation({
    mutationFn: (ext: SystemExtensionItem) =>
      api.appsExtensionToggle(ext.id, !ext.enabled),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["appsExtensions"] });
    },
    onError: (err) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(err),
        tone: "danger",
      }),
  });

  const removeMutation = useMutation({
    mutationFn: (path: string) =>
      api.appsExtensionRemove(path, deleteMode, true),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: ["appsExtensions"] });
    },
    onError: (err) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(err),
        tone: "danger",
      }),
  });

  const items = useMemo(() => query.data ?? [], [query.data]);
  const q = search.trim().toLowerCase();
  const visible = useMemo(
    () =>
      q
        ? items.filter(
            (item) =>
              item.name.toLowerCase().includes(q) ||
              (item.detail?.toLowerCase().includes(q) ?? false) ||
              (item.bundle_id?.toLowerCase().includes(q) ?? false),
          )
        : items,
    [items, q],
  );

  const requestRemove = async (item: SystemExtensionItem) => {
    if (!item.path) return;
    const ok = await confirmDestructive({
      title: t("apps.extensionRemove", { name: item.name }),
      message: item.path,
      okLabel: t("common.delete"),
      cancelLabel: t("common.cancel"),
      tone: "danger",
    });
    if (ok) removeMutation.mutate(item.path);
  };

  return (
    <div className="apps-view">
      <section
        className="apps-panel"
        aria-label={t("apps.viewExtensions")}
        aria-busy={query.isPending || undefined}
      >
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
            onClick={() => void query.refetch()}
          >
            {query.isFetching ? <Spinner size={12} /> : <ArrowsClockwiseIcon />}
          </IconButton>
        </Toolbar>
        <div className="apps-maint-scroll">
          {query.isPending ? (
            <LoadingState
              className="apps-maint-skeleton"
              rows={6}
              label={t("apps.measuring")}
            />
          ) : visible.length === 0 ? (
            <EmptyState
              size="large"
              icon={PuzzlePieceIcon}
              title={t("apps.extensionsEmpty")}
              body={t("apps.extensionsEmptyBody")}
            />
          ) : (
            <ul className="apps-maint-items">
              {visible.map((item) => (
                <li className="apps-maint-row" key={item.id}>
                  <label className="apps-maint-check">
                    <Checkbox
                      checked={item.enabled}
                      disabled={!item.toggleable || toggleMutation.isPending}
                      onChange={() => toggleMutation.mutate(item)}
                      aria-label={t("apps.extensionToggle", {
                        name: item.name,
                      })}
                    />
                  </label>
                  <AppIcon
                    appId={resolveExtensionAppId(item, installedApps)}
                    fallback={<PuzzlePieceIcon size={18} />}
                  />
                  <div className="apps-maint-ext-copy">
                    <span className="apps-maint-ext-title">
                      <strong dir="auto">{item.name}</strong>
                      <Tag tone="quiet">{t(extensionKindKey[item.kind])}</Tag>
                      <Tag tone={item.enabled ? "live" : "quiet"}>
                        {t(
                          item.enabled
                            ? "apps.extensionEnabled"
                            : "apps.extensionDisabled",
                        )}
                      </Tag>
                    </span>
                    {item.detail ? (
                      <span className="apps-maint-id" dir="ltr">
                        {compactPath(item.detail, 76)}
                      </span>
                    ) : null}
                  </div>
                  <span className="apps-maint-actions">
                    {item.path ? (
                      <IconButton
                        size="sm"
                        label={revealLabel}
                        onClick={() => void api.revealPath(item.path!)}
                      >
                        <FolderOpenIcon size={14} />
                      </IconButton>
                    ) : null}
                    {item.removable && item.path ? (
                      <IconButton
                        size="sm"
                        tone="danger"
                        label={t("apps.extensionRemove", { name: item.name })}
                        disabled={removeMutation.isPending}
                        onClick={() => void requestRemove(item)}
                      >
                        <TrashIcon size={14} />
                      </IconButton>
                    ) : null}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </div>
      </section>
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
  const toast = useAppStore((state) => state.toast);
  const deleteMode = useAppStore((state) => state.deleteMode);
  const queryClient = useQueryClient();
  const shownApp = useHeldValue(Boolean(app), app);
  const [confirmSig, setConfirmSig] = useState(false);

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
      toast({
        title: t("apps.universalDone", {
          count: formatCount(res.processed, locale),
          size: formatBytes(res.bytes_reclaimed, locale),
        }),
        tone: res.failed > 0 ? "neutral" : "success",
      });
      void queryClient.invalidateQueries({ queryKey: ["apps"] });
      void queryClient.invalidateQueries({
        queryKey: ["appsSpaceTools", app?.id],
      });
    },
    onError: (err) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(err),
        tone: "danger",
      }),
  });

  const stripMutation = useMutation({
    mutationFn: () =>
      api.appsStripLocalizations(app!.id, [locale], deleteMode, true),
    onSuccess: (res) => {
      toast({
        title: t("apps.lprojDone", {
          count: formatCount(res.processed, locale),
          size: formatBytes(res.bytes_reclaimed, locale),
        }),
        tone: res.failed > 0 ? "neutral" : "success",
      });
      void queryClient.invalidateQueries({ queryKey: ["apps"] });
      void queryClient.invalidateQueries({
        queryKey: ["appsSpaceTools", app?.id],
      });
    },
    onError: (err) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(err),
        tone: "danger",
      }),
  });

  const report = reportQuery.data;
  const removableLocs = useMemo(
    () => (report?.localizations ?? []).filter((loc) => !loc.protected),
    [report],
  );
  const busy = thinMutation.isPending || stripMutation.isPending;

  return (
    <Dialog.Root
      open={Boolean(app)}
      onOpenChange={(next) => {
        if (!next && !busy) {
          setConfirmSig(false);
          onClose();
        }
      }}
    >
      {shownApp ? (
        <DialogShell
          title={t("apps.spaceToolsTitle", { name: shownApp.name })}
          description={t("apps.spaceToolsBody")}
          className="apps-space-tools-dialog"
        >
          <div className="dialog-body apps-space-tools-body">
            {reportQuery.isPending ? (
              <InlineLoading label={t("apps.measuring")} />
            ) : reportQuery.isError ? (
              <Notice variant="inline" tone="warning" icon={WarningIcon}>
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
                          count: formatCount(report.universal_binaries, locale),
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
                      <div>
                        <Button
                          type="button"
                          variant="ghost"
                          disabled={
                            busy || shownApp.running || shownApp.protected
                          }
                          loading={stripMutation.isPending}
                          onClick={() => stripMutation.mutate()}
                        >
                          {t("apps.lprojAction")}
                        </Button>
                      </div>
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
        </DialogShell>
      ) : null}
    </Dialog.Root>
  );
}
