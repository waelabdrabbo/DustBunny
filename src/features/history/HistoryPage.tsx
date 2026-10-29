import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useState } from "react";
import { ArrowUpRight, GitCompareArrows, Loader2, Pin, RefreshCw, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import { cn, formatBytes, formatDate, formatDuration, formatPercent } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { useListNavigation } from "@/hooks/useListNavigation";
import { confirmDestructive } from "@/lib/confirm";
import { copyPath, createContextMenuHandler } from "@/lib/native-context-menu";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useRescan } from "./useRescan";
import Page from "@/app/Page";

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
  const rescan = useRescan();
  const openScan = (scan: (typeof scans)[number]) => {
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
    itemSelector: ".history-card-main",
  });
  const [baseId, setBaseId] = useState("");
  const [targetId, setTargetId] = useState("");

  useEffect(() => {
    if (scans.length >= 2) {
      setTargetId((current) => current || scans[0]!.id);
      setBaseId((current) => current || scans[1]!.id);
    }
  }, [scans]);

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
          <div className="history-summary-chip">
            <span>{scans.length}</span>
            <small>{t("settings.snapshots")}</small>
          </div>
        </header>
      }
    >
      {history.isLoading ? (
        <div className="inline-loading">
          <Loader2 size={18} className="spin" />
          {t("common.loading")}
        </div>
      ) : null}

      {!history.isLoading && scans.length === 0 ? (
        <div className="empty-panel large">
          <ClockIcon />
          <h2>{t("history.empty")}</h2>
          <p>{t("history.emptyBody")}</p>
          <button type="button" className="button primary" onClick={() => navigate("/")}>
            {t("wizard.start")}
          </button>
        </div>
      ) : null}

      {scans.length >= 2 ? (
        <section className="compare-bar">
          <div className="compare-bar-title">
            <GitCompareArrows size={17} />
            <div>
              <strong>{t("history.compare")}</strong>
              <span>{t("history.compareSelect")}</span>
            </div>
          </div>
          <select className="select compact" value={baseId} onChange={(event) => setBaseId(event.target.value)} aria-label={t("history.compareSelect")}>
            {scans.map((scan) => (
              <option key={scan.id} value={scan.id}>
                {formatDate(scan.created_at, locale)} · {scan.roots[0]?.display_path ?? scan.id}
              </option>
            ))}
          </select>
          <span className="compare-arrow">→</span>
          <select className="select compact" value={targetId} onChange={(event) => setTargetId(event.target.value)} aria-label={t("history.compareSelect")}>
            {scans.map((scan) => (
              <option key={scan.id} value={scan.id}>
                {formatDate(scan.created_at, locale)} · {scan.roots[0]?.display_path ?? scan.id}
              </option>
            ))}
          </select>
          <button
            type="button"
            className="button primary small"
            disabled={!baseId || !targetId || baseId === targetId}
            onClick={() => navigate(`/compare/${baseId}/${targetId}`)}
          >
            {t("history.compare")}
          </button>
        </section>
      ) : null}

      <div className="history-page-list" ref={containerRef} onKeyDown={onKeyDown}>
        {scans.map((scan, index) => {
          const previous = scans[index + 1];
          const rootPath = scan.roots[0]?.display_path ?? "";
          const contextMenu = createContextMenuHandler("history-card", [
            {
              id: "open",
              label: scan.available ? t("common.open") : t("scan.rescan"),
              action: () => openScan(scan),
            },
            {
              id: "reveal",
              label: revealLabel,
              enabled: Boolean(rootPath),
              action: () => void api.revealPath(rootPath),
            },
            {
              id: "copy-path",
              label: t("shortcuts.copyPath"),
              enabled: Boolean(rootPath),
              action: () => void copyPath(rootPath),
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
            <article className="history-card" key={scan.id} onContextMenu={contextMenu}>
              <button type="button" className="history-card-main" onClick={() => openScan(scan)}>
                <div className="history-card-index">{String(index + 1).padStart(2, "0")}</div>
                <div className="history-card-copy">
                  <div className="history-card-title">
                    <span dir="auto">{scan.roots.map((root) => root.display_path).join(", ")}</span>
                    {scan.pinned ? <span className="tag">{t("history.pinned")}</span> : null}
                    {scan.available ? null : <span className="tag">{t("history.recordOnly")}</span>}
                    {scan.available && scan.live.enabled ? (
                      <span className="tag live">{t("history.live")}</span>
                    ) : null}
                    {scan.coverage.confidence !== "high" ? (
                      <span className={cn("tag", scan.coverage.confidence === "low" ? "danger" : "warning")}>
                        {t(`coverage.${scan.coverage.confidence}`)}
                      </span>
                    ) : null}
                  </div>
                  <div className="history-card-meta">
                    <span>{formatDate(scan.created_at, locale)}</span>
                    <span>{formatDuration(scan.duration_ms)}</span>
                    <span>{scan.coverage.issue_count} issues</span>
                    {previous ? (
                      <span className={scan.totals.allocated >= previous.totals.allocated ? "growth" : "shrink"}>
                        {scan.totals.allocated >= previous.totals.allocated ? "+" : "−"}
                        {formatBytes(Math.abs(scan.totals.allocated - previous.totals.allocated), locale)}
                      </span>
                    ) : null}
                  </div>
                </div>
                <div className="history-card-figures">
                  <strong>{formatBytes(scan.totals.allocated, locale)}</strong>
                  <span>{formatPercent(scan.coverage.scope_completeness, locale)} coverage</span>
                </div>
                {scan.available ? (
                  <ArrowUpRight size={16} className="rtl-flip" />
                ) : (
                  <RefreshCw size={15} className="rtl-flip" aria-hidden="true" />
                )}
              </button>
              <div className="history-card-actions">
                <button
                  type="button"
                  className="icon-button tiny"
                  onClick={() => pin.mutate({ id: scan.id, pinned: !scan.pinned })}
                  aria-label={scan.pinned ? t("history.unpin") : t("history.pin")}
                  title={scan.pinned ? t("history.unpin") : t("history.pin")}
                >
                  <Pin size={14} className={scan.pinned ? "is-pinned" : ""} />
                </button>
                <button
                  type="button"
                  className="icon-button tiny danger"
                  onClick={() => deleteScan(scan.id)}
                  aria-label={t("history.delete")}
                  title={t("history.delete")}
                >
                  <Trash2 size={14} />
                </button>
              </div>
            </article>
          );
        })}
      </div>
    </Page>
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
