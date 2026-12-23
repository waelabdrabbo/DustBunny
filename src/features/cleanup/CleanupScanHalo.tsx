import { useId, type ReactNode } from "react";
import { cn } from "@/lib/format";

interface Props {
  active: boolean;
  /** Fraction in [0, 1]. */
  value: number;
  label: string;
  indeterminate?: boolean;
  children: ReactNode;
}

const SIZE = 268;
const CENTER = SIZE / 2;
const RADIUS = 122;
const CIRCUMFERENCE = 2 * Math.PI * RADIUS;

/** Circular progress halo that frames the sweep mascot while scanning. */
export default function CleanupScanHalo({
  active,
  value,
  label,
  indeterminate = false,
  children,
}: Props) {
  const gradId = useId();
  const clamped = Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0;
  const pct = Math.round(clamped * 100);
  const offset = CIRCUMFERENCE * (1 - clamped);
  const angle = -Math.PI / 2 + clamped * 2 * Math.PI;
  const tipX = CENTER + RADIUS * Math.cos(angle);
  const tipY = CENTER + RADIUS * Math.sin(angle);
  const showTip = active && !indeterminate && clamped > 0.01 && clamped < 0.995;

  return (
    <div
      className={cn(
        "cleanup-halo",
        active && "is-active",
        active && indeterminate && "is-indeterminate",
      )}
      role={active ? "progressbar" : undefined}
      aria-label={active ? label : undefined}
      aria-valuemin={active && !indeterminate ? 0 : undefined}
      aria-valuemax={active && !indeterminate ? 100 : undefined}
      aria-valuenow={active && !indeterminate ? pct : undefined}
    >
      {active ? (
        <svg
          className="cleanup-halo-svg"
          viewBox={`0 0 ${SIZE} ${SIZE}`}
          aria-hidden="true"
        >
          <defs>
            <linearGradient id={gradId} x1="0%" y1="0%" x2="100%" y2="100%">
              <stop offset="0%" stopColor="var(--accent)" stopOpacity="0.45" />
              <stop offset="100%" stopColor="var(--accent)" stopOpacity="1" />
            </linearGradient>
          </defs>
          <circle
            className="cleanup-halo-track"
            cx={CENTER}
            cy={CENTER}
            r={RADIUS}
          />
          <circle
            className="cleanup-halo-arc"
            cx={CENTER}
            cy={CENTER}
            r={RADIUS}
            stroke={`url(#${gradId})`}
            strokeDasharray={
              indeterminate
                ? `${CIRCUMFERENCE * 0.28} ${CIRCUMFERENCE * 0.72}`
                : CIRCUMFERENCE
            }
            strokeDashoffset={indeterminate ? 0 : offset}
            transform={`rotate(-90 ${CENTER} ${CENTER})`}
          />
          {showTip ? (
            <g className="cleanup-halo-tip">
              <circle
                className="cleanup-halo-glow"
                cx={tipX}
                cy={tipY}
                r={10}
              />
              <circle
                className="cleanup-halo-dot"
                cx={tipX}
                cy={tipY}
                r={4.25}
              />
            </g>
          ) : null}
        </svg>
      ) : null}
      <div className="cleanup-halo-center" aria-hidden="true">
        {children}
      </div>
    </div>
  );
}
