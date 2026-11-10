import { useEffect, useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowRight,
  ArrowUpRight,
  Cloud,
  FolderDown,
  ShieldCheck,
  FolderOpen,
  HardDrive,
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
  signedText,
  tildePath,
} from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { useListNavigation } from "@/hooks/useListNavigation";
import { copyPath } from "@/lib/clipboard";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { runsByLocation, runsForPath, volumeLocationKeys } from "@/lib/history";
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
import { useRemoteScan } from "@/features/connections/useRemoteScan";
import {
  isReadOnlyVolumeSummary,
  isRemoteSummary,
  originLabel,
  rootLabel,
  sourceLabel,
} from "@/lib/remote";
import { useStartScan } from "@/features/scan/useStartScan";
import ScanSettingsDialog from "@/features/scan/ScanSettingsDialog";
import RemoteScanDialog from "@/features/connections/RemoteScanDialog";
import Page from "@/app/Page";
import ContextMenu, { type ContextMenuEntry } from "@/components/ContextMenu";
import EmptyState from "@/components/EmptyState";
import PageFooter from "@/components/PageFooter";
import { LiveMark } from "@/components/LiveMark";
import { PayoffPanel, StartPanel } from "./HomeHero";
import "./home.css";
import type { CleanupScan, HistoryEntry, VolumeInfo } from "@/lib/types";

import Button from "@/components/Button";
import TextButton from "@/components/TextButton";
import Tag from "@/components/Tag";
import Spinner from "@/components/Spinner";
import PageHeader from "@/components/PageHeader";
import LoadingState from "@/components/LoadingState";
/**
 * The home panel is a glance: the three latest places, each with its latest
 * run. Whole-volume runs stay on their disk rows instead.
 */
const RECENT_LOCATIONS = 3;

