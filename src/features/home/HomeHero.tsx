import {
  ChevronRight,
  Cloud,
  Download,
  HardDrive,
  History,
  House,
  Monitor,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { formatBytes, formatRelative, ltr } from "@/lib/format";
import type { CleanupSummaryRecord, CommonDir, VolumeInfo } from "@/lib/types";

import Button from "@/components/Button";
/** The folders the first screen offers beside the home folder. */
type OfferedDir = Extract<CommonDir["kind"], "downloads" | "desktop">;

const commonDirCopy: Record<
  OfferedDir,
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
  onRemote?: () => void;
}

/** First run: one click to a scan, with no folder picker in the way. */
export function StartPanel({
  homeDir,
  commonDirs,
  volume,
  locale,
  choosing,
  onScan,
  onRemote,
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
    ...commonDirs
      .filter(
        (dir): dir is CommonDir & { kind: OfferedDir } =>
          dir.kind !== "documents",
      )
      .map((dir) => {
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
    onRemote ? (
      <StartCard
        key="remote"
        start="remote"
        icon={Cloud}
        title={t("home.startRemote")}
        meta={t("home.startRemoteMeta")}
        disabled={choosing}
        onClick={onRemote}
      />
    ) : null,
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
    </section>
  );
}

interface PayoffPanelProps {
  summary: CleanupSummaryRecord | null;
  /** The newest run covered only read-only media, so nothing can be removed. */
  readOnly: boolean;
  latestSize: number | null;
  /** The folder or volume the described run covered. */
  lastRunWhere: string | null;
  lastRunAt: string | null;
  measuredBeforeLatest: boolean;
  locale: string;
  busy: boolean;
  onReview: () => void;
}

/** Returning: what can be reclaimed, or the one action that finds out. */
export function PayoffPanel({
  summary,
  readOnly,
  latestSize,
  lastRunWhere,
  lastRunAt,
  measuredBeforeLatest,
  locale,
  busy,
  onReview,
}: PayoffPanelProps) {
  const { t } = useTranslation();
  const reclaimable = summary?.bytes ?? 0;
  const hasFigure = summary != null && reclaimable > 0;
  const isClean = summary != null && reclaimable === 0;

  let heading: string;
  let body: string | null = null;
  if (readOnly) {
    heading = t("home.readOnlyTitle");
    body = t("home.readOnlyBody");
  } else if (hasFigure) {
    heading = t("home.reclaimableTitle");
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
      <div className="payoff-main">
        <h2 id="home-payoff-title" className="payoff-eyebrow">
          {heading}
        </h2>
        {hasFigure && !readOnly ? (
          <p className="payoff-figure">{formatBytes(reclaimable, locale)}</p>
        ) : null}
        {runLine ? (
          <p className="payoff-run">
            <History size={13} aria-hidden="true" />
            <span>{runLine}</span>
          </p>
        ) : null}
        {body ? <p className="payoff-body">{body}</p> : null}
      </div>
      {!readOnly && (hasFigure || !isClean) ? (
        <div className="payoff-actions">
          <Button
            type="button"
            disabled={busy}
            onClick={onReview}
            variant="primary"
          >
            {t("home.reviewCleanup")}
          </Button>
        </div>
      ) : null}
    </section>
  );
}
