import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { cn, formatBytes, formatCount, formatDate } from "@/lib/format";
import { sparklinePath, sparklinePoints } from "./sparkline";

export interface SparklineEntry {
  bytes: number;
  date: string;
}

interface Props {
  /** Sizes in bytes, oldest run first. */
  values: readonly number[];
  entries?: readonly SparklineEntry[];
  locale: string;
  compact?: boolean;
  className?: string;
}

const WIDTH = 88;
const HEIGHT = 18;

/** Space over time for one location, with interactive scrubbable points. */
export default function TrendSparkline({
  values,
  entries,
  locale,
  compact = false,
  className,
}: Props) {
  const { t } = useTranslation();
  const gradientId = useId();
  const [hoveredIndex, setHoveredIndex] = useState<number | null>(null);
  const points = sparklinePoints(values, WIDTH, HEIGHT);
  if (points.length === 0) return null;
  const firstVal = values[0] ?? 0;
  const lastVal = values[values.length - 1] ?? 0;
  const tone =
    lastVal < firstVal ? "shrink" : lastVal > firstVal ? "growth" : "flat";
  const last = points[points.length - 1]!;
  const activePoint =
    hoveredIndex !== null ? (points[hoveredIndex] ?? last) : last;
  const lineD = sparklinePath(points);
  const firstPoint = points[0]!;
  const areaD = `${lineD} L ${last.x.toFixed(1)} ${HEIGHT} L ${firstPoint.x.toFixed(1)} ${HEIGHT} Z`;
  const hoveredEntry =
    hoveredIndex !== null && entries ? entries[hoveredIndex] : undefined;
  const hoveredValue = hoveredIndex !== null ? values[hoveredIndex] : undefined;

  const onPointerMove = (event: React.PointerEvent<SVGSVGElement>) => {
    if (compact || points.length < 2) return;
    const rect = event.currentTarget.getBoundingClientRect();
    if (rect.width <= 0) return;
    const ratio = Math.max(
      0,
      Math.min(1, (event.clientX - rect.left) / rect.width),
    );
    const index = Math.round(ratio * (points.length - 1));
    setHoveredIndex(index);
  };

  return (
    <span
      className={cn(
        "trend-sparkline-wrap",
        `is-${tone}`,
        compact && "is-compact",
        className,
      )}
    >
      <svg
        className="trend-sparkline"
        viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
        role="img"
        aria-label={t("history.sparklineLabel", {
          first: formatBytes(firstVal, locale),
          last: formatBytes(lastVal, locale),
          count: formatCount(values.length, locale),
        })}
        onPointerMove={onPointerMove}
        onPointerLeave={() => setHoveredIndex(null)}
      >
        <defs>
          <linearGradient id={gradientId} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="currentColor" stopOpacity="0.28" />
            <stop offset="100%" stopColor="currentColor" stopOpacity="0" />
          </linearGradient>
        </defs>
        <path
          className="trend-sparkline-area"
          d={areaD}
          fill={`url(#${gradientId})`}
        />
        <path className="trend-sparkline-line" d={lineD} />
        <circle
          className="trend-sparkline-dot"
          cx={activePoint.x}
          cy={activePoint.y}
          r={hoveredIndex !== null ? 2.6 : 2}
        />
      </svg>
      {!compact && hoveredValue !== undefined ? (
        <span className="trend-sparkline-readout" role="status">
          <strong>{formatBytes(hoveredValue, locale)}</strong>
          {hoveredEntry?.date ? (
            <small>{formatDate(hoveredEntry.date, locale)}</small>
          ) : null}
        </span>
      ) : null}
    </span>
  );
}
