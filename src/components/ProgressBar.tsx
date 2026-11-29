import { cn } from "@/lib/format";

interface Props {
  /** Share done, from 0 to 1. */
  value: number;
  label: string;
  className?: string;
}

export default function ProgressBar({ value, label, className }: Props) {
  const share = Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0;
  return (
    <div
      className={cn("progress-bar", className)}
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(share * 100)}
    >
      <span
        className="progress-bar-fill"
        style={{ inlineSize: `${share * 100}%` }}
      />
    </div>
  );
}
