import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { formatBytes, formatPercent, shortName, cn } from "@/lib/format";
import type { ChartMetric, LayoutNode } from "@/lib/types";
import { brighten, familyFill, hiddenFill, inkFor, paletteFor, rgb } from "./colors";
import { labelRoom } from "./labels";
import {
  layoutSunburst,
  sliceAt,
  type DrawnSlice,
  type LaidNode,
} from "./sunburstLayout";

interface Props {
  focus: LayoutNode;
  metric: ChartMetric;
  locale: string;
  theme: string;
  onFocus: (id: number) => void;
  /** Reveal a file in the system file browser instead of drilling into it. */
  onReveal?: (id: number) => void;
  /** Reveal the entries a remainder stands for, starting at this list row. */
  onGroup?: (from: number) => void;
  /** Leave the focused folder for its parent; absent at the top of the tree. */
  onUp?: () => void;
  className?: string;
}

interface Hover {
  node: LaidNode;
  x: number;
  y: number;
}

export default function SunburstCanvas({
  focus,
  metric,
  locale,
  theme,
  onFocus,
  onReveal,
  onGroup,
  onUp,
  className,
}: Props) {
  const { t } = useTranslation();
  const hostRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [hover, setHover] = useState<Hover | null>(null);
  const nodesRef = useRef<DrawnSlice[]>([]);

  const layout = useMemo(
    () => layoutSunburst(focus, metric, size.width, size.height),
    [focus, metric, size.height, size.width],
  );
  const palette = paletteFor(theme);

  useEffect(() => {
    // A drill changes every slice under the pointer; a leftover hover would name
    // the previous folder's slice in the tooltip.
    setHover(null);
  }, [focus.id]);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      const width = Math.floor(entry.contentRect.width);
      const height = Math.floor(entry.contentRect.height);
      setSize((current) =>
        current.width === width && current.height === height
          ? current
          : { width, height },
      );
    });
    observer.observe(host);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !layout) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    canvas.width = Math.floor(size.width * dpr);
    canvas.height = Math.floor(size.height * dpr);
    canvas.style.width = `${size.width}px`;
    canvas.style.height = `${size.height}px`;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, size.width, size.height);

    const cx = size.width / 2;
    const cy = size.height / 2;
    const innerRadius = layout.innerRadius;
    const drawn: DrawnSlice[] = [];
    const hovered = hover?.node ?? null;

    for (const node of layout.nodes) {
      // Keep the partition's angles (zero at twelve o'clock, clockwise) for hit
      // testing; canvas arcs start at three o'clock, so the drawing shifts only
      // here. Testing against shifted angles would be a quarter turn off.
      const x0 = node.x0;
      const x1 = node.x1;
      const span = x1 - x0;
      if (span <= 0) continue;
      const hidden = node.data.id < 0;
      const base = hidden
        ? hiddenFill(theme)
        : branchColor(layout.branchOf(node), palette);
      const level = Math.max(0, node.depth - 1);
      const tone = familyFill(base, level, theme);
      const isHovered = hovered?.data === node.data;
      const settled = node.data.is_other ? 0.9 : 1;
      const fill = isHovered ? brighten(tone) : tone;
      // Cap the gap at a quarter of the slice on each side. A fixed gap larger
      // than the slice would make a0 pass a1, and canvas draws that reversed
      // arc the long way round — one hairline becomes a huge accidental wedge.
      const gap = Math.min(
        span * 0.25,
        Math.min(0.006, Math.max(0.0012, span * 0.035)),
      );
      const a0 = x0 - Math.PI / 2 + gap;
      const a1 = x1 - Math.PI / 2 - gap;
      if (a1 <= a0) continue;
      const r0 = Math.max(innerRadius + 2, node.y0 + 1);
      const r1 = Math.max(r0 + 1, node.y1 - 1);

      ctx.beginPath();
      ctx.arc(cx, cy, r1, a0, a1);
      ctx.arc(cx, cy, r0, a1, a0, true);
      ctx.closePath();
      ctx.fillStyle = rgb(fill, settled);
      ctx.fill();
      // The slices are separated by the angular gap above, so every slice keeps
      // the same hairline edge. Hovering is signalled by the brighter fill alone;
      // an outline heavier than the hairline reads as a border on the slice.
      ctx.lineWidth = 0.8;
      ctx.strokeStyle = "rgba(16,19,25,0.32)";
      ctx.stroke();
      drawn.push({ node, x0, x1, y0: r0, y1: r1 });
    }
    nodesRef.current = drawn;

    // center disc
    ctx.beginPath();
    ctx.arc(cx, cy, innerRadius, 0, Math.PI * 2);
    ctx.fillStyle = theme === "light" ? "#F7F7F7" : "#141922";
    ctx.fill();
    ctx.lineWidth = 1;
    ctx.strokeStyle = "rgba(160,170,190,0.22)";
    ctx.stroke();

    const centerName = focus.is_other
      ? "+"
      : shortName(focus.name) || t("inspector.allLocations");
    const centerValue = formatBytes(
      metric === "logical" ? focus.size : focus.allocated,
      locale,
    );
    ctx.direction = "ltr";
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillStyle = theme === "light" ? "#1A1F24" : "#EDF0F4";
    ctx.font = `${Math.max(13, Math.min(22, innerRadius * 0.15))}px "Bricolage Grotesque Variable", "IBM Plex Sans Arabic", sans-serif`;
    ctx.fillText(
      truncate(ctx, centerName, innerRadius * 1.8),
      cx,
      cy - innerRadius * 0.14,
    );
    ctx.fillStyle = theme === "light" ? "#5C6670" : "#A3ADBC";
    ctx.font = '500 12px "Geist Mono Variable", "IBM Plex Sans Arabic", monospace';
    ctx.fillText(centerValue, cx, cy + innerRadius * 0.2);

    // labels on the outer rings and any large arcs
    for (const entry of drawn) {
      const { node } = entry;
      if (node.depth > 3) continue;
      const span = entry.x1 - entry.x0;
      const thickness = entry.y1 - entry.y0;
      if (span < 0.12 || thickness < 20) continue;
      const mid = (entry.x0 + entry.x1) / 2 - Math.PI / 2;
      const radius = (entry.y0 + entry.y1) / 2;
      const x = cx + Math.cos(mid) * radius;
      const y = cy + Math.sin(mid) * radius;
      const base = branchColor(layout.branchOf(node), palette);
      ctx.direction = "ltr";
      ctx.fillStyle = inkFor(
        hover?.node.data === node.data ? brighten(base) : base,
      );
      ctx.font = '500 11px "Geist Variable", "IBM Plex Sans Arabic", sans-serif';
      ctx.textAlign = "center";
      const room = labelRoom(span, thickness, radius);
      if (room < 36) continue;
      const label = truncate(
        ctx,
        node.data.name ||
          t("chart.otherShort", { count: node.data.other_count }),
        room,
      );
      if (label.replace("…", "").length >= 5) ctx.fillText(label, x, y);
    }
  }, [focus, hover, layout, locale, metric, palette, size, t, theme]);

  const hitTest = (event: {
    clientX: number;
    clientY: number;
  }): Hover | null => {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    const x = event.clientX - rect.left;
    const y = event.clientY - rect.top;
    const hit = sliceAt(
      nodesRef.current,
      x,
      y,
      size.width / 2,
      size.height / 2,
    );
    return hit ? { node: hit.node, x, y } : null;
  };

  // Only slices the click handler would actually act on read as clickable.
  const clickable = Boolean(
    hover &&
      (!hover.node.data.is_other || (hover.node.depth === 1 && onGroup)),
  );

  return (
    <div ref={hostRef} className={cn("chart-canvas-host", className)}>
      <canvas
        ref={canvasRef}
        className="chart-canvas"
        role="img"
        style={{ cursor: clickable ? "pointer" : "default" }}
        aria-label={`${t("chart.sunburst")}: ${focus.name || t("inspector.allLocations")}, ${formatBytes(
          metric === "logical" ? focus.size : focus.allocated,
          locale,
        )}`}
        onPointerMove={(event) => setHover(hitTest(event))}
        onPointerLeave={() => setHover(null)}
        onClick={(event) => {
          // Hit-test the click itself: a pointer that arrives already over the
          // slice (trackpad tap, accessibility click, a click right after a
          // redraw) must not depend on an earlier pointermove.
          const hit = hitTest(event);
          if (!hit) return;
          if (hit.node.data.is_other) {
            // The ring-one group is exactly the tail of the focused folder's
            // list; the panel can show those entries, so the summary is a
            // control rather than a slice that does nothing.
            if (hit.node.depth === 1 && onGroup) {
              const from =
                focus.children?.findIndex((child) => child.is_other) ?? -1;
              if (from >= 0) onGroup(from);
            }
            return;
          }
          if (hit.node.data.is_dir) onFocus(hit.node.data.id);
          else onReveal?.(hit.node.data.id);
        }}
      />
      {onUp && layout ? (
        // The centre disc is drawn on the canvas, so the way up needs a real
        // element to be clickable, focusable and named. It sits exactly over
        // the disc and lets the drawing show through.
        <button
          type="button"
          className="chart-center-button"
          onClick={onUp}
          aria-label={t("chart.backToParent")}
          title={t("chart.backToParent")}
          style={{
            width: layout.innerRadius * 2,
            height: layout.innerRadius * 2,
          }}
        />
      ) : null}
      {hover ? (
        <div
          className="chart-tooltip"
          style={{
            left: Math.min(Math.max(12, hover.x + 18), size.width - 220),
            top: Math.min(Math.max(12, hover.y + 18), size.height - 96),
          }}
        >
          <strong dir="auto">
            {hover.node.data.name ||
              t("chart.otherShort", { count: hover.node.data.other_count })}
          </strong>
          <span>
            {formatBytes(
              metric === "logical"
                ? hover.node.data.size
                : hover.node.data.allocated,
              locale,
            )}
          </span>
          <small>
            {hover.node.parent && hover.node.parent.value
              ? formatPercent(
                  (hover.node.value ?? 0) / hover.node.parent.value,
                  locale,
                )
              : ""}
          </small>
          {hover.node.data.is_other ? (
            <em>
              {onGroup &&
              hover.node.depth === 1 &&
              focus.children?.some((child) => child.is_other)
                ? t("chart.otherGroupOpenHint")
                : t("inspector.otherGroupHint")}
            </em>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

function branchColor(branch: number, palette: readonly string[]): string {
  if (branch < 0) {
    // A generated remainder has no branch of its own; the last slot is the
    // palette's warm neutral, so it reads as a summary rather than a folder.
    return palette[palette.length - 1] ?? "#6F6A62";
  }
  return palette[branch % palette.length] ?? palette[0] ?? "#7900FF";
}

function truncate(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number,
): string {
  if (!text) return "";
  if (ctx.measureText(text).width <= maxWidth) return text;
  let low = 0;
  let high = text.length;
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    if (ctx.measureText(`${text.slice(0, mid)}…`).width <= maxWidth) low = mid;
    else high = mid - 1;
  }
  return `${text.slice(0, low)}…`;
}
