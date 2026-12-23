import { cn } from "@/lib/format";

interface Props {
  /** The level, from 0 to 1. */
  value: number;
  label: string;
  /** The figure read aloud instead of a bare percentage. */
  valueText?: string;
  tone?: "default" | "warning";
  className?: string;
}

/** A current level, as opposed to `ProgressBar`, which is work under way. */
export default function Meter({
  value,
  label,
  valueText,
  tone = "default",
  className,
}: Props) {
  const share = Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0;
  return (
    <div
      className={cn("meter", className)}
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(share * 100)}
      aria-valuetext={valueText}
    >
      <span
        className="meter-fill"
        data-tone={tone}
        style={{ inlineSize: `${share * 100}%` }}
      />
    </div>
  );
}
