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
import { useNavigate } from "react-router-dom";
import { api, isTauri } from "@/lib/api";
import { compactPath, formatBytes, formatDate, formatPercent } from "@/lib/format";
import { accounting } from "@/lib/accounting";
import { useAppStore } from "@/lib/store";
import { useResolvedTheme } from "@/lib/useResolvedTheme";
import { useListNavigation } from "@/hooks/useListNavigation";
import { copyPath } from "@/lib/clipboard";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { runsByLocation } from "@/lib/history";
import { liveLabelKey, liveState, type LiveStateKey } from "@/lib/live";
import { capacity } from "@/lib/capacity";
import { paletteFor } from "@/charts/colors";
import { useRescan } from "@/features/history/useRescan";
import ScanSettingsDialog from "@/features/scan/ScanSettingsDialog";
import Page from "@/app/Page";
import ContextMenu, { type ContextMenuEntry } from "@/components/ContextMenu";
import { LiveMark } from "@/components/LiveMark";
import type { HistoryEntry, VolumeInfo } from "@/lib/types";

/** The home panel is a glance: a handful of places, each with its latest run. */
const RECENT_LOCATIONS = 5;

export default function HomePage() {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const openWizard = useAppStore((state) => state.openWizard);
  const theme = useResolvedTheme();
  const info = useQuery({ queryKey: ["appInfo"], queryFn: api.appInfo, enabled: isTauri() });
  const volumes = useQuery({ queryKey: ["volumes"], queryFn: api.volumes, enabled: isTauri() });
  const history = useQuery({ queryKey: ["history"], queryFn: api.historyList, enabled: isTauri() });
  const locale = i18n.language;
  const rescan = useRescan();

  const recent = useMemo(() => {
    const runs = [...runsByLocation(history.data ?? []).values()];
    return runs.slice(0, RECENT_LOCATIONS).map((group) => ({
      scan: group[0]!,
      previous: group[1],
    }));
  }, [history.data]);

  const allVolumes = useMemo(() => volumes.data ?? [], [volumes.data]);
  const capacityData = useMemo(() => capacity(allVolumes), [allVolumes]);
  const palette = paletteFor(theme, capacityData.slices.length);
  const percent = capacityData.totalBytes
    ? formatPercent(capacityData.usedPercent / 100, locale)
    : null;
  const freeBytes = Math.max(0, capacityData.totalBytes - capacityData.usedBytes);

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

  const scanVolume = (volume: VolumeInfo) => {
    rescan({ roots: [volume.mount] });
  };

  const hasRuns = recent.length > 0;
  const showHeaderScan = history.isLoading || hasRuns;

  return (
    <Page
      className="home-page"
      header={
        <header className="page-head home-head">
          <div>
            <h1 className="display-title">{t("home.overview")}</h1>
            <p className="page-subtitle">{t("home.title")}</p>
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
            {showHeaderScan ? (
              <button type="button" className="button primary" onClick={() => openWizard()}>
                <ScanLine size={16} />
                {t("wizard.start")}
              </button>
            ) : null}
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

      <section
        className="home-summary"
        aria-label={t("home.capacityLabel", {
          used: formatBytes(capacityData.usedBytes, locale),
          total: formatBytes(capacityData.totalBytes, locale),
          percent: percent ?? "—",
        })}
      >
        <div className="capacity-figures">
          <p className="capacity-lead">
            <strong>
              {capacityData.totalBytes ? formatBytes(capacityData.usedBytes, locale) : "—"}
            </strong>
            <span>
              {capacityData.totalBytes
                ? t("home.usedOf", { total: formatBytes(capacityData.totalBytes, locale) })
                : t("home.volumes")}{" "}
              {capacityData.totalBytes ? "·" : null}{" "}
              {capacityData.totalBytes
                ? t("home.freeSpace", { free: formatBytes(freeBytes, locale) })
                : null}
            </span>
          </p>
          <p className="capacity-side">
            <strong>{percent ?? "—"}</strong>
            <span>{t("home.usedLabel")}</span>
          </p>
        </div>

        <div
          className={capacityData.slices.length ? "capacity-bar" : "capacity-bar is-empty"}
          role="img"
          aria-hidden="true"
        >
          {capacityData.slices.map((slice, index) => (
            <span
              key={slice.volume.id}
              className="capacity-segment"
              style={{
                inlineSize: `${slice.percent}%`,
                background: palette[index % palette.length],
              }}
            />
          ))}
        </div>

        <ul className="capacity-legend">
          {allVolumes.map((volume) => {
            const sliceIndex = capacityData.slices.findIndex(
              (slice) => slice.volume.id === volume.id,
            );
            const tone = sliceIndex >= 0 ? palette[sliceIndex % palette.length] : null;
            return (
              <li className="capacity-row" key={volume.id}>
                <span
                  className="capacity-swatch"
                  style={tone ? { background: tone } : undefined}
                  aria-hidden="true"
                />
                <span className="capacity-name">{volume.name || volume.mount}</span>
                <span className="capacity-mount" dir="ltr">
                  {volume.mount}
                </span>
                {volume.network ? <span className="capacity-tag">{t("home.networkVolume")}</span> : null}
                {volume.removable ? <span className="capacity-tag">{t("home.removable")}</span> : null}
                <span className="capacity-split" dir="ltr">
                  {formatBytes(volume.used_bytes, locale)} / {formatBytes(volume.total_bytes, locale)}
                </span>
                <button
                  type="button"
                  className="text-button capacity-scan"
                  onClick={() => scanVolume(volume)}
                >
                  {t("home.scanVolume")}
                </button>
              </li>
            );
          })}
        </ul>
      </section>

      <section className="home-recent">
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
            <h3>{t("home.noScans")}</h3>
            <p>{t("home.noScansBody")}</p>
            <button type="button" className="button primary small" onClick={() => openWizard()}>
              <ScanLine size={15} />
              {t("wizard.start")}
            </button>
          </div>
        ) : null}

        <div className="recent-list" ref={recentRef} onKeyDown={onRecentKeyDown}>
          {recent.map(({ scan, previous }) => {
            const path = scan.roots.map((root) => root.display_path).join(", ");
            const menuItems: ContextMenuEntry[] = [
              {
                label: scan.available ? t("common.open") : t("scan.rescan"),
                onSelect: () => openScan(scan),
              },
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
            ];
            return (
              <RecentRow
                key={scan.id}
                scan={scan}
                previous={previous}
                locale={locale}
                menuItems={menuItems}
                onOpen={() => openScan(scan)}
              />
            );
          })}
        </div>
      </section>
    </Page>
  );
}

