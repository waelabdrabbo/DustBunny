import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import ProgressBar from "@/components/ProgressBar";
import { cn, formatDuration, formatSpeed } from "@/lib/format";
import type { ScanProgress } from "@/lib/types";
import { usePresence } from "@/lib/usePresence";
import { useReducedMotion } from "@/lib/useReducedMotion";

interface Props {
  /** The running scan's progress, or `null` once it has ended. */
  progress: ScanProgress | null;
  /** Share done, from 0 to 1. */
  share: number | null;
  /** True when the scan completed normally so the bar sweeps to 100% before fading out. */
  completed?: boolean;
}

export const SCAN_COMPLETE_HOLD_MS = 320;
export const SCAN_LEAVE_MS = 140;

/**
 * Stays `true` for `durationMs` after an active scan transitions to
 * `completed`, so sibling header controls wait until the progress bar has
 * finished its 100% sweep and faded out.
 */
export function useScanCompletionHold(
  scanning: boolean,
  completed: boolean,
  key: string | undefined,
  durationMs = SCAN_COMPLETE_HOLD_MS + SCAN_LEAVE_MS,
): boolean {
  const reduced = useReducedMotion();
  const [state, setState] = useState<{
    key: string | undefined;
    sawScanning: boolean;
    done: boolean;
  }>({ key, sawScanning: scanning, done: false });

  if (state.key !== key) {
    setState({ key, sawScanning: scanning, done: false });
  } else if (scanning && (!state.sawScanning || state.done)) {
    setState({ key, sawScanning: true, done: false });
  }

  const holding =
    !reduced &&
    state.key === key &&
    state.sawScanning &&
    !scanning &&
    completed &&
    !state.done;

  useEffect(() => {
    if (!holding) return;
    const timer = window.setTimeout(
      () => setState((prev) => ({ ...prev, done: true })),
      durationMs,
    );
    return () => window.clearTimeout(timer);
  }, [durationMs, holding]);

  return holding;
}

export default function ScanHeadProgress({
  progress,
  share,
  completed = false,
}: Props) {
  const { t, i18n } = useTranslation();
  const reduced = useReducedMotion();
  const [last, setLast] = useState({ progress, share });
  const [finished, setFinished] = useState(false);

  if (progress && (last.progress !== progress || last.share !== share)) {
    setLast({ progress, share });
  }
  if (progress && finished) {
    setFinished(false);
  }

  const finishing =
    !reduced &&
    progress === null &&
    completed &&
    last.progress !== null &&
    !finished;

  useEffect(() => {
    if (!finishing) return;
    const timer = window.setTimeout(
      () => setFinished(true),
      SCAN_COMPLETE_HOLD_MS,
    );
    return () => window.clearTimeout(timer);
  }, [finishing]);

  const { present, leaving } = usePresence(
    progress !== null || finishing,
    SCAN_LEAVE_MS,
  );
  const shown = progress ? { progress, share } : last;
  if (!present || !shown.progress) return null;

  const completing = finishing || (completed && leaving);
  const { elapsed_ms, errors, files_per_sec } = shown.progress;
  return (
    <div
      className={cn(
        "scan-head-progress",
        completing && "is-completing",
        leaving && "is-leaving",
      )}
    >
      <ProgressBar
        value={completing ? 1 : (shown.share ?? 0)}
        label={t("scan.progress")}
      />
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
