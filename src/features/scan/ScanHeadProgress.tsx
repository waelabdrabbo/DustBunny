import { useState } from "react";
import { useTranslation } from "react-i18next";
import ProgressBar from "@/components/ProgressBar";
import { cn, formatDuration, formatSpeed } from "@/lib/format";
import type { ScanProgress } from "@/lib/types";
import { usePresence } from "@/lib/usePresence";

interface Props {
  /** The running scan's progress, or `null` once it has ended. */
  progress: ScanProgress | null;
  /** Share done, from 0 to 1. */
  share: number | null;
}

export default function ScanHeadProgress({ progress, share }: Props) {
  const { t, i18n } = useTranslation();
  const { present, leaving } = usePresence(progress !== null, 140);
  const [last, setLast] = useState({ progress, share });
  if (progress && (last.progress !== progress || last.share !== share)) {
    setLast({ progress, share });
  }
  const shown = progress ? { progress, share } : last;
  if (!present || !shown.progress) return null;

  const { elapsed_ms, errors, files_per_sec } = shown.progress;
  return (
    <div className={cn("scan-head-progress", leaving && "is-leaving")}>
      <ProgressBar value={shown.share ?? 0} label={t("scan.progress")} />
      <span className="scan-head-progress-figures">
        <span>{formatDuration(elapsed_ms)}</span>
        <span className="scan-head-speed">
          {formatSpeed(files_per_sec, i18n.language)}
        </span>
        {errors > 0 ? (
          <span className="warn">{t("scan.errors", { count: errors })}</span>
        ) : null}
      </span>
    </div>
  );
}
