import { Fragment, useEffect, useMemo, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowUpRightIcon,
  ArrowsClockwiseIcon,
  CheckCircleIcon,
  FolderOpenIcon,
  HandGrabbingIcon,
  HardDriveIcon,
  ScanIcon,
  SlidersHorizontalIcon,
  TrashIcon,
  WarningCircleIcon,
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
  formatRelative,
  signedText,
} from "@/lib/format";
import { useFeedback } from "@/lib/feedback";
import { useAppStore } from "@/lib/store";
import { useRowFeedback } from "@/lib/useRowFeedback";
import { useListNavigation } from "@/hooks/useListNavigation";
import { copyPath } from "@/lib/clipboard";
import { useRevealLabel } from "@/lib/useNativeLabels";
import {
  pathKey,
  runsByLocation,
  runsForPath,
  volumeLocationKeys,
} from "@/lib/history";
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
import { useDeleteLocation } from "@/features/history/useDeleteLocation";
import { useAccessStatus } from "@/features/access/useAccessStatus";
import { useRemoteScan } from "@/features/connections/useRemoteScan";
import {
  isReadOnlyVolumeSummary,
  isRemoteSummary,
  rootLabel,
  sourceLabel,
} from "@/lib/remote";
import { useStartScan } from "@/features/scan/useStartScan";
import AccessNotice from "@/features/access/AccessNotice";
import ScanSettingsDialog from "@/features/scan/ScanSettingsDialog";
import RemoteScanDialog from "@/features/connections/RemoteScanDialog";
import HistoryDialog from "@/features/history/HistoryDialog";
import Page from "@/app/Page";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import { ChipButton } from "@/components/Chip";
import ContextMenu, { type ContextMenuEntry } from "@/components/ContextMenu";
import DialogActions from "@/components/DialogActions";
import DialogShell from "@/components/DialogShell";
import EmptyState from "@/components/EmptyState";
import { LiveMark } from "@/components/LiveMark";
import Notice from "@/components/Notice";
import StatList, { type Stat } from "@/components/StatList";
import { StartPanel } from "./HomeHero";
import "./home.css";
import type {
  CleanupScan,
  DiskHealth,
  HistoryEntry,
  ScanSummary,
  VolumeInfo,
} from "@/lib/types";

import { fileTypeColor } from "@/charts/lenses";
import { useResolvedTheme } from "@/lib/useResolvedTheme";
import Tooltip from "@/components/Tooltip";
import IconButton from "@/components/IconButton";
import TextButton from "@/components/TextButton";
import RetryAction from "@/components/RetryAction";
import Tag from "@/components/Tag";
import Spinner from "@/components/Spinner";
import RowFeedback from "@/components/RowFeedback";
import PageHeader from "@/components/PageHeader";
import SectionHeading from "@/components/SectionHeading";
import SizeFigure from "@/components/SizeFigure";

/**
 * The home panel shows the latest scanned folders, each with its newest run.
 * Whole-volume runs stay on their disk rows above.
 */
const RECENT_LOCATIONS = 3;

type UsageSegment = {
  id: string;
  label: string;
  bytes: number;
  color: string;
  pct: number;
};

