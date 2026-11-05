import { useEffect, useMemo } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowUpRight,
  FolderDown,
  FolderOpen,
  HardDrive,
  Loader2,
  RefreshCw,
  ScanLine,
  SlidersHorizontal,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api, isTauri } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import {
  compactPath,
  formatBytes,
  formatCount,
  formatDate,
  formatPercent,
  formatRelative,
  pluralize,
  tildePath,
} from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { useListNavigation } from "@/hooks/useListNavigation";
import { copyPath } from "@/lib/clipboard";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { runsByLocation } from "@/lib/history";
import {
  groupVolumes,
  usageLevel,
  volumeName,
  volumeTotals,
  volumeUsage,
  type VolumeGroup,
} from "@/lib/volumes";
import { liveLabelKey, liveState, type LiveStateKey } from "@/lib/live";
import { useRescan } from "@/features/history/useRescan";
import { useStartScan } from "@/features/scan/useStartScan";
import ScanSettingsDialog from "@/features/scan/ScanSettingsDialog";
import Page from "@/app/Page";
import ContextMenu, { type ContextMenuEntry } from "@/components/ContextMenu";
import EmptyState from "@/components/EmptyState";
import { LiveMark } from "@/components/LiveMark";
import { PayoffPanel, StartPanel } from "./HomeHero";
import "./home.css";
import type { CleanupScan, HistoryEntry, VolumeInfo } from "@/lib/types";

/** The home panel is a glance: a handful of places, each with its latest run. */
const RECENT_LOCATIONS = 5;

