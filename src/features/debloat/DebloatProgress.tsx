import { useTranslation } from "react-i18next";
import ProgressBar from "@/components/ProgressBar";
import Spinner from "@/components/Spinner";
import { cn } from "@/lib/format";
import type { DebloatProgressEvent } from "@/lib/types";

interface Props {
  progress: DebloatProgressEvent;
  /** Names the run instead of the step, for a narrow slot such as a header. */
  short?: boolean;
  className?: string;
}

/**
 * One compact line for a running apply or restore, sized to sit in a button
 * row, a header or a footer without moving anything. While the system asks
 * for administrator approval it waits instead of advancing a bar.
 */
export default function DebloatProgress({
  progress,
  short = false,
  className,
}: Props) {
  const { t } = useTranslation();
  const label = t(
    progress.kind === "apply" ? "debloat.applying" : "debloat.restoring",
  );
  if (progress.status === "authorizing") {
    return (
      <div
        className={cn("debloat-progress", className)}
        role="status"
        aria-busy="true"
      >
        <span className="debloat-progress-line">
          <Spinner size={13} />
          <span className="debloat-progress-label">
            {t(
              short
                ? "debloat.awaitingApprovalShort"
                : "debloat.awaitingApproval",
            )}
          </span>
        </span>
      </div>
    );
  }
  return (
    <div
      className={cn("debloat-progress", className)}
      role="status"
      aria-busy="true"
    >
      <span className="debloat-progress-line">
        <span className="debloat-progress-label" dir="auto">
          {short ? label : progress.name}
        </span>
        <span className="debloat-progress-count">
          {t("debloat.progressCount", {
            done: Math.min(progress.index + 1, progress.total),
            total: progress.total,
          })}
        </span>
      </span>
      <ProgressBar
        value={(progress.index + 1) / Math.max(progress.total, 1)}
        label={label}
      />
    </div>
  );
}
