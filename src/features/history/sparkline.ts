export interface SparkPoint {
  x: number;
  y: number;
}

const round = (value: number) => Math.round(value * 100) / 100;

/**
 * Points for a value series drawn oldest-first, normalized into a box.
 *
 * A flat series sits on the middle line rather than the floor, and fewer than
 * two values has no shape to draw.
 */
export function sparklinePoints(
  values: readonly number[],
  width: number,
  height: number,
): SparkPoint[] {
  if (values.length < 2 || width <= 0 || height <= 0) return [];
  const min = Math.min(...values);
  const max = Math.max(...values);
  const span = max - min;
  const step = width / (values.length - 1);
  return values.map((value, index) => ({
    x: round(index * step),
    y: round(
      span === 0 ? height / 2 : height - ((value - min) / span) * height,
    ),
  }));
}

export function sparklinePath(points: readonly SparkPoint[]): string {
  return points
    .map((point, index) => `${index === 0 ? "M" : "L"}${point.x} ${point.y}`)
    .join(" ");
}

/** The line closed against the floor, for a soft fill under it. */
export function sparklineArea(
  points: readonly SparkPoint[],
  height: number,
): string {
  if (points.length === 0) return "";
  const first = points[0]!;
  const last = points[points.length - 1]!;
  return `${sparklinePath(points)} L${last.x} ${round(height)} L${first.x} ${round(height)} Z`;
}