export default function HomePage() {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const info = useQuery({ queryKey: ["appInfo"], queryFn: api.appInfo, enabled: isTauri() });
  const volumes = useQuery({ queryKey: ["volumes"], queryFn: api.volumes, enabled: isTauri() });
  const history = useQuery({ queryKey: ["history"], queryFn: api.historyList, enabled: isTauri() });
  const summary = useQuery({
    queryKey: ["cleanupSummary"],
    queryFn: api.cleanupLastSummary,
    enabled: isTauri(),
  });
  const activity = useQuery({
    queryKey: ["cleanupActivity"],
    queryFn: api.cleanupActivity,
    enabled: isTauri(),
  });
  const locale = i18n.language;
  const rescan = useRescan();
  const { scan, choose, choosing } = useStartScan();

  const scans = useMemo(() => history.data ?? [], [history.data]);
  const recent = useMemo(() => {
    const runs = [...runsByLocation(scans).values()];
    return runs.slice(0, RECENT_LOCATIONS).map((group) => ({
      scan: group[0]!,
      previous: group[1],
    }));
  }, [scans]);

  const allVolumes = useMemo(() => volumes.data ?? [], [volumes.data]);
  const groups = useMemo(() => groupVolumes(allVolumes), [allVolumes]);
  const totals = useMemo(() => volumeTotals(allVolumes), [allVolumes]);
  const percent = totals.totalBytes
    ? formatPercent(totals.usedFraction, locale)
    : null;
  const capacityRest = totals.totalBytes
    ? t("home.capacityRest", {
        total: formatBytes(totals.totalBytes, locale),
        percent: percent ?? "—",
        free: formatBytes(totals.freeBytes, locale),
      })
    : null;
  const latest = recent[0]?.scan ?? null;
  const countLabel = (count: number, one: string, many: string) =>
    t(pluralize(count, one, many), { count: formatCount(count, locale) });
  const summaryLine = latest
    ? [
        countLabel(allVolumes.length, "home.volumeOne", "home.volumeMany"),
        countLabel(scans.length, "home.runOne", "home.runMany"),
        t("home.lastScanInline", {
          when: formatRelative(latest.created_at, locale),
        }),
      ].join(" · ")
    : capacityRest
      ? `${formatBytes(totals.usedBytes, locale)} ${capacityRest}`
      : t("home.noScans");
  const newestCleanup = latest?.available
    ? queryClient.getQueryData<CleanupScan>(["cleanupScan", latest.id])
    : undefined;
  const newestCached =
    newestCleanup?.categories.reduce(
      (sum, category) => sum + category.bytes,
      0,
    ) ?? 0;
  const summaryRecord = summary.data ?? null;
  const newestReclaimable =
    newestCached > 0
      ? newestCached
      : summaryRecord && latest && summaryRecord.scan_id === latest.id
        ? summaryRecord.bytes
        : 0;

  const firstRun = !history.isLoading && scans.length === 0;
  const homeVolume = useMemo(
    () => allVolumes.find((volume) => volume.is_home) ?? allVolumes[0] ?? null,
    [allVolumes],
  );
  const lastRunEntry = summaryRecord
    ? scans.find((entry) => entry.id === summaryRecord.scan_id)
    : undefined;
  const lastRunScope = summaryRecord?.scope.length
    ? summaryRecord.scope
    : (latest?.roots.map((root) => root.display_path) ?? []);
  const lastRunPath = lastRunScope[0] ?? null;
  const lastRunWhere = lastRunPath
    ? lastRunPath === (info.data?.home_dir ?? null)
      ? t("cleanup.homeFolder")
      : (volumeName(volumes.data, lastRunPath) ??
        tildePath(compactPath(lastRunPath, 48), info.data?.home_dir))
    : null;
  const lastRunAt = summaryRecord?.computed_at ?? latest?.created_at ?? null;
  const measuredBeforeLatest = Boolean(
    summaryRecord &&
      latest &&
      Date.parse(summaryRecord.computed_at) < Date.parse(latest.created_at),
  );

  const sinceLast = useMemo(() => {
    const newest = recent[0];
    if (!newest?.previous) return null;
    const delta = newest.scan.totals.allocated - newest.previous.totals.allocated;
    const floor = Math.max(100 * 1024 * 1024, newest.previous.totals.allocated * 0.01);
    return delta > floor ? delta : null;
  }, [recent]);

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
              message: errorMessage(error),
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
  const subtitle = firstRun
    ? t("home.firstRunBody")
    : sinceLast != null
      ? `${summaryLine} · ${t("home.sinceLastInline", { size: formatBytes(sinceLast, locale) })}`
      : summaryLine;

  const disksSection = isTauri() ? (
    <section className="home-disks" aria-labelledby="home-disks-heading">
      <div className="section-heading">
        <h2 id="home-disks-heading">{t("home.disks")}</h2>
        {totals.totalBytes ? (
          <span className="disk-total">
            {t("home.totalUsed", {
              used: formatBytes(totals.usedBytes, locale),
              total: formatBytes(totals.totalBytes, locale),
            })}
          </span>
        ) : null}
      </div>

      {volumes.isLoading ? (
        <div className="inline-loading">
          <Loader2 size={16} className="spin" />
          {t("common.loading")}
        </div>
      ) : null}

      {!volumes.isLoading && allVolumes.length === 0 ? (
        <EmptyState
          icon={HardDrive}
          title={t("home.noDisks")}
          body={t("home.noDisksBody")}
          action={{
            label: t("home.refreshDisks"),
            icon: RefreshCw,
            onClick: () => void volumes.refetch(),
          }}
        />
      ) : null}

      <ul className="disk-list">
        {groups.map((group) => (
          <DiskCard key={group.id} group={group} locale={locale} onScan={scanVolume} />
        ))}
      </ul>
    </section>
  ) : null;

  const recentSection = (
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


        <div className="recent-list" ref={recentRef} onKeyDown={onRecentKeyDown}>
          {recent.map(({ scan, previous }, index) => {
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
            const isNewest = index === 0;
            return (
              <RecentRow
                key={scan.id}
                scan={scan}
                previous={previous}
                locale={locale}
                volumes={volumes.data}
                reclaimable={isNewest ? newestReclaimable : 0}
                menuItems={menuItems}
                onOpen={() => openScan(scan)}
              />
            );
          })}
        </div>
      </section>
  );

  const reviewCleanup = () => {
    if (lastRunEntry?.available) {
      navigate(`/scan/${lastRunEntry.id}?tab=cleanup`);
      return;
    }
    if (latest?.available) {
      navigate(`/scan/${latest.id}?tab=cleanup`);
      return;
    }
    navigate("/cleanup");
  };

  const scanAgain = () => {
    if (latest) {
      rescan({ roots: latest.roots.map((root) => root.display_path), options: latest.options });
    } else {
      void choose();
    }
  };

  return (
    <Page
      className="home-page"
      header={
        <header className="page-head home-head">
          <div>
            <h1 className="display-title">
              {firstRun ? t("home.firstRunTitle") : t("home.overview")}
            </h1>
            <p className="page-subtitle">{subtitle}</p>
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
              <button
                type="button"
                className="button ghost"
                disabled={choosing}
                onClick={() => void choose()}
              >
                {choosing ? <Loader2 size={16} className="spin" /> : <FolderOpen size={16} />}
                {t("common.chooseFolder")}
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

      {isTauri() ? (
        firstRun ? (
          <StartPanel
            homeDir={info.data?.home_dir ?? null}
            commonDirs={info.data?.common_dirs ?? []}
            volume={homeVolume}
            locale={locale}
            choosing={choosing}
            onScan={(path) => scan([path])}
            onChoose={() => void choose()}
          />
        ) : (
          <PayoffPanel
            summary={summaryRecord}
            latestSize={latest?.totals.allocated ?? null}
            lastRunWhere={lastRunWhere}
            lastRunAt={lastRunAt}
            measuredBeforeLatest={measuredBeforeLatest}
            activity={activity.data ?? null}
            volume={homeVolume}
            locale={locale}
            busy={choosing}
            onReview={reviewCleanup}
            onScanAgain={scanAgain}
          />
        )
      ) : null}

      {disksSection}
      {firstRun ? null : recentSection}

      {isTauri() ? (
        <p className="home-hint">
          <FolderDown size={16} aria-hidden="true" />
          <span>{t("home.dropHint")}</span>
        </p>
      ) : null}
    </Page>
  );
}


function DiskCard({
  group,
  locale,
  onScan,
}: {
  group: VolumeGroup;
  locale: string;
  onScan: (volume: VolumeInfo) => void;
}) {
  const { t } = useTranslation();
  const grouped = group.volumes.length > 1;
  const label =
    group.name ||
    (group.index != null
      ? t("home.diskNumber", { number: formatCount(group.index, locale) })
      : group.network
        ? t("home.network")
        : t("home.disk"));
  const meta = grouped
    ? t(pluralize(group.volumes.length, "home.volumeOne", "home.volumeMany"), {
        count: formatCount(group.volumes.length, locale),
      })
    : null;

  return (
    <li className={grouped ? "disk-card is-grouped" : "disk-card"}>
      {grouped ? (
        <header className="disk-head">
          <HardDrive size={15} className="disk-head-glyph" aria-hidden="true" />
          <span className="disk-head-name">{label}</span>
          <span className="disk-head-meta">{meta}</span>
        </header>
      ) : null}
      <ul className="disk-volumes">
        {group.volumes.map((volume) => (
          <VolumeRow
            key={volume.id}
            volume={volume}
            locale={locale}
            onScan={() => onScan(volume)}
          />
        ))}
      </ul>
    </li>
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
  const usage = volumeUsage(volume);
  const level = usageLevel(usage);
  const name = volume.name || volume.mount;
  const tone = volume.network
    ? "network"
    : volume.removable
      ? "removable"
      : volume.is_home
        ? "home"
        : "disk";
  const details = [formatBytes(usage.totalBytes, locale), volume.file_system]
    .filter(Boolean)
    .join(" · ");

  return (
    <li className="disk-volume">
      <span className={`disk-glyph is-${tone}`} aria-hidden="true">
        <HardDrive size={18} />
      </span>
      <div className="disk-volume-main">
        <div className="disk-volume-head">
          <span className="disk-volume-name" title={name}>
            {name}
          </span>
          <span className="disk-volume-meta">
            <span>{details}</span>
            <span aria-hidden="true">·</span>
            <span className="disk-volume-mount" dir="ltr" title={volume.mount}>
              {volume.mount}
            </span>
            {volume.is_home ? (
              <span className="tag quiet">{t("home.home")}</span>
            ) : null}
            {volume.removable ? (
              <span className="tag">{t("home.removable")}</span>
            ) : null}
            {volume.network ? (
              <span className="tag">{t("home.networkVolume")}</span>
            ) : null}
          </span>
        </div>
      </div>
      <div className="disk-usage">
        <div className="disk-usage-track" aria-hidden="true">
          <span
            className="disk-usage-fill"
            data-level={level}
            style={{ inlineSize: `${usage.usedFraction * 100}%` }}
          />
        </div>
        <div className="disk-usage-legend">
          <span>
            {t("home.used", { size: formatBytes(usage.usedBytes, locale) })}
          </span>
          <span className={level === "ok" ? "disk-usage-free" : "disk-usage-free is-tight"}>
            {level === "ok"
              ? t("home.free", { size: formatBytes(usage.freeBytes, locale) })
              : t("home.diskPressure", { free: formatBytes(usage.freeBytes, locale) })}
          </span>
        </div>
      </div>
      <button
        type="button"
        className="button ghost small disk-scan"
        aria-label={t("home.scanVolumeName", { name })}
        onClick={onScan}
      >
        <ScanLine size={14} />
        {t("home.scan")}
      </button>
    </li>
  );
}

function RecentRow({
  scan,
  previous,
  locale,
  volumes,
  reclaimable,
  onOpen,
  menuItems,
}: {
  scan: HistoryEntry;
  previous?: HistoryEntry;
  locale: string;
  volumes: readonly VolumeInfo[] | undefined;
  reclaimable: number;
  onOpen: () => void;
  menuItems: ContextMenuEntry[];
}) {
  const { t } = useTranslation();
  const roots = scan.roots.map((root) => root.display_path);
  const names = scan.roots.map((root) => volumeName(volumes, root.display_path));
  const path = roots.join(", ");
  const labels = roots.map((root, index) => names[index] ?? compactPath(root, 64));
  const accessible = roots.map((root, index) => names[index] ?? root).join(", ");
  const action = scan.available ? t("common.open") : t("scan.rescan");
  const live = liveState(scan.live, scan.available);
  const delta = previous ? scan.totals.allocated - previous.totals.allocated : 0;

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
            {labels.join(", ")}
          </span>
          <span className="sr-only">{accessible}</span>
          <span className="recent-meta">
            <span>{formatDate(scan.created_at, locale)}</span>
            <RecentLive state={live} />
            {previous && delta !== 0 ? (
              <span className={delta > 0 ? "growth" : "shrink"} title={t("home.changeVsPrevious")}>
                {delta > 0 ? "+" : "−"}
                {formatBytes(Math.abs(delta), locale)} {t("home.changeVsPrevious")}
              </span>
            ) : null}
            {scan.coverage.issue_count > 0 ? (
              <span className="coverage-warn">{t("scan.errors", { count: scan.coverage.issue_count })}</span>
            ) : null}
            {reclaimable > 0 ? (
              <span>
                {t("scan.reclaimable", {
                  size: formatBytes(reclaimable, locale),
                })}
              </span>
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