export default function HomePage() {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const info = useQuery({
    queryKey: ["appInfo"],
    queryFn: api.appInfo,
    enabled: isTauri(),
  });
  const volumes = useQuery({
    queryKey: ["volumes"],
    queryFn: api.volumes,
    enabled: isTauri(),
  });
  const history = useQuery({
    queryKey: ["history"],
    queryFn: api.historyList,
    enabled: isTauri(),
  });
  const summary = useQuery({
    queryKey: ["cleanupSummary"],
    queryFn: api.cleanupLastSummary,
    enabled: isTauri(),
  });
  const locale = i18n.language;
  const rescan = useRescan();
  const { openOrigin } = useRemoteScan();
  const { scan, choose, choosing } = useStartScan();
  const [remoteOpen, setRemoteOpen] = useState(false);

  const scans = useMemo(() => history.data ?? [], [history.data]);
  const allVolumes = useMemo(() => volumes.data ?? [], [volumes.data]);
  const runsByPath = useMemo(() => runsByLocation(scans), [scans]);
  const byLocation = useMemo(() => [...runsByPath], [runsByPath]);
  const volumeKeys = useMemo(
    () => volumeLocationKeys(allVolumes.map((volume) => volume.mount)),
    [allVolumes],
  );
  const recent = useMemo(
    () =>
      byLocation
        .filter(([key]) => !volumeKeys.has(key))
        .slice(0, RECENT_LOCATIONS)
        .map(([, runs]) => ({
          scan: runs[0]!,
          previous: runs[1],
        })),
    [byLocation, volumeKeys],
  );
  const latestRuns = useMemo(() => byLocation[0]?.[1] ?? [], [byLocation]);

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
  const latest = latestRuns[0] ?? null;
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
  const latestReadOnly = isReadOnlyVolumeSummary(latest);
  const newestReclaimable = latestReadOnly
    ? 0
    : newestCached > 0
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
  const lastRunWhere =
    latest && isRemoteSummary(latest) && latest.origin && !summaryRecord
      ? originLabel(latest.origin)
      : lastRunPath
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
    const newest = latestRuns[0];
    const previous = latestRuns[1];
    if (!newest || !previous) return null;
    const delta = newest.totals.allocated - previous.totals.allocated;
    const floor = Math.max(100 * 1024 * 1024, previous.totals.allocated * 0.01);
    return delta > floor ? delta : null;
  }, [latestRuns]);

  const openScan = (scan: HistoryEntry) => {
    if (scan.available) navigate(`/scan/${scan.id}`);
    else if (isRemoteSummary(scan)) {
      if (scan.origin) openOrigin(scan.origin);
    } else {
      rescan({
        roots: scan.roots.map((root) => root.display_path),
        options: scan.options,
      });
    }
  };

  useEffect(() => {
    if (info.data?.startup_scan) {
      const tab = info.data.startup_tab;
      navigate(
        `/scan/${info.data.startup_scan}${tab ? `?tab=${encodeURIComponent(tab)}` : ""}`,
      );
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
        <LoadingState size={16} label={t("common.loading")} />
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
          <DiskCard
            key={group.id}
            group={group}
            locale={locale}
            onScan={scanVolume}
            onOpen={openScan}
            runs={runsByPath}
          />
        ))}
      </ul>
    </section>
  ) : null;

  const recentSection = (
    <section className="home-recent">
      <div className="section-heading">
        <h2>{t("home.recent")}</h2>
        <TextButton type="button" onClick={() => navigate("/history")}>
          {t("nav.history")}{" "}
          <ArrowRight size={14} className="rtl-flip" aria-hidden="true" />
        </TextButton>
      </div>

      {history.isLoading || volumes.isLoading ? (
        <LoadingState size={16} label={t("common.loading")} />
      ) : recent.length === 0 ? (
        <p className="recent-empty">{t("home.volumeRunsAbove")}</p>
      ) : (
        <div
          className="recent-list"
          ref={recentRef}
          onKeyDown={onRecentKeyDown}
        >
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
                volumes={volumes.data}
                reclaimable={scan.id === latest?.id ? newestReclaimable : 0}
                menuItems={menuItems}
                onOpen={() => openScan(scan)}
              />
            );
          })}
        </div>
      )}
    </section>
  );

  const reviewCleanup = () => {
    if (latestReadOnly) return;
    if (summaryRecord) {
      // A figure from a saved run opens that run; a figure from a smart scan
      // lives on the cleanup page, which owns session scans.
      if (lastRunEntry?.available)
        navigate(`/scan/${lastRunEntry.id}?tab=cleanup`);
      else navigate("/cleanup");
      return;
    }
    if (latest?.available && !isRemoteSummary(latest)) {
      navigate(`/scan/${latest.id}?tab=cleanup`);
      return;
    }
    navigate("/cleanup");
  };

  return (
    <Page
      className="home-page"
      header={
        <PageHeader
          className="home-head"
          title={firstRun ? t("home.firstRunTitle") : t("home.overview")}
          subtitle={subtitle}
        >
          <div className="head-actions">
            <ScanSettingsDialog
              trigger={
                <Button type="button" variant="ghost">
                  <SlidersHorizontal size={16} />
                  {t("home.scanSettings")}
                </Button>
              }
            />
            <Button
              type="button"
              onClick={() => setRemoteOpen(true)}
              variant="ghost"
            >
              <Cloud size={16} />
              {t("home.remoteButton")}
            </Button>
            <Button
              type="button"
              disabled={choosing}
              onClick={() => void choose()}
              variant="ghost"
            >
              {choosing ? <Spinner size={16} /> : <FolderOpen size={16} />}
              {t("common.chooseFolder")}
            </Button>
          </div>
        </PageHeader>
      }
    >
      {!isTauri() ? (
        <section className="unavailable-panel">
          <HardDrive size={22} />
          <div>
            <h2>{t("errors.notTauri")}</h2>
            <p>{t("errors.notTauriBody")}</p>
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
            onRemote={() => setRemoteOpen(true)}
          />
        ) : (
          <PayoffPanel
            summary={summaryRecord}
            readOnly={latestReadOnly}
            latestSize={latest?.totals.allocated ?? null}
            lastRunWhere={lastRunWhere}
            lastRunAt={lastRunAt}
            measuredBeforeLatest={measuredBeforeLatest}
            locale={locale}
            busy={choosing}
            onReview={reviewCleanup}
          />
        )
      ) : null}

      {disksSection}
      {firstRun ? null : recentSection}

      {isTauri() ? (
        <PageFooter
          icon={FolderDown}
          note={t("home.dropHint")}
          trust={{ icon: ShieldCheck, label: t("home.localOnly") }}
        />
      ) : null}
      <RemoteScanDialog open={remoteOpen} onOpenChange={setRemoteOpen} />
    </Page>
  );
}

function DiskCard({
  group,
  locale,
  onScan,
  onOpen,
  runs,
}: {
  group: VolumeGroup;
  locale: string;
  onScan: (volume: VolumeInfo) => void;
  onOpen: (scan: HistoryEntry) => void;
  runs: Map<string, HistoryEntry[]>;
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
        {group.volumes.map((volume) => {
          const recorded = runsForPath(runs, volume.mount);
          return (
            <VolumeRow
              key={volume.id}
              volume={volume}
              locale={locale}
              run={recorded?.[0]}
              onScan={() => onScan(volume)}
              onOpen={onOpen}
            />
          );
        })}
      </ul>
    </li>
  );
}

