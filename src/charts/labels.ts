/** The length of the arc a label sits on, in pixels. */
export function chordWidth(span: number, radius: number): number {
  return 2 * radius * Math.sin(Math.min(Math.max(span, 0), Math.PI) / 2);
}

/**
 * The angle a label runs at: along the ring, flipped so it never reads upside
 * down. Angles are the partition's own — clockwise from twelve o'clock.
 */
export function labelAngle(mid: number): number {
  if (mid > Math.PI / 2 && mid < (3 * Math.PI) / 2) return mid - Math.PI;
  if (mid >= (3 * Math.PI) / 2) return mid - Math.PI * 2;
  return mid;
}

/**
 * Whether a horizontal label of this size stays inside the ring sector. A label
 * runs across the ring at the top and along the radius at the side, so the
 * sector's own corners decide, not one width alone.
 */
export function fitsHorizontally(
  mid: number,
  radius: number,
  span: number,
  inner: number,
  outer: number,
  width: number,
  height: number,
): boolean {
  const centerX = Math.cos(mid - Math.PI / 2) * radius;
  const centerY = Math.sin(mid - Math.PI / 2) * radius;
  const halfWidth = width / 2;
  const halfHeight = height / 2;
  const halfSpan = Math.max(0, span / 2);
  const samples: Array<[number, number]> = [
    [-halfWidth, -halfHeight],
    [0, -halfHeight],
    [halfWidth, -halfHeight],
    [-halfWidth, halfHeight],
    [0, halfHeight],
    [halfWidth, halfHeight],
  ];
  for (const [dx, dy] of samples) {
    const x = centerX + dx;
    const y = centerY + dy;
    const r = Math.hypot(x, y);
    if (r < inner || r > outer) return false;
    let angle = Math.atan2(y, x) + Math.PI / 2;
    if (angle < 0) angle += Math.PI * 2;
    let turn = angle - mid;
    if (turn > Math.PI) turn -= Math.PI * 2;
    if (turn < -Math.PI) turn += Math.PI * 2;
    if (Math.abs(turn) > halfSpan) return false;
  }
  return true;
}

/** Cuts a line to fit, ending it with an ellipsis when it does not. */
export function ellipsize(
  measure: (text: string) => number,
  text: string,
  maxWidth: number,
): string {
  if (!text) return "";
  if (measure(text) <= maxWidth) return text;
  let low = 0;
  let high = text.length;
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    if (measure(`${text.slice(0, mid)}…`) <= maxWidth) low = mid;
    else high = mid - 1;
  }
  return `${text.slice(0, low)}…`;
}

/**
 * Breaks a label into the fewest lines that fit `maxWidth`, at most `maxLines`.
 * A word wider than the line is cut, and anything left over marks the last line
 * with an ellipsis.
 */
export function wrapLines(
  measure: (text: string) => number,
  text: string,
  maxWidth: number,
  maxLines: number,
): string[] {
  // Words keep the separator that follows them, so a line can end at a space,
  // an underscore, a dot, or a dash without inventing or losing one.
  const trimmed = text.trim();
  const units = trimmed.match(/[_.\-/]*[^\s_.\-/]+[\s_.\-/]*/g) ?? [];
  if (units.length === 0 || maxLines < 1 || maxWidth < 8) return [];
  const all: string[] = [];
  let line = "";
  for (const unit of units) {
    if (line && measure(`${line}${unit}`.trimEnd()) > maxWidth) {
      all.push(line.trimEnd());
      line = unit;
    } else {
      line = `${line}${unit}`;
    }
  }
  if (line) all.push(line.trimEnd());
  const lines = all.slice(0, maxLines);
  if (all.length > maxLines) {
    lines[lines.length - 1] = `${lines[lines.length - 1]}…`;
  }
  return lines.map((value) => ellipsize(measure, value, maxWidth));
}
