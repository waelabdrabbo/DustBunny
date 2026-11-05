import { useTranslation } from "react-i18next";
import { cn, formatBytes, formatCount } from "@/lib/format";
import { sparklineArea, sparklinePath, sparklinePoints } from "./sparkline";

interface Props {
  /** Sizes in bytes, oldest run first. */
  values: readonly number[];
  locale: string;
  className?: string;
}

const WIDTH = 104;
const HEIGHT = 26;

/** Space over time for one location, with the newest run marked. */
export default function TrendSparkline({ values, locale, className }: Props) {
  const { t } = useTranslation();
  const points = sparklinePoints(values, WIDTH, HEIGHT);
  if (points.length === 0) return null;
  const last = points[points.length - 1]!;

  return (
    <svg
      className={cn("trend-sparkline", className)}
      viewBox={`0 0 ${WIDTH} ${HEIGHT}`}
      role="img"
      aria-label={t("history.sparklineLabel", {
        first: formatBytes(values[0]!, locale),
        last: formatBytes(values[values.length - 1]!, locale),
        count: formatCount(values.length, locale),
      })}
    >
      <path
        className="trend-sparkline-area"
        d={sparklineArea(points, HEIGHT)}
      />
      <path className="trend-sparkline-line" d={sparklinePath(points)} />
      <circle className="trend-sparkline-dot" cx={last.x} cy={last.y} r={2.2} />
    </svg>
  );
}