export default function HomePage() {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const startupPath = useAppStore((state) => state.startupPath);
  const [launchPath, setLaunchPath] = useState<string | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const info = useQuery({
    queryKey: ["appInfo"],
    queryFn: api.appInfo,
    enabled: isTauri(),
    staleTime: 5 * 60_000,
  });
  const volumes = useQuery({
    queryKey: ["volumes"],
    queryFn: api.volumes,
    enabled: isTauri(),
    staleTime: 5 * 60_000,
  });
  const disksHealth = useQuery({
    queryKey: ["disksHealth"],
    queryFn: api.disksHealth,
    enabled: isTauri(),
    staleTime: 5 * 60_000,
  });
  const history = useQuery({
    queryKey: ["history"],
    queryFn: api.historyList,
    enabled: isTauri(),
    staleTime: 5 * 60_000,
  });
  const runningScans = useQuery({
    queryKey: ["runningScans"],
    queryFn: api.scansRunning,
    enabled: isTauri(),
  });
  const summary = useQuery({
    queryKey: ["cleanupSummary"],
    queryFn: api.cleanupLastSummary,
    enabled: isTauri(),
    staleTime: 5 * 60_000,
  });

  const access = useAccessStatus();
  const ready =
    !info.isLoading &&
    !volumes.isLoading &&
    !history.isLoading &&
    !access.isLoading;

  const locale = i18n.language;
  const theme = useResolvedTheme();
  const rescan = useRescan();
  const { openOrigin } = useRemoteScan();
  const { scan, choose, choosing } = useStartScan();
  const rows = useRowFeedback<string>();
  const { deleteLocation, isScanning } = useDeleteLocation(rows.report);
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
          runs,
        })),
    [byLocation, volumeKeys],
  );
  const latestRuns = useMemo(() => byLocation[0]?.[1] ?? [], [byLocation]);

  const groups = useMemo(() => groupVolumes(allVolumes), [allVolumes]);
  const healthByDisk = useMemo(() => {
    const map = new Map<string, DiskHealth>();
    for (const entry of disksHealth.data ?? []) {
      map.set(entry.disk_id, entry);
    }
    return map;
  }, [disksHealth.data]);
  const totals = useMemo(() => volumeTotals(allVolumes), [allVolumes]);
  const latest = latestRuns[0] ?? null;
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

  const homeVolume = useMemo(
    () => allVolumes.find((volume) => volume.is_home) ?? allVolumes[0] ?? null,
    [allVolumes],
  );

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
    if (startupPath) setLaunchPath(startupPath);
  }, [startupPath]);

  const reveal = (scanId: string, path: string) => {
    void api.revealPath(path).catch((error) =>
      rows.report(scanId, {
        tone: "error",
        title: t("errors.pathMissing"),
        message: errorMessage(error),
      }),
    );
  };

  const revealLabel = useRevealLabel();
  const { containerRef: recentRef, onKeyDown: onRecentKeyDown } =
    useListNavigation<HTMLDivElement>({ itemSelector: ".recent-row" });

  const scanVolume = (volume: VolumeInfo) => {
    rescan({ roots: [volume.mount] });
  };

  const disksSection = isTauri() ? (
    <section
      className="home-disks"
      aria-labelledby="home-disks-heading"
      aria-busy={volumes.isLoading}
    >
      <SectionHeading title={t("home.disks")} id="home-disks-heading">
        {allVolumes.length > 1 && totals.totalBytes ? (
          <span className="disk-total">
            {t("home.totalUsed", {
              used: formatBytes(totals.usedBytes, locale),
              total: formatBytes(totals.totalBytes, locale),
            })}
          </span>
        ) : null}
      </SectionHeading>

      {!volumes.isLoading && allVolumes.length === 0 ? (
        <EmptyState
          illustration={<BrandIllustration kind="error" />}
          title={t("home.noDisks")}
          body={t("home.noDisksBody")}
          action={{
            label: t("home.refreshDisks"),
            onClick: () => void volumes.refetch(),
          }}
        />
      ) : null}

      <ul className="disk-list">
        {groups.map((group) => {
          const diskId = group.volumes.find((v) => v.disk_id)?.disk_id;
          const health = diskId ? healthByDisk.get(diskId) : undefined;
          return (
            <DiskCard
              key={group.id}
              group={group}
              severalDisks={groups.length > 1}
              primaryVolumeId={homeVolume?.id ?? null}
              health={health}
              locale={locale}
              theme={theme}
              onScan={scanVolume}
              onOpen={openScan}
              onOpenRunning={(id) => navigate(`/scan/${id}`)}
              runs={runsByPath}
              running={runningScans.data ?? []}
            />
          );
        })}
      </ul>
    </section>
  ) : null;

  const recentSection = (
    <section
      className="home-recent"
      aria-busy={history.isLoading || volumes.isLoading}
    >
      <SectionHeading title={t("home.recent")}>
        <TextButton type="button" onClick={() => setHistoryOpen(true)}>
          {t("nav.history")}
        </TextButton>
      </SectionHeading>

      <div className="recent-card">
        {history.isLoading || volumes.isLoading ? null : history.isError ? (
          <div className="recent-empty" role="alert">
            <p className="form-error">{errorMessage(history.error)}</p>
            <RetryAction
              label={t("common.retry")}
              onClick={() => void history.refetch()}
            />
          </div>
        ) : recent.length === 0 ? (
          <p className="recent-empty">
            {scans.length === 0
              ? t("home.noScansBody")
              : t("home.volumeRunsAbove")}
          </p>
        ) : (
          <div
            className="recent-list"
            ref={recentRef}
            onKeyDown={onRecentKeyDown}
          >
            {recent.map(({ scan, previous, runs }) => {
              const path = scan.roots
                .map((root) => root.display_path)
                .join(", ");
              const canReveal =
                Boolean(path) &&
                !isRemoteSummary(scan) &&
                scan.roots.length === 1;
              const menuItems: ContextMenuEntry[] = [
                {
                  label: scan.available ? t("common.open") : t("scan.rescan"),
                  onSelect: () => openScan(scan),
                },
                {
                  label: revealLabel,
                  disabled: !canReveal,
                  onSelect: () => reveal(scan.id, path),
                },
                {
                  label: t("shortcuts.copyPath"),
                  disabled: !path,
                  onSelect: () => void copyPath(path),
                },
                { separator: true },
                {
                  label: t("history.deleteLocation"),
                  icon: <TrashIcon size={14} aria-hidden="true" />,
                  danger: true,
                  disabled: scan.roots.length === 0 || isScanning(scan),
                  onSelect: () => deleteLocation(runs),
                },
              ];
              return (
                <Fragment key={scan.id}>
                  <RecentRow
                    scan={scan}
                    previous={previous}
                    locale={locale}
                    volumes={volumes.data}
                    reclaimable={scan.id === latest?.id ? newestReclaimable : 0}
                    menuItems={menuItems}
                    onOpen={() => openScan(scan)}
                  />
                  <RowFeedback
                    feedback={rows.items.get(scan.id) ?? null}
                    onDismiss={() => rows.clear(scan.id)}
                  />
                </Fragment>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );

  return (
    <Page
      className="home-page"
      mode="fill"
      header={
        <PageHeader
          className="home-head"
          title={t("nav.scan")}
          actions={
            <>
              <ScanSettingsDialog
                trigger={
                  <IconButton type="button" label={t("home.scanSettings")}>
                    <SlidersHorizontalIcon />
                  </IconButton>
                }
              />
              <IconButton
                type="button"
                onClick={() => void choose()}
                label={t("common.chooseFolder")}
              >
                <FolderOpenIcon />
              </IconButton>
            </>
          }
        />
      }
    >
      {!ready ? (
        <span className="sr-only" role="status">
          {t("common.loading")}
        </span>
      ) : null}

      {!isTauri() ? (
        <EmptyState
          illustration={<BrandIllustration kind="desktop-only" />}
          size="large"
          title={t("errors.notTauri")}
          body={t("errors.notTauriBody")}
        />
      ) : null}

      {launchPath ? <StartupScan path={launchPath} /> : null}

      {!isTauri() ? (
        recentSection
      ) : ready ? (
        <div className="home-content">
          <AccessNotice
            variant="banner"
            homeDir={info.data?.home_dir ?? null}
          />
          {disksSection}
          <StartPanel
            homeDir={info.data?.home_dir ?? null}
            commonDirs={info.data?.common_dirs ?? []}
            volume={homeVolume}
            runs={runsByPath}
            locale={locale}
            choosing={choosing}
            onScan={(path) => scan([path])}
            onRemote={() => setRemoteOpen(true)}
          />
          {recentSection}
          <div className="home-drop">
            <p className="home-drop-hint">
              <HandGrabbingIcon size={15} aria-hidden="true" />
              {t("home.dropHint")}
            </p>
          </div>
        </div>
      ) : null}

      <HistoryDialog open={historyOpen} onOpenChange={setHistoryOpen} />
      <RemoteScanDialog open={remoteOpen} onOpenChange={setRemoteOpen} />
    </Page>
  );
}

function healthVitals(
  health: DiskHealth | undefined,
  t: ReturnType<typeof useTranslation>["t"],
  locale: string,
): string[] {
  if (!health || health.status === "unavailable") return [];
  const details: string[] = [];
  if (health.temperature_c != null) {
    details.push(
      t("home.healthTemp", {
        temp: formatCount(health.temperature_c, locale),
      }),
    );
  }
  return details;
}

function DiskHealthBadge({
  health,
  diskName,
  showVitals = false,
  locale,
}: {
  health?: DiskHealth;
  diskName?: string;
  showVitals?: boolean;
  locale: string;
}) {
  const { t } = useTranslation();
  if (!health || health.status === "unavailable") return null;

  const label =
    health.status === "failing"
      ? t("home.healthFailing")
      : health.status === "warning"
        ? t("home.healthWarning")
        : t("home.healthVerified");

  const noticeTone =
    health.status === "failing"
      ? "danger"
      : health.status === "warning"
        ? "warning"
        : "positive";
  const noticeBody =
    health.status === "warning" || health.status === "failing"
      ? t("home.healthBackupHint")
      : t("home.healthVerifiedHint");

  const inlineVitals = showVitals ? healthVitals(health, t, locale) : [];

  const stats: Stat[] = [];
  if (health.temperature_c != null) {
    stats.push({
      label: t("home.healthTempLabel"),
      value: t("home.healthTemp", {
        temp: formatCount(health.temperature_c, locale),
      }),
    });
  }
  if (health.wear_used_pct != null) {
    stats.push({
      label: t("home.healthWearLabel"),
      value: t("home.healthWearValue", {
        percent: formatCount(health.wear_used_pct, locale),
      }),
    });
  }
  if (health.available_spare_pct != null) {
    stats.push({
      label: t("home.healthSpareLabel"),
      value: formatPercent(health.available_spare_pct / 100, locale, 0),
    });
  }
  if (health.data_written_bytes != null && health.data_written_bytes > 0) {
    stats.push({
      label: t("home.healthWrittenLabel"),
      value: formatBytes(health.data_written_bytes, locale),
    });
  }
  if (health.power_on_hours != null) {
    stats.push({
      label: t("home.healthHoursLabel"),
      value: t("home.healthHoursValue", {
        hours: formatCount(health.power_on_hours, locale),
      }),
    });
  }
  if (health.disk_id) {
    stats.push({
      label: t("home.healthDeviceLabel"),
      value: health.disk_id,
      ltr: true,
    });
  }
  if (health.checked_at) {
    stats.push({
      label: t("home.healthCheckedLabel"),
      value: formatRelative(health.checked_at, locale),
    });
  }

  return (
    <Dialog.Root>
      <Dialog.Trigger asChild>
        <ChipButton
          className={cn("disk-health-chip", `is-${health.status}`)}
          aria-label={t("home.healthDetailsAction", { status: label })}
        >
          <span className="disk-health-dot" aria-hidden="true" />
          <span>{label}</span>
          {inlineVitals.length > 0 ? (
            <span className="disk-health-vitals">
              {"· "}
              {inlineVitals.join(" · ")}
            </span>
          ) : null}
        </ChipButton>
      </Dialog.Trigger>
      <DialogShell
        title={t("home.healthTitle")}
        description={diskName || health.disk_id}
        returnFocus={false}
        className="disk-health-dialog"
      >
        <div className="dialog-body disk-health-body">
          <Notice
            className="disk-health-summary"
            tone={noticeTone}
            icon={
              health.status === "verified" ? CheckCircleIcon : WarningCircleIcon
            }
            title={label}
          >
            {noticeBody}
          </Notice>
          <StatList variant="rows" items={stats} />
        </div>
        <DialogActions>
          <Dialog.Close asChild>
            <Button type="button" variant="primary">
              {t("common.close")}
            </Button>
          </Dialog.Close>
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}

/** The running scan that measures `mount` on its own, if there is one. */
function runningAt(
  running: readonly ScanSummary[],
  mount: string,
): ScanSummary | undefined {
  const key = pathKey(mount);
  return running.find(
    (scan) =>
      scan.roots.length === 1 && pathKey(scan.roots[0]!.display_path) === key,
  );
}

function DiskCard({
  group,
  severalDisks,
  primaryVolumeId,
  health,
  locale,
  theme,
  onScan,
  onOpen,
  onOpenRunning,
  runs,
  running,
}: {
  group: VolumeGroup;
  severalDisks: boolean;
  primaryVolumeId: string | null;
  health?: DiskHealth;
  locale: string;
  theme: string;
  onScan: (volume: VolumeInfo) => void;
  onOpen: (scan: HistoryEntry) => void;
  onOpenRunning: (scanId: string) => void;
  runs: Map<string, HistoryEntry[]>;
  running: readonly ScanSummary[];
}) {
  const { t } = useTranslation();
  const grouped = group.volumes.length > 1;
  const hasPrimary = group.volumes.some((v) => v.id === primaryVolumeId);
  const label =
    group.name ||
    (group.index != null
      ? t("home.diskNumber", { number: formatCount(group.index, locale) })
      : group.network
        ? t("home.network")
        : t("home.disk"));
  const meta = grouped
    ? t("home.volume", { count: group.volumes.length })
    : null;

  return (
    <li
      className={[
        "disk-card",
        grouped ? "is-grouped" : "",
        hasPrimary ? "is-primary" : "",
      ]
        .filter(Boolean)
        .join(" ")}
    >
      {grouped ? (
        <header className="disk-head">
          <HardDriveIcon
            size={15}
            className="disk-head-glyph"
            aria-hidden="true"
          />
          <span className="disk-head-name">{label}</span>
          <span className="disk-head-meta">{meta}</span>
          <DiskHealthBadge health={health} diskName={label} locale={locale} />
        </header>
      ) : null}
      <ul className="disk-volumes">
        {group.volumes.map((volume) => {
          const recorded = runsForPath(runs, volume.mount);
          return (
            <VolumeRow
              key={volume.id}
              volume={volume}
              primary={volume.id === primaryVolumeId}
              severalDisks={severalDisks}
              diskName={!grouped ? group.name : undefined}
              health={grouped ? undefined : health}
              locale={locale}
              theme={theme}
              run={recorded?.[0]}
              scanning={runningAt(running, volume.mount)}
              onScan={() => onScan(volume)}
              onOpen={onOpen}
              onOpenRunning={onOpenRunning}
            />
          );
        })}
      </ul>
    </li>
  );
}

function VolumeRow({
  volume,
  primary,
  severalDisks,
  diskName,
  health,
  locale,
  theme,
  run,
  scanning,
  onScan,
  onOpen,
  onOpenRunning,
}: {
  volume: VolumeInfo;
  primary: boolean;
  /** More than one disk is listed, so naming the startup disk tells them apart. */
  severalDisks: boolean;
  diskName?: string;
  health?: DiskHealth;
  locale: string;
  theme: string;
  run?: HistoryEntry;
  /** A scan of this volume that is still running. */
  scanning?: ScanSummary;
  onScan: () => void;
  onOpen: (scan: HistoryEntry) => void;
  onOpenRunning: (scanId: string) => void;
}) {
  const { t } = useTranslation();
  const usage = volumeUsage(volume);
  const level = usageLevel(usage);
  const segments = useMemo(() => {
    const types = run?.catalog?.types;
    if (!types || types.length === 0 || usage.totalBytes <= 0) return [];
    const positive = types.filter((entry) => entry.bytes > 0);
    const catalogTotal = positive.reduce((sum, entry) => sum + entry.bytes, 0);
    if (catalogTotal <= 0) return [];
    const scale = Math.min(1, catalogTotal / usage.totalBytes);
    const named = positive
      .filter((entry) => entry.file_type !== "other")
      .sort((a, b) => b.bytes - a.bytes);
    const top: UsageSegment[] = named.slice(0, 4).map((entry) => ({
      id: entry.file_type,
      label: t(`types.${entry.file_type}`),
      bytes: entry.bytes,
      color: fileTypeColor(entry.file_type, theme),
      pct: (entry.bytes / catalogTotal) * scale * 100,
    }));
    const accountedPct = top.reduce((sum, entry) => sum + entry.pct, 0);
    const accountedBytes = top.reduce((sum, entry) => sum + entry.bytes, 0);
    const remainingUsedPct = Math.max(
      0,
      usage.usedFraction * 100 - accountedPct,
    );
    const otherBytes = Math.max(0, usage.usedBytes - accountedBytes);
    if (remainingUsedPct >= 1.5 && otherBytes > 0) {
      top.push({
        id: "other",
        label: t("types.other"),
        bytes: otherBytes,
        color: fileTypeColor("other", theme),
        pct: remainingUsedPct,
      });
    }
    return top;
  }, [
    run?.catalog?.types,
    t,
    theme,
    usage.totalBytes,
    usage.usedBytes,
    usage.usedFraction,
  ]);
  const name = volume.name || volume.mount;
  const tone = volume.network
    ? "network"
    : volume.removable
      ? "removable"
      : volume.is_home
        ? "home"
        : "disk";
  const details = [
    formatBytes(usage.totalBytes, locale),
    volume.file_system,
    primary && diskName && diskName !== name ? diskName : null,
    volume.is_home && severalDisks ? t("home.startupDisk") : null,
  ]
    .filter(Boolean)
    .join(" · ");
  const live = run ? liveState(run.live, run.available) : null;
  const liveShown =
    live === "watching" || live === "paused" || live === "out_of_sync";
  const action = scanning
    ? "running"
    : run?.available
      ? "open"
      : run
        ? "rescan"
        : "scan";
  const purgeable = volume.purgeable_bytes ?? 0;
  const freeClass =
    level === "ok" ? "disk-usage-free" : "disk-usage-free is-tight";
  const freeText =
    level === "ok"
      ? t("home.free", { size: formatBytes(usage.freeBytes, locale) })
      : t("home.diskPressure", {
          free: formatBytes(usage.freeBytes, locale),
        });
  const actionName =
    action === "running"
      ? t("home.openScanningName", { name })
      : action === "open"
        ? t("home.openVolumeName", { name })
        : action === "rescan"
          ? t("home.rescanVolumeName", { name })
          : t("home.scanVolumeName", { name });
  const primaryButtonText =
    action === "running"
      ? t("common.open")
      : action === "open"
        ? t("common.open")
        : action === "rescan"
          ? t("scan.rescan")
          : t("home.scan");
  const runPrimary = () => {
    if (scanning) onOpenRunning(scanning.id);
    else if (action === "open" && run) onOpen(run);
    else onScan();
  };

  const segmentedTrack = (
    <div
      className="disk-usage-track"
      tabIndex={primary ? undefined : 0}
      aria-hidden={primary || undefined}
    >
      <div className="disk-usage-segments">
        {segments.map((segment) => (
          <span
            key={segment.id}
            className="disk-usage-segment"
            style={{
              inlineSize: `${segment.pct}%`,
              backgroundColor: segment.color,
            }}
          />
        ))}
      </div>
    </div>
  );

  const track =
    segments.length > 0 ? (
      primary ? (
        segmentedTrack
      ) : (
        <Tooltip
          content={
            <ul className="tooltip-legend">
              {segments.map((segment) => (
                <li className="tooltip-legend-row" key={segment.id}>
                  <span
                    className="tooltip-legend-dot"
                    style={{ backgroundColor: segment.color }}
                  />
                  <span className="tooltip-legend-label">{segment.label}</span>
                  <span className="tooltip-legend-size">
                    {formatBytes(segment.bytes, locale)}
                  </span>
                </li>
              ))}
            </ul>
          }
        >
          {segmentedTrack}
        </Tooltip>
      )
    ) : (
      <div className="disk-usage-track" aria-hidden="true">
        <span
          className="disk-usage-fill"
          data-level={level}
          style={{ inlineSize: `${usage.usedFraction * 100}%` }}
        />
      </div>
    );

  if (primary) {
    return (
      <li className="disk-volume is-primary">
        <div className="disk-primary-top">
          <span className={`disk-glyph is-${tone}`} aria-hidden="true">
            <HardDriveIcon size={20} weight="duotone" />
          </span>
          <div className="disk-volume-main">
            <div className="disk-volume-head">
              <div className="disk-volume-title">
                <span className="disk-volume-name">{name}</span>
                {scanning ? (
                  <span className="disk-volume-run" role="status">
                    <Spinner size={12} />
                    <span className="disk-volume-run-text">
                      {t("home.scanningNow", {
                        size: formatBytes(
                          scanning.progress?.allocated ??
                            scanning.totals.allocated,
                          locale,
                        ),
                      })}
                    </span>
                  </span>
                ) : run ? (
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
                {volume.name && volume.name !== volume.mount ? (
                  <>
                    <span aria-hidden="true">·</span>
                    <span className="disk-volume-mount" dir="ltr">
                      {volume.mount}
                    </span>
                  </>
                ) : null}
                {volume.removable ? <Tag>{t("home.removable")}</Tag> : null}
                {volume.network ? <Tag>{t("home.networkVolume")}</Tag> : null}
                <DiskHealthBadge
                  health={health}
                  diskName={diskName || name}
                  showVitals
                  locale={locale}
                />
              </span>
            </div>
          </div>
          <div className="disk-primary-side">
            <div className="disk-primary-capacity">
              {purgeable > 0 ? (
                <Tooltip
                  hint={t("home.purgeableHint", {
                    size: formatBytes(purgeable, locale),
                  })}
                >
                  <span
                    className={`disk-primary-free ${freeClass}`}
                    tabIndex={0}
                  >
                    {freeText}
                  </span>
                </Tooltip>
              ) : (
                <span className={`disk-primary-free ${freeClass}`}>
                  {freeText}
                </span>
              )}
              <span className="disk-primary-used">
                {t("home.used", { size: formatBytes(usage.usedBytes, locale) })}
                {purgeable > 0 ? (
                  <>
                    {" · "}
                    {t("home.purgeableShort", {
                      size: formatBytes(purgeable, locale),
                    })}
                  </>
                ) : null}
              </span>
            </div>
            <Button
              type="button"
              variant="primary"
              aria-label={actionName}
              onClick={runPrimary}
              className="disk-primary-action"
            >
              {primaryButtonText}
            </Button>
          </div>
        </div>

        <div className="disk-usage is-primary">
          {track}
          {segments.length > 0 ? (
            <ul
              className="disk-usage-types"
              aria-label={t("home.typeBreakdown")}
            >
              {segments.map((segment) => (
                <li className="disk-usage-type" key={segment.id}>
                  <span
                    className="disk-usage-type-dot"
                    style={{ backgroundColor: segment.color }}
                    aria-hidden="true"
                  />
                  <span className="disk-usage-type-label">{segment.label}</span>
                  <span className="disk-usage-type-size">
                    {formatBytes(segment.bytes, locale)}
                  </span>
                </li>
              ))}
            </ul>
          ) : (
            <div className="disk-usage-legend">
              <span>{t("home.scanForBreakdown")}</span>
              <span>
                {t("home.totalUsed", {
                  used: formatBytes(usage.usedBytes, locale),
                  total: formatBytes(usage.totalBytes, locale),
                })}
              </span>
            </div>
          )}
        </div>
      </li>
    );
  }

  return (
    <li className="disk-volume">
      <span className={`disk-glyph is-${tone}`} aria-hidden="true">
        <HardDriveIcon size={18} />
      </span>
      <div className="disk-volume-main">
        <div className="disk-volume-head">
          <div className="disk-volume-title">
            <span className="disk-volume-name">{name}</span>
            {scanning ? (
              <span className="disk-volume-run" role="status">
                <Spinner size={12} />
                <span className="disk-volume-run-text">
                  {t("home.scanningNow", {
                    size: formatBytes(
                      scanning.progress?.allocated ?? scanning.totals.allocated,
                      locale,
                    ),
                  })}
                </span>
              </span>
            ) : run ? (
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
            {volume.name && volume.name !== volume.mount ? (
              <>
                <span aria-hidden="true">·</span>
                <span className="disk-volume-mount" dir="ltr">
                  {volume.mount}
                </span>
              </>
            ) : null}
            {volume.removable ? <Tag>{t("home.removable")}</Tag> : null}
            {volume.network ? <Tag>{t("home.networkVolume")}</Tag> : null}
            <DiskHealthBadge
              health={health}
              diskName={diskName || name}
              locale={locale}
            />
          </span>
        </div>
      </div>
      <div className="disk-usage">
        {track}
        <div className="disk-usage-legend">
          <span>
            {t("home.used", { size: formatBytes(usage.usedBytes, locale) })}
          </span>
          {purgeable > 0 ? (
            <Tooltip
              hint={t("home.purgeableHint", {
                size: formatBytes(purgeable, locale),
              })}
            >
              <span className={freeClass} tabIndex={0}>
                {freeText}
              </span>
            </Tooltip>
          ) : (
            <span className={freeClass}>{freeText}</span>
          )}
        </div>
      </div>
      <IconButton
        type="button"
        label={actionName}
        onClick={runPrimary}
        size="sm"
        className="disk-scan"
      >
        {action === "open" || action === "running" ? (
          <ArrowUpRightIcon className="rtl-flip" aria-hidden="true" />
        ) : action === "rescan" ? (
          <ArrowsClockwiseIcon className="rtl-flip" aria-hidden="true" />
        ) : (
          <ScanIcon aria-hidden="true" />
        )}
      </IconButton>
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
  const labels = roots.map(
    (root, index) => names[index] ?? compactPath(root, 64),
  );
  const single = scan.roots.length === 1 ? scan.roots[0] : undefined;
  const folderPath =
    single &&
    (!single.source || single.source === "local") &&
    labels[0] === single.display_path
      ? single.display_path
      : null;
  const folderName = folderPath ? baseName(folderPath) : null;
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
        data-name={labels.join(", ")}
        onClick={onOpen}
      >
        <span className="recent-main">
          <span className="recent-root" aria-hidden="true">
            {folderName ?? labels.join(", ")}
          </span>
          <span className="sr-only">{accessible}</span>
          <span className="recent-meta">
            {folderPath && folderName !== folderPath ? (
              <span className="recent-path" dir="ltr" aria-hidden="true">
                {folderPath}
              </span>
            ) : null}
            <span>{formatDate(scan.created_at, locale)}</span>
            {remote && scan.roots[0] ? (
              <Tag tone="quiet">{sourceLabel(scan.roots[0])}</Tag>
            ) : null}
            <LiveBadge state={live} />
            {previous && delta !== 0 ? (
              <span className={delta > 0 ? "growth" : "shrink"}>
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
        <SizeFigure
          className="recent-figures"
          value={formatBytes(scan.totals.allocated, locale)}
          size="md"
        />
        <span className="recent-action">{action}</span>
      </button>
    </ContextMenu>
  );
}

/** Starts the scan the app was launched with, once the page frame is mounted. */
function StartupScan({ path }: { path: string }) {
  const { notify } = useFeedback();
  const { t } = useTranslation();
  const navigate = useNavigate();
  const setStartupPath = useAppStore((state) => state.setStartupPath);

  useEffect(() => {
    // Let the global scan event listeners mount before auto-starting.
    let active = true;
    const timer = window.setTimeout(() => {
      setStartupPath(null);
      void api
        .startScan({ roots: [path], save: true })
        .then((summary) => {
          if (active) navigate(`/scan/${summary.id}`);
        })
        .catch((error) => {
          if (active) {
            notify({
              tone: "error",
              title: t("errors.scanStart"),
              message: errorMessage(error),
            });
          }
        });
    }, 700);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [navigate, notify, path, setStartupPath, t]);

  return null;
}

function baseName(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  const name = trimmed.split(/[\\/]/).pop();
  return name || path;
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