function RecentRow({
  scan,
  previous,
  locale,
  onOpen,
  menuItems,
}: {
  scan: HistoryEntry;
  previous?: HistoryEntry;
  locale: string;
  onOpen: () => void;
  menuItems: ContextMenuEntry[];
}) {
  const { t } = useTranslation();
  const roots = scan.roots.map((root) => root.display_path);
  const path = roots.join(", ");
  const action = scan.available ? t("common.open") : t("scan.rescan");
  const live = liveState(scan.live, scan.available);
  const delta = previous ? scan.totals.allocated - previous.totals.allocated : 0;
  const space = accounting(scan.totals.allocated, scan.coverage.volume_used_bytes);
  const coverage = formatPercent(scan.coverage.scope_completeness, locale);

  return (
    <ContextMenu items={menuItems}>
      <button
        type="button"
        className="recent-row"
        title={`${action}: ${path}`}
        onClick={onOpen}
      >
        <span className="recent-main">
          <span className="recent-root" aria-hidden="true">
            {roots.map((root) => compactPath(root, 64)).join(", ")}
          </span>
          <span className="sr-only">{path}</span>
          <span className="recent-meta">
            <span>{formatDate(scan.created_at, locale)}</span>
            <RecentLive state={live} />
            {previous && delta !== 0 ? (
              <span className={delta > 0 ? "growth" : "shrink"} title={t("home.changeVsPrevious")}>
                {delta > 0 ? "+" : "−"}
                {formatBytes(Math.abs(delta), locale)} {t("home.changeVsPrevious")}
              </span>
            ) : null}
            {space.share === null ? (
              <span>{t("home.coverageLabel", { percent: coverage })}</span>
            ) : (
              <span title={t("home.accountedHint")}>
                {t("home.accounted", {
                  percent: formatPercent(space.share, locale, 0),
                  used: formatBytes(space.used, locale),
                })}
              </span>
            )}
            {scan.coverage.issue_count > 0 ? (
              <span className="coverage-warn">{t("scan.errors", { count: scan.coverage.issue_count })}</span>
            ) : null}
          </span>
        </span>
        <span className="recent-figures">
          <strong>{formatBytes(scan.totals.allocated, locale)}</strong>
        </span>
        <span className="recent-action">
          {action}
          {scan.available ? (
            <ArrowUpRight size={15} className="rtl-flip" aria-hidden="true" />
          ) : (
            <RefreshCw size={14} className="rtl-flip" aria-hidden="true" />
          )}
        </span>
      </button>
    </ContextMenu>
  );
}

function RecentLive({ state }: { state: LiveStateKey }) {
  const { t } = useTranslation();
  if (state === "record_only") return null;
  if (state === "watching") {
    return (
      <>
        <span className="live-dot" aria-hidden="true" />
        <span className="sr-only">{t(liveLabelKey(state))}</span>
      </>
    );
  }
  return (
    <span className="recent-live">
      <LiveMark state={state} />
      {t(liveLabelKey(state))}
    </span>
  );
}
