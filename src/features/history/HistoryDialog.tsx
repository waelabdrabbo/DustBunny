import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Fragment, useMemo, useRef, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import {
  ClockIcon,
  DotsThreeIcon,
  PushPinIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api, isTauri } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import {
  cn,
  compactPath,
  formatBytes,
  formatCount,
  formatDate,
  formatPercent,
  signedText,
} from "@/lib/format";
import { runsByLocation } from "@/lib/history";
import { volumeName } from "@/lib/volumes";
import { liveLabelKey, liveState } from "@/lib/live";
import { useHeldValue } from "@/lib/useHeldValue";
import { useRowFeedback } from "@/lib/useRowFeedback";
import { useListNavigation } from "@/hooks/useListNavigation";
import { confirmDestructive } from "@/lib/confirm";
import { copyPath } from "@/lib/clipboard";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useRescan } from "./useRescan";
import { useRemoteScan } from "@/features/connections/useRemoteScan";
import { isRemoteSummary, rootLabel, sourceLabel } from "@/lib/remote";
import TrendSparkline from "./TrendSparkline";
import { useStartScan } from "@/features/scan/useStartScan";
import BrandIllustration from "@/components/BrandIllustration";
import DialogCloseButton from "@/components/DialogCloseButton";
import DialogHeader from "@/components/DialogHeader";
import DialogShell from "@/components/DialogShell";
import EmptyState from "@/components/EmptyState";
import ContextMenu, {
  MenuEntries,
  type ContextMenuEntry,
} from "@/components/ContextMenu";
import { LiveMark } from "@/components/LiveMark";
import IconButton from "@/components/IconButton";
import TextButton from "@/components/TextButton";
import Tag from "@/components/Tag";
import RowFeedback from "@/components/RowFeedback";
import LoadingState from "@/components/LoadingState";
import type { HistoryEntry } from "@/lib/types";

type OpenMenu = { scanId: string; kind: "context" | "row" } | null;

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

export default function HistoryDialog({ open, onOpenChange }: Props) {
  const showBody = useHeldValue(open, open);

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <DialogShell className="history-dialog">
        {showBody ? <HistoryBody onClose={() => onOpenChange(false)} /> : null}
      </DialogShell>
    </Dialog.Root>
  );
}

