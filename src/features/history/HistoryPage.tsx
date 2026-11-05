import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useMemo, useRef, useState } from "react";
import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import { Loader2, MoreHorizontal, Pin, Trash2 } from "lucide-react";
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
} from "@/lib/format";
import { runsByLocation } from "@/lib/history";
import { volumeName } from "@/lib/volumes";
import { liveLabelKey, liveState } from "@/lib/live";
import { useAppStore } from "@/lib/store";
import { useListNavigation } from "@/hooks/useListNavigation";
import { confirmDestructive } from "@/lib/confirm";
import { copyPath } from "@/lib/clipboard";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useRescan } from "./useRescan";
import TrendSparkline from "./TrendSparkline";
import { useStartScan } from "@/features/scan/useStartScan";
import Page from "@/app/Page";
import ContextMenu, {
  MenuEntries,
  type ContextMenuEntry,
} from "@/components/ContextMenu";
import { LiveMark } from "@/components/LiveMark";
import type { HistoryEntry } from "@/lib/types";

type OpenMenu = { scanId: string; kind: "context" | "row" } | null;

export default function HistoryPage() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const navigate = useNavigate();
  const { choose, choosing } = useStartScan();
  const queryClient = useQueryClient();
  const toast = useAppStore((state) => state.toast);
  const revealLabel = useRevealLabel();
  const history = useQuery({ queryKey: ["history"], queryFn: api.historyList });
  const volumes = useQuery({ queryKey: ["volumes"], queryFn: api.volumes, enabled: isTauri() });

  const pin = useMutation({
    mutationFn: ({ id, pinned }: { id: string; pinned: boolean }) => api.historyPin(id, pinned),
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: ["history"] }),
  });
  const remove = useMutation({
    mutationFn: (id: string) => api.historyDelete(id),
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: ["history"] }),
    onError: (error) => toast({ title: t("errors.history"), message: errorMessage(error), tone: "danger" }),
  });

  const scans = useMemo(() => history.data ?? [], [history.data]);
  // One row per location: its latest run, with the run before it as the change.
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
  const openScan = (scan: HistoryEntry) => {
    if (scan.available) navigate(`/scan/${scan.id}`);
    else rescan({ roots: scan.roots.map((root) => root.display_path), options: scan.options });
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
    <Page
      className="history-page"
      mode="fill"
      header={
        <header className="page-head">
          <div>
            <h1 className="display-title">{t("history.title")}</h1>
            <p className="page-subtitle">{t("history.subtitle")}</p>
          </div>
          <p className="history-counts">
            {t("history.counts", {
              locations: formatCount(locations.length, locale),
              runs: formatCount(scans.length, locale),
            })}
          </p>
        </header>
      }
    >
      {history.isLoading ? (
        <div className="inline-loading">
          <Loader2 size={18} className="spin" />
          {t("common.loading")}
        </div>
      ) : null}

      {!history.isLoading && locations.length === 0 ? (
        <div className="empty-panel large">
          <ClockIcon />
          <h2>{t("history.empty")}</h2>
          <p>{t("history.emptyBody")}</p>
          <button
            type="button"
            className="button primary"
            disabled={choosing}
            onClick={() => void choose()}
          >
            {t("common.chooseFolder")}
          </button>
        </div>
      ) : null}

      {locations.length > 0 ? (
        <div className="history-table" ref={containerRef} onKeyDown={onKeyDown}>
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
            const path = scan.roots.map((root) => root.display_path).join(", ");
            const names = scan.roots.map((root) => volumeName(volumes.data, root.display_path));
            const rootsLabel = scan.roots
              .map((root, index) => names[index] ?? root.display_path)
              .join(", ");
            const shownRoots = scan.roots
              .map((root, index) => names[index] ?? compactPath(root.display_path, 64))
              .join(", ");
            const delta = previous ? scan.totals.allocated - previous.totals.allocated : null;
            const action = scan.available ? t("common.open") : t("scan.rescan");
            const scanLive = liveState(scan.live, scan.available);
            const menuItems: ContextMenuEntry[] = [
              { label: action, onSelect: () => openScan(scan) },
              {
                label: revealLabel,
                disabled: !path,
                onSelect: () => void api.revealPath(path),
              },
              {
                label: t("shortcuts.copyPath"),
                disabled: !path,
                onSelect: () => void copyPath(path),
              },
              { separator: true },
              {
                label: scan.pinned ? t("history.unpin") : t("history.pin"),
                onSelect: () => pin.mutate({ id: scan.id, pinned: !scan.pinned }),
              },
              {
                label: t("history.delete"),
                icon: <Trash2 size={14} aria-hidden="true" />,
                danger: true,
                onSelect: () => deleteScan(scan.id),
              },
            ];
            const menuKind = openMenu?.scanId === scan.id ? openMenu.kind : null;

            return (
              <ContextMenu
                key={scan.id}
                items={menuItems}
                open={menuKind === "context"}
                onOpenChange={(open) => changeMenu(scan.id, "context", open)}
              >
                <div className="history-table-row">
                  <button
                    type="button"
                    className="history-table-link"
                    aria-label={`${action}: ${rootsLabel} — ${formatBytes(scan.totals.allocated, locale)}`}
                    onClick={() => openScan(scan)}
                  />
                  <span className="history-table-cell history-table-identity">
                    <span className="history-table-path">
                      {scan.pinned ? (
                        <>
                          <Pin size={12} className="history-table-pin" aria-hidden="true" />
                          <span className="sr-only">{t("history.pinned")}</span>
                        </>
                      ) : null}
                      <span aria-hidden="true">{shownRoots}</span>
                    </span>
                    <span className="history-table-sub">
                      <span>{formatDate(scan.created_at, locale)}</span>
                      <span>
                        {t("home.coverageLabel", {
                          percent: formatPercent(scan.coverage.scope_completeness, locale),
                        })}
                      </span>
                      {scan.coverage.confidence !== "high" ? (
                        <span className={cn("history-table-confidence", scan.coverage.confidence)}>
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
                    title={previous ? t("home.changeVsPrevious") : undefined}
                  >
                    <strong>
                      {delta == null || delta === 0
                        ? "—"
                        : `${delta > 0 ? "+" : "−"}${formatBytes(Math.abs(delta), locale)}`}
                    </strong>
                    {delta != null && delta !== 0 ? <small>{t("home.changeVsPrevious")}</small> : null}
                  </span>
                  <span className="history-table-cell history-table-state">
                    <LiveMark state={scanLive} />
                    {t(liveLabelKey(scanLive))}
                  </span>
                  <span className="history-table-cell history-table-actions">
                    <button
                      type="button"
                      className="text-button history-table-open"
                      onClick={() => openScan(scan)}
                    >
                      {action}
                    </button>
                    <RowMenu
                      items={menuItems}
                      open={menuKind === "row"}
                      onOpenChange={(open) => changeMenu(scan.id, "row", open)}
                      triggerRef={(element) => {
                        if (element) rowActionRefs.current.set(scan.id, element);
                        else rowActionRefs.current.delete(scan.id);
                      }}
                    />
                  </span>
                </div>
              </ContextMenu>
            );
          })}
        </div>
      ) : null}
    </Page>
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
        <button
          ref={triggerRef}
          type="button"
          className="icon-button tiny"
          aria-label={t("history.rowActions")}
        >
          <MoreHorizontal size={16} />
        </button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content className="menu-content" align="end" sideOffset={6}>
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

function ClockIcon() {
  return (
    <svg width="34" height="34" viewBox="0 0 34 34" fill="none" aria-hidden="true">
      <circle cx="17" cy="17" r="14" stroke="currentColor" strokeWidth="1.5" opacity="0.4" />
      <path d="M17 9v8l5 3" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
      <circle cx="17" cy="17" r="3" fill="currentColor" opacity="0.25" />
    </svg>
  );
}
