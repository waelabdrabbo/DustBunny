import { useId } from "react";
import { cn, formatCount } from "@/lib/format";
import type { FanSpeed } from "@/lib/types";

function clamp01(value: number): number {
  return Number.isFinite(value) ? Math.min(1, Math.max(0, value)) : 0;
}

export interface HealthPillar {
  key: string;
  label: string;
  tone: "positive" | "warning" | "muted";
}

/** Per-subsystem status strip for the System health summary card. */
export function HealthPillars({
  score,
  label,
  pillars,
}: {
  score: number;
  label: string;
  pillars: HealthPillar[];
}) {
  const share = clamp01(score / 100);
  const tone = score < 75 ? "warning" : "positive";

  return (
    <div
      className="status-viz status-health-pillars"
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(share * 100)}
      data-tone={tone}
    >
      {pillars.map((pillar) => (
        <span
          key={pillar.key}
          className="status-health-pillar"
          data-tone={pillar.tone}
        >
          <span className="status-health-bar" aria-hidden="true" />
          <span className="status-health-label">{pillar.label}</span>
        </span>
      ))}
    </div>
  );
}

/** Per-core vertical bar equalizer for the Processor card. */
export function CoreBars({
  cores,
  usage,
  label,
  tone = "default",
}: {
  cores: number[];
  usage: number;
  label: string;
  tone?: "default" | "warning";
}) {
  const values = cores.length > 0 ? cores : [usage];
  const share = clamp01(usage);

  return (
    <div
      className="status-viz status-core-bars"
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(share * 100)}
      data-tone={tone}
    >
      {values.map((coreUsage, index) => {
        const level = clamp01(coreUsage);
        const coreTone =
          tone === "warning" || level >= 0.9 ? "warning" : "default";
        return (
          <span key={index} className="status-core-col" aria-hidden="true">
            <span
              className="status-core-fill"
              data-tone={coreTone}
              style={{ blockSize: `${Math.max(6, Math.round(level * 100))}%` }}
            />
          </span>
        );
      })}
    </div>
  );
}

export interface BarSegment {
  key: string;
  share: number;
  tone: "accent" | "warning" | "secondary" | "positive";
}

/** Thick segmented composition bar for Memory (Used + Swap) and Disk (Used + Purgeable). */
export function SegmentedBar({
  segments,
  value,
  label,
  tone = "default",
}: {
  segments: BarSegment[];
  value: number;
  label: string;
  tone?: "default" | "warning";
}) {
  const share = clamp01(value);
  const visible = segments.filter((seg) => seg.share > 0.005);

  return (
    <div
      className="status-viz status-seg-wrap"
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(share * 100)}
      data-tone={tone}
    >
      <div className="status-seg-track" aria-hidden="true">
        {visible.map((seg) => (
          <span
            key={seg.key}
            className={cn("status-seg-fill", `is-${seg.tone}`)}
            data-tone={seg.tone === "warning" ? "warning" : tone}
            style={{ inlineSize: `${clamp01(seg.share) * 100}%` }}
          />
        ))}
      </div>
    </div>
  );
}

function buildCurvePath(
  values: number[],
  maxVal: number,
  width: number,
  height: number,
): { line: string; area: string } {
  const padY = 3;
  const usableH = height - padY * 2;
  const pts =
    values.length >= 2
      ? values
      : values.length === 1
        ? [values[0]!, values[0]!]
        : [0, 0];
  const stepX = width / (pts.length - 1);
  const coords = pts.map((val, i) => {
    const ratio = maxVal > 0 ? clamp01(val / maxVal) : 0;
    const x = i * stepX;
    const y = height - padY - ratio * usableH;
    return [x, y] as const;
  });

  const lineParts = coords.map(([x, y], i) => {
    if (i === 0) return `M ${x.toFixed(1)} ${y.toFixed(1)}`;
    const [px, py] = coords[i - 1]!;
    const cx = ((px + x) / 2).toFixed(1);
    return `C ${cx} ${py.toFixed(1)}, ${cx} ${y.toFixed(1)}, ${x.toFixed(1)} ${y.toFixed(1)}`;
  });

  const line = lineParts.join(" ");
  const lastX = coords[coords.length - 1]![0].toFixed(1);
  const firstX = coords[0]![0].toFixed(1);
  const area = `${line} L ${lastX} ${height} L ${firstX} ${height} Z`;
  return { line, area };
}

/** Live rolling area waveform for GPU, Battery, and dual-trace Network cards. */
export function AreaWave({
  series,
  secondary,
  maxValue = 1,
  meterValue,
  label,
  tone = "default",
}: {
  series: number[];
  secondary?: number[];
  maxValue?: number;
  meterValue?: number;
  label: string;
  tone?: "default" | "warning" | "positive";
}) {
  const gradId = useId();
  const width = 200;
  const height = 36;
  const primary = buildCurvePath(series, maxValue, width, height);
  const second = secondary
    ? buildCurvePath(secondary, maxValue, width, height)
    : null;

  const isMeter = meterValue !== undefined;
  const meterShare = isMeter ? clamp01(meterValue) : 0;

  return (
    <div
      className={cn("status-viz status-wave", `is-${tone}`)}
      role={isMeter ? "meter" : undefined}
      aria-label={isMeter ? label : undefined}
      aria-valuemin={isMeter ? 0 : undefined}
      aria-valuemax={isMeter ? 100 : undefined}
      aria-valuenow={isMeter ? Math.round(meterShare * 100) : undefined}
      data-tone={tone}
    >
      <svg
        viewBox={`0 0 ${width} ${height}`}
        preserveAspectRatio="none"
        aria-hidden="true"
      >
        <defs>
          <linearGradient id={gradId} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="currentColor" stopOpacity="0.26" />
            <stop offset="100%" stopColor="currentColor" stopOpacity="0.02" />
          </linearGradient>
        </defs>
        <path
          className="status-wave-area"
          d={primary.area}
          fill={`url(#${gradId})`}
        />
        <path className="status-wave-line" data-tone={tone} d={primary.line} />
        {second ? (
          <path className="status-wave-secondary" d={second.line} />
        ) : null}
      </svg>
    </div>
  );
}

/** Per-fan mini RPM bars for the Fans card. */
export function FanBars({
  fans,
  share,
  label,
  locale,
}: {
  fans: FanSpeed[];
  share: number | null;
  label: string;
  locale: string;
}) {
  const meterShare = share !== null ? clamp01(share) : 0;
  const shown = fans.slice(0, 2);

  return (
    <div
      className="status-viz status-fan-bars"
      role={share !== null ? "meter" : undefined}
      aria-label={share !== null ? label : undefined}
      aria-valuemin={share !== null ? 0 : undefined}
      aria-valuemax={share !== null ? 100 : undefined}
      aria-valuenow={share !== null ? Math.round(meterShare * 100) : undefined}
    >
      {shown.map((fan, index) => {
        const ratio =
          fan.max_rpm && fan.max_rpm > 0 ? clamp01(fan.rpm / fan.max_rpm) : 0;
        return (
          <div key={index} className="status-fan-row" aria-hidden="true">
            <span className="status-fan-track">
              <span
                className="status-fan-fill"
                style={{ inlineSize: `${ratio * 100}%` }}
              />
            </span>
            {shown.length > 1 ? (
              <span className="status-fan-rpm">
                {formatCount(fan.rpm, locale)}
              </span>
            ) : null}
          </div>
        );
      })}
    </div>
  );
}
