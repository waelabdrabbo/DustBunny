import {
  ArrowUpRightIcon,
  DesktopIcon,
  DownloadSimpleIcon,
  GlobeSimpleIcon,
  HardDriveIcon,
  HouseIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { formatBytes, formatRelative } from "@/lib/format";
import { runsForPath } from "@/lib/history";
import SectionHeading from "@/components/SectionHeading";
import type { CommonDir, HistoryEntry, VolumeInfo } from "@/lib/types";

type OfferedDir = Extract<CommonDir["kind"], "downloads" | "desktop">;

const commonDirCopy: Record<
  OfferedDir,
  { title: string; meta: string; icon: typeof DownloadSimpleIcon }
> = {
  downloads: {
    title: "home.startDownloads",
    meta: "home.startDownloadsMeta",
    icon: DownloadSimpleIcon,
  },
  desktop: {
    title: "home.startDesktop",
    meta: "home.startDesktopMeta",
    icon: DesktopIcon,
  },
};

interface StartCardProps {
  start: string;
  title: string;
  meta: string;
  size?: string | null;
  icon: typeof HouseIcon;
  disabled: boolean;
  onClick: () => void;
}

function StartCard({
  start,
  title,
  meta,
  size,
  icon: Icon,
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
        <span className="start-card-top">
          <Icon
            size={16}
            weight="duotone"
            className="start-card-mark"
            aria-hidden="true"
          />
          <span className="start-card-title">{title}</span>
          {size ? (
            <span className="start-card-size">{size}</span>
          ) : (
            <ArrowUpRightIcon
              size={14}
              className="start-card-arrow rtl-flip"
              aria-hidden="true"
            />
          )}
        </span>
        <span className="start-card-meta">{meta}</span>
      </button>
    </li>
  );
}

interface StartPanelProps {
  homeDir: string | null;
  commonDirs: CommonDir[];
  volume: VolumeInfo | null;
  runs?: Map<string, HistoryEntry[]>;
  locale: string;
  choosing: boolean;
  onScan: (path: string) => void;
  onRemote?: () => void;
}

/** One click to a scan, with no folder picker in the way. */
export function StartPanel({
  homeDir,
  commonDirs,
  volume,
  runs,
  locale,
  choosing,
  onScan,
  onRemote,
}: StartPanelProps) {
  const { t } = useTranslation();

  const lastRunFor = (path: string) => runs && runsForPath(runs, path)?.[0];

  const cards = [
    homeDir
      ? (() => {
          const last = lastRunFor(homeDir);
          return (
            <StartCard
              key="home"
              start="home"
              icon={HouseIcon}
              title={t("home.startHome")}
              meta={
                last
                  ? t("home.scannedWhen", {
                      when: formatRelative(last.created_at, locale),
                    })
                  : t("home.startHomeMeta")
              }
              size={last ? formatBytes(last.totals.allocated, locale) : null}
              disabled={choosing}
              onClick={() => onScan(homeDir)}
            />
          );
        })()
      : null,
    ...commonDirs
      .filter(
        (dir): dir is CommonDir & { kind: OfferedDir } =>
          dir.kind !== "documents",
      )
      .map((dir) => {
        const copy = commonDirCopy[dir.kind];
        const last = lastRunFor(dir.path);
        return (
          <StartCard
            key={dir.kind}
            start={dir.kind}
            icon={copy.icon}
            title={t(copy.title)}
            meta={
              last
                ? t("home.scannedWhen", {
                    when: formatRelative(last.created_at, locale),
                  })
                : t(copy.meta)
            }
            size={last ? formatBytes(last.totals.allocated, locale) : null}
            disabled={choosing}
            onClick={() => onScan(dir.path)}
          />
        );
      }),
    onRemote ? (
      <StartCard
        key="remote"
        start="remote"
        icon={GlobeSimpleIcon}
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
      icon={HardDriveIcon}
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
      <SectionHeading title={t("home.startTitle")} id="home-start-title" />
      <ul className="start-cards">{cards.length > 0 ? cards : fallback}</ul>
    </section>
  );
}