function VolumeRow({
  volume,
  locale,
  run,
  onScan,
  onOpen,
}: {
  volume: VolumeInfo;
  locale: string;
  run?: HistoryEntry;
  onScan: () => void;
  onOpen: (scan: HistoryEntry) => void;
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
  const live = run ? liveState(run.live, run.available) : null;
  const liveShown =
    live === "watching" || live === "paused" || live === "out_of_sync";
  const action = run?.available ? "open" : run ? "rescan" : "scan";
  const actionName =
    action === "open"
      ? t("home.openVolumeName", { name })
      : action === "rescan"
        ? t("home.rescanVolumeName", { name })
        : t("home.scanVolumeName", { name });
  const actionText =
    action === "open"
      ? t("common.open")
      : action === "rescan"
        ? t("scan.rescan")
        : t("home.scan");

  return (
    <li className="disk-volume">
      <span className={`disk-glyph is-${tone}`} aria-hidden="true">
        <HardDrive size={18} />
      </span>
      <div className="disk-volume-main">
        <div className="disk-volume-head">
          <div className="disk-volume-title">
            <span className="disk-volume-name" title={name}>
              {name}
            </span>
            {run ? (
              <span className="disk-volume-run">
                <span className="disk-volume-run-text">
                  {t("home.scannedWhen", {
                    when: formatRelative(run.created_at, locale),
                  })}
                </span>
                {liveShown ? <LiveBadge state={live} /> : null}
              </span>
            ) : null}
          </div>
          <span className="disk-volume-meta">
            <span>{details}</span>
            <span aria-hidden="true">·</span>
            <span className="disk-volume-mount" dir="ltr" title={volume.mount}>
              {volume.mount}
            </span>
            {volume.is_home ? <Tag tone="quiet">{t("home.home")}</Tag> : null}
            {volume.removable ? <Tag>{t("home.removable")}</Tag> : null}
            {volume.network ? <Tag>{t("home.networkVolume")}</Tag> : null}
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
          <span
            className={
              level === "ok" ? "disk-usage-free" : "disk-usage-free is-tight"
            }
          >
            {level === "ok"
              ? t("home.free", { size: formatBytes(usage.freeBytes, locale) })
              : t("home.diskPressure", {
                  free: formatBytes(usage.freeBytes, locale),
                })}
          </span>
        </div>
      </div>
      <Button
        type="button"
        aria-label={actionName}
        onClick={action === "open" && run ? () => onOpen(run) : onScan}
        variant="ghost"
        size="sm"
        className="disk-scan"
      >
        {action === "open" ? (
          <ArrowUpRight size={14} className="rtl-flip" aria-hidden="true" />
        ) : action === "rescan" ? (
          <RefreshCw size={14} className="rtl-flip" aria-hidden="true" />
        ) : (
          <ScanLine size={14} aria-hidden="true" />
        )}
        {actionText}
      </Button>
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
  const names = scan.roots.map((root) =>
    root.source && root.source !== "local"
      ? rootLabel(root)
      : (volumeName(volumes, root.display_path) ?? rootLabel(root)),
  );
  const path = roots.join(", ");
  const labels = roots.map(
    (root, index) => names[index] ?? compactPath(root, 64),
  );
  const accessible = roots
    .map((root, index) => names[index] ?? root)
    .join(", ");
  const remote = isRemoteSummary(scan);
  const action = scan.available
    ? t("common.open")
    : remote
      ? t("connections.reconnectTitle")
      : t("scan.rescan");
  const live = liveState(scan.live, scan.available);
  const delta = previous
    ? scan.totals.allocated - previous.totals.allocated
    : 0;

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
            {remote && scan.roots[0] ? (
              <Tag tone="quiet">{sourceLabel(scan.roots[0])}</Tag>
            ) : null}
            <LiveBadge state={live} />
            {previous && delta !== 0 ? (
              <span
                className={delta > 0 ? "growth" : "shrink"}
                title={t("home.changeVsPrevious")}
              >
                {signedText(
                  delta > 0 ? "+" : "−",
                  formatBytes(Math.abs(delta), locale),
                )}{" "}
                {t("home.changeVsPrevious")}
              </span>
            ) : null}
            {scan.coverage.issue_count > 0 ? (
              <span className="coverage-warn">
                {t("scan.errors", { count: scan.coverage.issue_count })}
              </span>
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

function LiveBadge({ state }: { state: LiveStateKey }) {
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