function HistoryBody({ onClose }: { onClose: () => void }) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const navigate = useNavigate();
  const { choose, choosing } = useStartScan();
  const queryClient = useQueryClient();
  const rows = useRowFeedback<string>();
  const revealLabel = useRevealLabel();
  const history = useQuery({ queryKey: ["history"], queryFn: api.historyList });
  const volumes = useQuery({
    queryKey: ["volumes"],
    queryFn: api.volumes,
    enabled: isTauri(),
  });

  const pin = useMutation({
    mutationFn: ({ id, pinned }: { id: string; pinned: boolean }) =>
      api.historyPin(id, pinned),
    onSuccess: () =>
      void queryClient.invalidateQueries({ queryKey: ["history"] }),
    onError: (error, variables) =>
      rows.report(variables.id, {
        tone: "error",
        title: t("errors.history"),
        message: errorMessage(error),
      }),
  });
  const keepTree = useMutation({
    mutationFn: ({ id, keep }: { id: string; keep: boolean }) =>
      api.historyKeepTree(id, keep),
    onSuccess: (meta, variables) => {
      void queryClient.invalidateQueries({ queryKey: ["history"] });
      rows.report(variables.id, {
        tone: "success",
        title: meta.keep_tree
          ? t("history.keepTreeSaved")
          : t("history.keepTreeRemoved"),
        message:
          meta.keep_tree && meta.tree_bytes
            ? formatBytes(meta.tree_bytes, locale)
            : "",
      });
    },
    onError: (error, variables) =>
      rows.report(variables.id, {
        tone: "error",
        title: t("errors.history"),
        message: errorMessage(error),
      }),
  });
  const remove = useMutation({
    mutationFn: (id: string) => api.historyDelete(id),
    onSuccess: () =>
      void queryClient.invalidateQueries({ queryKey: ["history"] }),
    onError: (error, id) =>
      rows.report(id, {
        tone: "error",
        title: t("errors.history"),
        message: errorMessage(error),
      }),
  });

  const scans = useMemo(() => history.data ?? [], [history.data]);
  const locations = useMemo(() => [...runsByLocation(scans).values()], [scans]);
  const [openMenu, setOpenMenu] = useState<OpenMenu>(null);
  const rowActionRefs = useRef(new Map<string, HTMLButtonElement>());
  const changeMenu = (
    scanId: string,
    kind: "context" | "row",
    open: boolean,
  ) => {
    setOpenMenu((current) => {
      if (open) return { scanId, kind };
      return current?.scanId === scanId && current.kind === kind
        ? null
        : current;
    });
  };
  const rescan = useRescan();
  const { openOrigin } = useRemoteScan();
  const openScan = (scan: HistoryEntry) => {
    onClose();
    if (scan.available) navigate(`/scan/${scan.id}`);
    else if (isRemoteSummary(scan) && scan.origin) openOrigin(scan.origin);
    else
      rescan({
        roots: scan.roots.map((root) => root.display_path),
        options: scan.options,
      });
  };

  const reveal = (scanId: string, path: string) => {
    void api.revealPath(path).catch((error) =>
      rows.report(scanId, {
        tone: "error",
        title: t("errors.pathMissing"),
        message: errorMessage(error),
      }),
    );
  };

  const deleteScan = (scanId: string) => {
    void confirmDestructive({
      title: t("history.delete"),
      message: t("history.deleteConfirm"),
      okLabel: t("common.delete"),
      cancelLabel: t("common.cancel"),
      returnFocus: rowActionRefs.current.get(scanId),
    }).then((confirmed) => {
      if (confirmed) remove.mutate(scanId);
    });
  };

  const { containerRef, onKeyDown } = useListNavigation<HTMLDivElement>({
    itemSelector: ".history-table-link",
  });

  return (
    <div className="history-dialog-body">
      <DialogHeader
        className="history-dialog-head"
        title={t("history.title")}
        description={t("history.subtitle")}
        actions={
          <div className="history-dialog-actions">
            <p className="history-counts">
              {t("history.counts", {
                locations: formatCount(locations.length, locale),
                runs: formatCount(scans.length, locale),
              })}
            </p>
            <DialogCloseButton />
          </div>
        }
      />

      <div className="history-dialog-content">
        {history.isLoading ? (
          <LoadingState rows={8} label={t("common.loading")} />
        ) : null}

        {!history.isLoading && history.isError ? (
          <EmptyState
            size="large"
            level={2}
            icon={ClockIcon}
            title={t("errors.history")}
            body={errorMessage(history.error)}
            action={{
              label: t("common.retry"),
              primary: true,
              onClick: () => void history.refetch(),
            }}
          />
        ) : null}

        {!history.isLoading && !history.isError && locations.length === 0 ? (
          <EmptyState
            size="large"
            level={2}
            illustration={<BrandIllustration kind="history" />}
            title={t("history.empty")}
            body={t("history.emptyBody")}
            action={{
              label: t("common.chooseFolder"),
              primary: true,
              disabled: choosing,
              onClick: () => {
                onClose();
                void choose();
              },
            }}
          />
        ) : null}

        {locations.length > 0 ? (
          <div
            className="history-table"
            ref={containerRef}
            onKeyDown={onKeyDown}
          >
            <div className="history-table-head" aria-hidden="true">
              <span>{t("history.location")}</span>
              <span className="num">{t("history.size")}</span>
              <span className="num">{t("history.change")}</span>
              <span>{t("history.state")}</span>
              <span />
            </div>
            {locations.map((runs) => {
              const scan = runs[0]!;
              const previous = runs[1];
              const remote = isRemoteSummary(scan);
              const path = scan.roots
                .map((root) => root.display_path)
                .join(", ");
              const names = scan.roots.map((root) =>
                root.source && root.source !== "local"
                  ? rootLabel(root)
                  : (volumeName(volumes.data, root.display_path) ??
                    rootLabel(root)),
              );
              const rootsLabel = scan.roots
                .map((root, index) => names[index] ?? root.display_path)
                .join(", ");
              const shownRoots = scan.roots
                .map(
                  (root, index) =>
                    names[index] ?? compactPath(root.display_path, 64),
                )
                .join(", ");
              const delta = previous
                ? scan.totals.allocated - previous.totals.allocated
                : null;
              const action = scan.available
                ? t("common.open")
                : remote
                  ? t("connections.reconnectTitle")
                  : t("scan.rescan");
              const scanLive = liveState(scan.live, scan.available);
              const menuItems: ContextMenuEntry[] = [
                { label: action, onSelect: () => openScan(scan) },
                {
                  label: revealLabel,
                  disabled: !path || remote,
                  onSelect: () => reveal(scan.id, path),
                },
                {
                  label: t("shortcuts.copyPath"),
                  disabled: !path,
                  onSelect: () => void copyPath(path),
                },
                { separator: true },
                {
                  label: scan.pinned ? t("history.unpin") : t("history.pin"),
                  onSelect: () =>
                    pin.mutate({ id: scan.id, pinned: !scan.pinned }),
                },
                {
                  label: scan.keep_tree
                    ? t("history.dropTree")
                    : t("history.keepTree"),
                  disabled: !scan.keep_tree && !scan.available,
                  onSelect: () =>
                    keepTree.mutate({ id: scan.id, keep: !scan.keep_tree }),
                },
                {
                  label: t("history.delete"),
                  icon: <TrashIcon size={14} aria-hidden="true" />,
                  danger: true,
                  onSelect: () => deleteScan(scan.id),
                },
              ];
              const menuKind =
                openMenu?.scanId === scan.id ? openMenu.kind : null;

              return (
                <Fragment key={scan.id}>
                  <ContextMenu
                    items={menuItems}
                    open={menuKind === "context"}
                    onOpenChange={(open) =>
                      changeMenu(scan.id, "context", open)
                    }
                  >
                    <div className="history-table-row">
                      <button
                        type="button"
                        className="history-table-link"
                        data-name={rootsLabel}
                        aria-label={`${action}: ${rootsLabel} — ${formatBytes(scan.totals.allocated, locale)}`}
                        onClick={() => openScan(scan)}
                      />
                      <span className="history-table-cell history-table-identity">
                        <span className="history-table-path">
                          {scan.pinned ? (
                            <>
                              <PushPinIcon
                                size={12}
                                className="history-table-pin"
                                aria-hidden="true"
                              />
                              <span className="sr-only">
                                {t("history.pinned")}
                              </span>
                            </>
                          ) : null}
                          <span aria-hidden="true">{shownRoots}</span>
                        </span>
                        <span className="history-table-sub">
                          {remote && scan.roots[0] ? (
                            <Tag tone="quiet">{sourceLabel(scan.roots[0])}</Tag>
                          ) : null}
                          <span>{formatDate(scan.created_at, locale)}</span>
                          <span aria-hidden="true">·</span>
                          <span>
                            {t("home.coverageLabel", {
                              percent: formatPercent(
                                scan.coverage.scope_completeness,
                                locale,
                              ),
                            })}
                          </span>
                          {scan.coverage.confidence !== "high" ? (
                            <span
                              className={cn(
                                "history-table-confidence",
                                scan.coverage.confidence,
                              )}
                            >
                              {t(`coverage.${scan.coverage.confidence}`)}
                            </span>
                          ) : null}
                        </span>
                      </span>
                      <span className="history-table-cell history-table-size">
                        {formatBytes(scan.totals.allocated, locale)}
                        {runs.length > 1 ? (
                          <TrendSparkline
                            values={runs
                              .slice(0, 12)
                              .reverse()
                              .map((run) => run.totals.allocated)}
                            entries={runs
                              .slice(0, 12)
                              .reverse()
                              .map((run) => ({
                                bytes: run.totals.allocated,
                                date: run.created_at,
                              }))}
                            locale={locale}
                          />
                        ) : null}
                      </span>
                      <span
                        className={cn(
                          "history-table-cell history-table-change",
                          delta != null && delta > 0 && "growth",
                          delta != null && delta < 0 && "shrink",
                        )}
                      >
                        <strong>
                          {delta == null || delta === 0
                            ? "—"
                            : signedText(
                                delta > 0 ? "+" : "−",
                                formatBytes(Math.abs(delta), locale),
                              )}
                        </strong>
                        {delta != null && delta !== 0 ? (
                          <small>{t("home.changeVsPrevious")}</small>
                        ) : null}
                      </span>
                      <span className="history-table-cell history-table-state">
                        <LiveMark state={scanLive} />
                        {t(liveLabelKey(scanLive))}
                      </span>
                      <span className="history-table-cell history-table-actions">
                        <TextButton
                          type="button"
                          onClick={() => openScan(scan)}
                          className="history-table-open"
                        >
                          {action}
                        </TextButton>
                        <RowMenu
                          items={menuItems}
                          open={menuKind === "row"}
                          onOpenChange={(open) =>
                            changeMenu(scan.id, "row", open)
                          }
                          triggerRef={(element) => {
                            if (element)
                              rowActionRefs.current.set(scan.id, element);
                            else rowActionRefs.current.delete(scan.id);
                          }}
                        />
                      </span>
                    </div>
                  </ContextMenu>
                  <RowFeedback
                    feedback={rows.items.get(scan.id) ?? null}
                    onDismiss={() => rows.clear(scan.id)}
                  />
                </Fragment>
              );
            })}
          </div>
        ) : null}
      </div>
    </div>
  );
}

function RowMenu({
  items,
  open,
  onOpenChange,
  triggerRef,
}: {
  items: ContextMenuEntry[];
  open: boolean;
  onOpenChange: (open: boolean) => void;
  triggerRef: (element: HTMLButtonElement | null) => void;
}) {
  const { t } = useTranslation();
  return (
    <DropdownMenu.Root open={open} onOpenChange={onOpenChange}>
      <DropdownMenu.Trigger asChild>
        <IconButton
          ref={triggerRef}
          type="button"
          label={t("history.rowActions")}
        >
          <DotsThreeIcon size={16} />
        </IconButton>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          className="menu-content"
          align="end"
          sideOffset={6}
        >
          <MenuEntries
            items={items}
            item={DropdownMenu.Item}
            separator={DropdownMenu.Separator}
          />
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}
