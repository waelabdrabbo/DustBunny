import { useEffect, useMemo } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  ArrowUpRight,
  HardDrive,
  Loader2,
  RefreshCw,
  ScanLine,
  SlidersHorizontal,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import type { CSSProperties } from "react";
import { useNavigate } from "react-router-dom";
import { api, isTauri } from "@/lib/api";
import { cn, formatBytes, formatDate, formatPercent } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { useListNavigation } from "@/hooks/useListNavigation";
import { copyPath, createContextMenuHandler } from "@/lib/native-context-menu";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { latestPerLocation } from "@/lib/history";
import { useRescan } from "@/features/history/useRescan";
import ScanSettingsDialog from "@/features/scan/ScanSettingsDialog";
import Page from "@/app/Page";
import type { HistoryEntry, VolumeInfo } from "@/lib/types";

/** The home panel is a glance: a handful of places, each with its latest run. */
const RECENT_LOCATIONS = 5;

export default function HomePage() {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const openWizard = useAppStore((state) => state.openWizard);
  const info = useQuery({ queryKey: ["appInfo"], queryFn: api.appInfo, enabled: isTauri() });
  const volumes = useQuery({ queryKey: ["volumes"], queryFn: api.volumes, enabled: isTauri() });
  const history = useQuery({ queryKey: ["history"], queryFn: api.historyList, enabled: isTauri() });
  const locale = i18n.language;
  const rescan = useRescan();
  const recent = useMemo(
    () => latestPerLocation(history.data ?? [], RECENT_LOCATIONS),
    [history.data],
  );
  const openScan = (scan: HistoryEntry) => {
    if (scan.available) navigate(`/scan/${scan.id}`);
    else rescan({ roots: scan.roots.map((root) => root.display_path), options: scan.options });
  };

  useEffect(() => {
    if (info.data?.startup_scan) {
      const tab = info.data.startup_tab;
      navigate(`/scan/${info.data.startup_scan}${tab ? `?tab=${encodeURIComponent(tab)}` : ""}`);
    }
  }, [info.data?.startup_scan, info.data?.startup_tab, navigate]);

  useEffect(() => {
    if (!info.data?.startup_path) return;
    // Let the global scan event listeners mount before auto-starting.

    let active = true;
    const startupPath = info.data.startup_path;
    const timer = window.setTimeout(() => {
      void api
        .startScan({ roots: [startupPath], save: true })
        .then((summary) => {
          if (active) navigate(`/scan/${summary.id}`);
        })
        .catch((error) => {
          if (active) {
            useAppStore.getState().toast({
              title: t("errors.scanStart"),
              message: String(error),
              tone: "danger",
            });
          }
        });
    }, 700);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [info.data?.startup_path, navigate, t]);

  const revealLabel = useRevealLabel();
  const { containerRef: recentRef, onKeyDown: onRecentKeyDown } =
    useListNavigation<HTMLDivElement>({ itemSelector: ".recent-row" });

  const allVolumes = volumes.data ?? [];
  const total = allVolumes.reduce((sum, volume) => sum + volume.total_bytes, 0);
  const used = allVolumes.reduce((sum, volume) => sum + volume.used_bytes, 0);
  const usedFraction = total ? used / total : 0;

  const scanVolume = (volume: VolumeInfo) => {
    rescan({ roots: [volume.mount] });
  };

  return (
    <Page
      className="home-page"
      header={
        <header className="page-head home-head">
          <div>
            <h1 className="display-title">{t("home.title")}</h1>
            <p className="page-subtitle">{t("home.subtitle")}</p>
          </div>
          <div className="head-actions">
            <ScanSettingsDialog
              trigger={
                <button type="button" className="button ghost">
                  <SlidersHorizontal size={16} />
                  {t("home.scanSettings")}
                </button>
              }
            />
            <button type="button" className="button primary" onClick={() => openWizard()}>
              <ScanLine size={16} />
              {t("wizard.start")}
            </button>
          </div>
        </header>
      }
    >
      {!isTauri() ? (
        <section className="panel unavailable-panel">
          <HardDrive size={22} />
          <div>
            <h2>{t("errors.notTauri")}</h2>
            <p>
              Run <code>pnpm tauri:dev</code> to open the desktop app. This browser preview has no
              access to the scanner.
            </p>
          </div>
        </section>
      ) : null}

      <section className="home-summary">
        <div className="hero-orbit" aria-hidden="true">
          <div
            className="hero-ring"
            style={{ "--used": `${Math.max(3, usedFraction * 100)}%` } as CSSProperties}
          >
            <div className="hero-core">
              <span className="hero-core-label">{formatPercent(usedFraction, locale)}</span>
              <span className="hero-core-sub">{t("home.usedLabel")}</span>
            </div>
          </div>
        </div>
        <div className="hero-stat">
          <span className="micro-label">{t("home.totalAcrossAll")}</span>
          <strong className="hero-number">{formatBytes(used, locale)}</strong>
          <span className="hero-detail">
            {t("home.freeOf", {
              free: formatBytes(Math.max(0, total - used), locale),
              total: formatBytes(total, locale),
            })}
          </span>
        </div>
      </section>

      <div className="home-columns">
        <section className="ledger-section">
          <div className="section-heading">
            <h2>{t("home.volumes")}</h2>
            <span className="section-count">{allVolumes.length}</span>
          </div>
          <div className="volume-ledger">
            {volumes.isLoading ? (
              <div className="inline-loading">
                <Loader2 size={16} className="spin" />
                {t("common.loading")}
              </div>
            ) : null}
            {volumes.isError ? (
              <p className="form-error">{String(volumes.error)}</p>
            ) : null}
            {allVolumes.map((volume) => (
              <VolumeRow
                key={volume.id}
                volume={volume}
                locale={locale}
                onScan={() => scanVolume(volume)}
              />
            ))}
          </div>
        </section>

        <section className="ledger-section">
          <div className="section-heading">
            <h2>{t("home.recent")}</h2>
            <button type="button" className="text-button" onClick={() => navigate("/history")}>
              {t("nav.history")} <span aria-hidden="true">→</span>
            </button>
          </div>
          {history.isLoading ? (
            <div className="inline-loading">
              <Loader2 size={16} className="spin" />
              {t("common.loading")}
            </div>
          ) : null}
          {(history.data ?? []).length === 0 && !history.isLoading ? (
            <div className="empty-panel">
              <span className="empty-bunny" aria-hidden="true">
                ⌁
              </span>
              <h3>{t("home.noScans")}</h3>
              <p>{t("home.noScansBody")}</p>
              <button type="button" className="button primary small" onClick={() => openWizard()}>
                <ScanLine size={15} />
                {t("wizard.start")}
              </button>
            </div>
          ) : null}
          <div className="recent-list" ref={recentRef} onKeyDown={onRecentKeyDown}>
            {recent.map((scan) => {
              const path = scan.roots[0]?.display_path ?? "";
              const contextMenu = createContextMenuHandler("recent-scan", [
                {
                  id: "open",
                  label: scan.available ? t("common.open") : t("scan.rescan"),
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
              ]);
              return (
                <RecentScan
                  key={scan.id}
                  scan={scan}
                  locale={locale}
                  onOpen={() => openScan(scan)}
                  contextMenu={contextMenu}
                />
              );
            })}
          </div>
        </section>
      </div>
    </Page>
  );
}

function VolumeRow({
  volume,
  locale,
  onScan,
}: {
  volume: VolumeInfo;
  locale: string;
  onScan: () => void;
}) {
  const { t } = useTranslation();
  const fraction = volume.total_bytes ? volume.used_bytes / volume.total_bytes : 0;
  const tone = fraction > 0.9 ? "critical" : fraction > 0.75 ? "warn" : "ok";
  return (
    <div className="volume-row">
      <div className={cn("volume-glyph", tone)}>
        <HardDrive size={17} />
      </div>
      <div className="volume-main">
        <div className="volume-line">
          <span className="volume-name">{volume.name || volume.mount}</span>
          <span className="volume-tags">
            {volume.network ? <span className="tag">{t("home.networkVolume")}</span> : null}
            {volume.removable ? <span className="tag">{t("home.removable")}</span> : null}
            <span className="tag quiet">{volume.file_system}</span>
          </span>
        </div>
        <div className="volume-meta">
          <span>{volume.mount}</span>
          <span className="volume-figures" dir="ltr">
            {formatBytes(volume.used_bytes, locale)} / {formatBytes(volume.total_bytes, locale)}
          </span>
        </div>
        <div className={cn("usage-track", tone)}>
          <span style={{ width: `${Math.min(100, fraction * 100)}%` }} />
        </div>
      </div>
      <button type="button" className="button subtle small volume-scan" onClick={onScan}>
        <ScanLine size={14} />
        {t("home.scanVolume")}
      </button>
    </div>
  );
}

function RecentScan({
  scan,
  locale,
  onOpen,
  contextMenu,
}: {
  scan: HistoryEntry;
  locale: string;
  onOpen: () => void;
  contextMenu?: (event: React.MouseEvent) => void;
}) {
  const { t } = useTranslation();
  return (
    <button
      type="button"
      className="recent-row"
      title={scan.available ? t("common.open") : t("scan.rescan")}
      onClick={onOpen}
      onContextMenu={contextMenu}
    >
      <div className="recent-copy">
        <span className="recent-root" dir="auto">
          {scan.roots.map((root) => root.display_path).join(", ")}
        </span>
        <span className="recent-meta">
          {formatDate(scan.created_at, locale)}
          {scan.available && scan.live.enabled ? <span className="live-dot" /> : null}
          {scan.coverage.confidence === "high" ? null : (
            <span className="coverage-warn">{t("scan.errors", { count: scan.coverage.issue_count })}</span>
          )}
        </span>
      </div>
      <div className="recent-figures">
        <strong>{formatBytes(scan.totals.allocated, locale)}</strong>
        <span>{formatPercent(scan.coverage.scope_completeness, locale)}</span>
      </div>
      {scan.available ? (
        <ArrowUpRight size={16} className="rtl-flip recent-arrow" />
      ) : (
        <RefreshCw size={15} className="rtl-flip recent-arrow" aria-hidden="true" />
      )}
    </button>
  );
}
