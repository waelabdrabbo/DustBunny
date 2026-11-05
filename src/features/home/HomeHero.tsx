import {
  AlertTriangle,
  ChevronRight,
  Download,
  FileText,
  FolderOpen,
  HardDrive,
  History,
  House,
  Monitor,
  ShieldCheck,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { cleanupCategoryKey } from "@/lib/cleanupLabels";
import {
  formatBytes,
  formatCount,
  formatPercent,
  formatRelative,
  ltr,
} from "@/lib/format";
import { usageLevel, volumeUsage } from "@/lib/volumes";
import type {
  CleanupActivity,
  CleanupSummaryRecord,
  CommonDir,
  VolumeInfo,
} from "@/lib/types";

const commonDirCopy: Record<
  CommonDir["kind"],
  { title: string; meta: string; icon: typeof House }
> = {
  downloads: {
    title: "home.startDownloads",
    meta: "home.startDownloadsMeta",
    icon: Download,
  },
  desktop: {
    title: "home.startDesktop",
    meta: "home.startDesktopMeta",
    icon: Monitor,
  },
  documents: {
    title: "home.startDocuments",
    meta: "home.startDocumentsMeta",
    icon: FileText,
  },
};

interface StartCardProps {
  start: string;
  icon: typeof House;
  title: string;
  meta: string;
  disabled: boolean;
  onClick: () => void;
}

function StartCard({
  start,
  icon: Icon,
  title,
  meta,
  disabled,
  onClick,
}: StartCardProps) {
  return (
    <li>
      <button
        type="button"
        className="start-card"
        data-start={start}
        disabled={disabled}
        onClick={onClick}
      >
        <span className="start-card-mark" aria-hidden="true">
          <Icon size={18} strokeWidth={1.8} />
        </span>
        <span className="start-card-copy">
          <span className="start-card-title">{title}</span>
          <span className="start-card-meta">{meta}</span>
        </span>
        <ChevronRight
          size={16}
          className="start-card-go rtl-flip"
          aria-hidden="true"
        />
      </button>
    </li>
  );
}

interface StartPanelProps {
  homeDir: string | null;
  commonDirs: CommonDir[];
  volume: VolumeInfo | null;
  locale: string;
  choosing: boolean;
  onScan: (path: string) => void;
  onChoose: () => void;
}

/** First run: one click to a scan, with no folder picker in the way. */
export function StartPanel({
  homeDir,
  commonDirs,
  volume,
  locale,
  choosing,
  onScan,
  onChoose,
}: StartPanelProps) {
  const { t } = useTranslation();
  const cards = [
    homeDir ? (
      <StartCard
        key="home"
        start="home"
        icon={House}
        title={t("home.startHome")}
        meta={t("home.startHomeMeta")}
        disabled={choosing}
        onClick={() => onScan(homeDir)}
      />
    ) : null,
    ...commonDirs.map((dir) => {
      const copy = commonDirCopy[dir.kind];
      return (
        <StartCard
          key={dir.kind}
          start={dir.kind}
          icon={copy.icon}
          title={t(copy.title)}
          meta={t(copy.meta)}
          disabled={choosing}
          onClick={() => onScan(dir.path)}
        />
      );
    }),
  ].filter(Boolean);

  const fallback = volume ? (
    <StartCard
      key="volume"
      start="volume"
      icon={HardDrive}
      title={volume.name || volume.mount}
      meta={t("home.startVolumeMeta", {
        used: formatBytes(volume.used_bytes, locale),
        total: formatBytes(volume.total_bytes, locale),
      })}
      disabled={choosing}
      onClick={() => onScan(volume.mount)}
    />
  ) : null;

  return (
    <section className="home-start" aria-labelledby="home-start-title">
      <h2 id="home-start-title" className="sr-only">
        {t("home.startTitle")}
      </h2>
      <ul className="start-cards">{cards.length > 0 ? cards : fallback}</ul>
      <div className="home-start-foot">
        <button
          type="button"
          className="text-button"
          disabled={choosing}
          onClick={onChoose}
        >
          <FolderOpen size={15} aria-hidden="true" />
          {t("common.chooseFolder")}
        </button>
        <p className="home-trust">
          <ShieldCheck size={14} aria-hidden="true" />
          <span>{t("home.localOnly")}</span>
        </p>
      </div>
    </section>
  );
}

interface PayoffPanelProps {
  summary: CleanupSummaryRecord | null;
  latestSize: number | null;
  /** The folder or volume the described run covered. */
  lastRunWhere: string | null;
  lastRunAt: string | null;
  measuredBeforeLatest: boolean;
  activity: CleanupActivity | null;
  volume: VolumeInfo | null;
  locale: string;
  busy: boolean;
  onReview: () => void;
  onScanAgain: () => void;
}

/** Returning: what can be reclaimed, or the one action that finds out. */
export function PayoffPanel({
  summary,
  latestSize,
  lastRunWhere,
  lastRunAt,
  measuredBeforeLatest,
  activity,
  volume,
  locale,
  busy,
  onReview,
  onScanAgain,
}: PayoffPanelProps) {
  const { t } = useTranslation();
  const reclaimable = summary?.bytes ?? 0;
  const hasFigure = summary != null && reclaimable > 0;
  const isClean = summary != null && reclaimable === 0;

  const categories = (summary?.categories ?? [])
    .slice()
    .sort((a, b) => b.bytes - a.bytes)
    .slice(0, 3)
    .map((category) => t(`cleanup.${cleanupCategoryKey[category.category]}`));

  const pressure = volume ? usageLevel(volumeUsage(volume)) : "ok";
  const percent = volume
    ? formatPercent(volumeUsage(volume).usedFraction, locale)
    : null;

  let heading: string;
  let body: string;
  if (summary && summary.bytes > 0) {
    heading = t("home.reclaimableTitle");
    body = t("home.reclaimableBody", {
      categories: new Intl.ListFormat(locale, { type: "conjunction" }).format(
        categories,
      ),
    });
  } else if (summary) {
    heading = t("home.nothingToCleanTitle");
    body = t("home.nothingToCleanBody");
  } else if (latestSize != null) {
    heading = t("home.reclaimableUnknownTitle");
    body = t("home.reclaimableUnknownBody", {
      size: formatBytes(latestSize, locale),
    });
  } else {
    heading = t("home.reclaimableUnknownTitle");
    body = t("home.firstRunBody");
  }

  const when = measuredBeforeLatest
    ? t("home.checkedBeforeScan")
    : lastRunAt
      ? formatRelative(lastRunAt, locale)
      : null;
  const runLine =
    lastRunWhere && when
      ? t("home.lastRun", { where: ltr(lastRunWhere), when })
      : when
        ? t("home.checkedWhen", { when })
        : null;

  return (
    <section className="home-payoff" aria-labelledby="home-payoff-title">
      <h2 id="home-payoff-title" className="payoff-eyebrow">
        {heading}
      </h2>
      {hasFigure ? (
        <p className="payoff-figure">{formatBytes(reclaimable, locale)}</p>
      ) : null}
      {runLine ? (
        <p className="payoff-run">
          <History size={13} aria-hidden="true" />
          <span>{runLine}</span>
        </p>
      ) : null}
      <p className="payoff-body">{body}</p>
      <div className="payoff-actions">
        {hasFigure || !isClean ? (
          <button
            type="button"
            className="button primary"
            disabled={busy}
            onClick={onReview}
          >
            {t("home.reviewCleanup")}
          </button>
        ) : null}
        <button
          type="button"
          className="button ghost"
          disabled={busy}
          onClick={onScanAgain}
        >
          {t("home.scanAgain")}
        </button>
      </div>
      {hasFigure ? (
        <p className="payoff-safety">
          <ShieldCheck size={14} aria-hidden="true" />
          <span>{t("home.safetyLine")}</span>
        </p>
      ) : null}
      {volume && pressure !== "ok" ? (
        <p className="payoff-pressure">
          <AlertTriangle size={14} aria-hidden="true" />
          <span>
            {t("home.diskFullNotice", {
              name: volume.name || volume.mount,
              percent: percent ?? "",
            })}
          </span>
        </p>
      ) : null}
      {activity && activity.session_count > 0 ? (
        <p className="payoff-total">
          {t("home.reclaimedTotal", {
            size: formatBytes(activity.total_bytes, locale),
            count: formatCount(activity.session_count, locale),
          })}
        </p>
      ) : null}
    </section>
  );
}
