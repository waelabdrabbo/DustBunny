import {
  CloudIcon,
  DownloadSimpleIcon,
  HardDriveIcon,
  HouseIcon,
  MonitorIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { formatBytes } from "@/lib/format";
import type { CommonDir, VolumeInfo } from "@/lib/types";
import RowMark from "@/components/RowMark";

/** The folders the first screen offers beside the home folder. */
type OfferedDir = Extract<CommonDir["kind"], "downloads" | "desktop">;

const commonDirCopy: Record<
  OfferedDir,
  { title: string; meta: string; icon: typeof HouseIcon }
> = {
  downloads: {
    title: "home.startDownloads",
    meta: "home.startDownloadsMeta",
    icon: DownloadSimpleIcon,
  },
  desktop: {
    title: "home.startDesktop",
    meta: "home.startDesktopMeta",
    icon: MonitorIcon,
  },
};

interface StartCardProps {
  start: string;
  icon: typeof HouseIcon;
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
        <RowMark className="start-card-mark">
          <Icon size={18} />
        </RowMark>
        <span className="start-card-copy">
          <span className="start-card-title">{title}</span>
          <span className="start-card-meta">{meta}</span>
        </span>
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

/** One click to a scan, with no folder picker in the way. */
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
        icon={HouseIcon}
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
        icon={CloudIcon}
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
      <h2 id="home-start-title" className="sr-only">
        {t("home.startTitle")}
      </h2>
      <ul className="start-cards">{cards.length > 0 ? cards : fallback}</ul>
    </section>
  );
}
