import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import * as DropdownMenu from "@radix-ui/react-dropdown-menu";
import { Loader2, MoreHorizontal, Pin, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import {
  cn,
  compactPath,
  formatBytes,
  formatCount,
  formatDate,
  formatPercent,
} from "@/lib/format";
import { runsByLocation } from "@/lib/history";
import { useAppStore } from "@/lib/store";
import { useListNavigation } from "@/hooks/useListNavigation";
import { confirmDestructive } from "@/lib/confirm";
import { copyPath, createContextMenuHandler } from "@/lib/native-context-menu";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useRescan } from "./useRescan";
import Page from "@/app/Page";
import type { HistoryEntry } from "@/lib/types";

export default function HistoryPage() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const toast = useAppStore((state) => state.toast);
  const revealLabel = useRevealLabel();
  const history = useQuery({ queryKey: ["history"], queryFn: api.historyList });

  const pin = useMutation({
    mutationFn: ({ id, pinned }: { id: string; pinned: boolean }) => api.historyPin(id, pinned),
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: ["history"] }),
  });
  const remove = useMutation({
    mutationFn: (id: string) => api.historyDelete(id),
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: ["history"] }),
    onError: (error) => toast({ title: t("errors.history"), message: String(error), tone: "danger" }),
  });

  const scans = useMemo(() => history.data ?? [], [history.data]);
  // One row per location: its latest run, with the run before it as the change.
  const locations = useMemo(() => [...runsByLocation(scans).values()], [scans]);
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
          <button type="button" className="button primary" onClick={() => navigate("/")}>
            {t("wizard.start")}
          </button>
        </div>
      ) : null}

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
          const compact = scan.roots
            .map((root) => compactPath(root.display_path, 64))
            .join(", ");
          const delta = previous ? scan.totals.allocated - previous.totals.allocated : null;
          const action = scan.available ? t("common.open") : t("scan.rescan");
          const contextMenu = createContextMenuHandler("history-table-row", [
            {
              id: "open",
              label: action,
              action: () => openScan(scan),
            },
            {
              id: "reveal",
              label: revealLabel,
              enabled: Boolean(path),
              action: () => void api.revealPath(path),
            },
            {
              id: "copy-path",
              label: t("shortcuts.copyPath"),
              enabled: Boolean(path),
              action: () => void copyPath(path),
            },
            { separator: true },
            {
              id: "pin",
              label: scan.pinned ? t("history.unpin") : t("history.pin"),
              action: () => pin.mutate({ id: scan.id, pinned: !scan.pinned }),
            },
            {
              id: "delete",
              label: t("history.delete"),
              action: () => deleteScan(scan.id),
            },
          ]);

          return (
            <div className="history-table-row" key={scan.id} onContextMenu={contextMenu}>
              <button
                type="button"
                className="history-table-link"
                aria-label={`${action}: ${path} — ${formatBytes(scan.totals.allocated, locale)}`}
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
                  <span aria-hidden="true">{compact}</span>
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
                {scan.available ? (
                  scan.live.enabled ? (
                    <>
                      <span className="live-dot" aria-hidden="true" />
                      {t("history.live")}
                    </>
                  ) : null
                ) : (
                  t("history.recordOnly")
                )}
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
                  available={scan.available}
                  pinned={scan.pinned}
                  onOpen={() => openScan(scan)}
                  onPin={() => pin.mutate({ id: scan.id, pinned: !scan.pinned })}
                  onReveal={() => void api.revealPath(path)}
                  onCopy={() => void copyPath(path)}
                  onDelete={() => deleteScan(scan.id)}
                  revealLabel={revealLabel}
                />
              </span>
            </div>
          );
        })}
      </div>
    </Page>
  );
}

function RowMenu({
  available,
  pinned,
  onOpen,
  onPin,
  onReveal,
  onCopy,
  onDelete,
  revealLabel,
}: {
  available: boolean;
  pinned: boolean;
  onOpen: () => void;
  onPin: () => void;
  onReveal: () => void;
  onCopy: () => void;
  onDelete: () => void;
  revealLabel: string;
}) {
  const { t } = useTranslation();
  return (
    <DropdownMenu.Root>
      <DropdownMenu.Trigger asChild>
        <button type="button" className="icon-button tiny" aria-label={t("history.rowActions")}>
          <MoreHorizontal size={16} />
        </button>
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content className="menu-content" align="end" sideOffset={6}>
          <DropdownMenu.Item className="menu-item" onSelect={onOpen}>
            {available ? t("common.open") : t("scan.rescan")}
          </DropdownMenu.Item>
          <DropdownMenu.Item className="menu-item" onSelect={onPin}>
            {pinned ? t("history.unpin") : t("history.pin")}
          </DropdownMenu.Item>
          <DropdownMenu.Item className="menu-item" onSelect={onReveal}>
            {revealLabel}
          </DropdownMenu.Item>
          <DropdownMenu.Item className="menu-item" onSelect={onCopy}>
            {t("shortcuts.copyPath")}
          </DropdownMenu.Item>
          <DropdownMenu.Separator className="menu-separator" />
          <DropdownMenu.Item className="menu-item danger" onSelect={onDelete}>
            <Trash2 size={14} aria-hidden="true" />
            {t("history.delete")}
          </DropdownMenu.Item>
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
