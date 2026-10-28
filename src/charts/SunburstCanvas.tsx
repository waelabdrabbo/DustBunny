import { useEffect, useMemo, useRef, useState } from "react";
import { hierarchy, partition, type HierarchyRectangularNode } from "d3-hierarchy";
import { useTranslation } from "react-i18next";
import { formatBytes, formatPercent, shortName, cn } from "@/lib/format";
import type { ChartMetric, LayoutNode } from "@/lib/types";
import { inkFor, paletteFor, rgb } from "./colors";

type LaidNode = HierarchyRectangularNode<LayoutNode>;

interface Props {
  focus: LayoutNode;
  metric: ChartMetric;
  locale: string;
  theme: string;
  onFocus: (id: number) => void;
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
  className,
}: Props) {
  const { t } = useTranslation();
  const hostRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [hover, setHover] = useState<Hover | null>(null);
  const nodesRef = useRef<Array<{ node: LaidNode; x0: number; x1: number; y0: number; y1: number }>>([]);

  const root = useMemo(() => {
    const hierarchyRoot = hierarchy(focus) as ReturnType<typeof hierarchy<LayoutNode>> & {
      value?: number;
    };
    hierarchyRoot.each((node) => {
      (node as { value?: number }).value =
        metric === "logical" ? node.data.size : node.data.allocated;
    });
    return hierarchyRoot;
  }, [focus, metric]);

  const palette = paletteFor(theme);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      const width = Math.floor(entry.contentRect.width);
      const height = Math.floor(entry.contentRect.height);
      setSize((current) =>
        current.width === width && current.height === height ? current : { width, height },
      );
    });
    observer.observe(host);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || size.width < 40 || size.height < 40) return;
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
    const maxRadius = Math.max(20, Math.min(size.width, size.height) / 2 - 44);
    const layout = partition<LayoutNode>().size([Math.PI * 2, maxRadius])(root);
    const laidNodes = layout.descendants() as LaidNode[];
    const innerRadius = layout.y1 ?? 0;
    const rendered: Array<{ node: LaidNode; x0: number; x1: number; y0: number; y1: number }> = [];
    const hovered = hover?.node ?? null;

    for (const node of laidNodes) {
      if (node.depth === 0 || !node.data.is_dir && node.depth > 0 && !Number.isFinite(node.value ?? 0)) {
        // draw files too; this branch only protects NaN values
      }
      if (node.depth === 0) continue;
      const x0 = node.x0 - Math.PI / 2;
      const x1 = node.x1 - Math.PI / 2;
      if (x1 - x0 <= 0.0004) continue;
      const branch = branchIndex(node, layout);
      const base = palette[branch % palette.length] ?? palette[0] ?? "#F4B860";
      const isHovered = hovered?.data.id === node.data.id;
      const related =
        hovered &&
        (node.ancestors().some((ancestor) => ancestor.data.id === hovered.data.id) ||
          hovered.ancestors().some((ancestor) => ancestor.data.id === node.data.id));
      const alpha = hovered ? (isHovered ? 1 : related ? 0.92 : 0.48) : node.depth === 1 ? 0.98 : 0.88;
      const gap = Math.min(0.006, Math.max(0.0012, (x1 - x0) * 0.035));
      const a0 = x0 + gap;
      const a1 = x1 - gap;
      const r0 = Math.max(innerRadius + 2, node.y0 + 1);
      const r1 = Math.max(r0 + 1, node.y1 - 1);

      ctx.beginPath();
      ctx.arc(cx, cy, r1, a0, a1);
      ctx.arc(cx, cy, r0, a1, a0, true);
      ctx.closePath();
      ctx.fillStyle = rgb(base, alpha);
      ctx.fill();
      if (isHovered) {
        ctx.lineWidth = 2;
        ctx.strokeStyle = "rgba(255,255,255,0.9)";
        ctx.stroke();
      } else {
        ctx.lineWidth = 0.8;
        ctx.strokeStyle = "rgba(16,19,25,0.32)";
        ctx.stroke();
      }
      rendered.push({ node, x0, x1, y0: r0, y1: r1 });
    }
    nodesRef.current = rendered;

    // center disc
    ctx.beginPath();
    ctx.arc(cx, cy, innerRadius, 0, Math.PI * 2);
    ctx.fillStyle = theme === "light" ? "#F8F8F5" : "#141922";
    ctx.fill();
    ctx.lineWidth = 1;
    ctx.strokeStyle = "rgba(160,170,190,0.22)";
    ctx.stroke();

    const centerName = focus.is_other
      ? "+"
      : shortName(focus.name) || t("inspector.allLocations");
    const centerValue = formatBytes(metric === "logical" ? focus.size : focus.allocated, locale);
    ctx.direction = "ltr";
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillStyle = theme === "light" ? "#1A1F24" : "#EDF0F4";
    ctx.font = `${Math.max(13, Math.min(22, innerRadius * 0.15))}px "Bricolage Grotesque", "IBM Plex Sans Arabic", sans-serif`;
    ctx.fillText(truncate(ctx, centerName, innerRadius * 1.35), cx, cy - innerRadius * 0.1);
    ctx.fillStyle = theme === "light" ? "#5C6670" : "#A3ADBC";
    ctx.font = '500 12px "Geist Mono", "IBM Plex Sans Arabic", monospace';
    ctx.fillText(centerValue, cx, cy + innerRadius * 0.16);

    // labels on the outer rings and any large arcs
    for (const entry of rendered) {
      const { node } = entry;
      if (node.depth > 3) continue;
      const span = entry.x1 - entry.x0;
      const thickness = entry.y1 - entry.y0;
      if (span < 0.12 || thickness < 20) continue;
      const mid = (entry.x0 + entry.x1) / 2;
      const radius = (entry.y0 + entry.y1) / 2;
      const x = cx + Math.cos(mid) * radius;
      const y = cy + Math.sin(mid) * radius;
      const branch = branchIndex(node, layout);
      const base = palette[branch % palette.length] ?? palette[0] ?? "#F4B860";
      ctx.direction = "ltr";
      ctx.fillStyle = inkFor(base);
      ctx.font = '500 11px "Geist", "IBM Plex Sans Arabic", sans-serif';
      ctx.textAlign = "center";
      const maxWidth = Math.min(span * radius * 0.85, radius * 0.7, 110);
      const label = truncate(ctx, node.data.name || t("chart.otherShort", { count: node.data.other_count }), maxWidth);
      if (label) ctx.fillText(label, x, y);
    }
  }, [focus, hover, locale, metric, palette, root, size, t, theme]);

  const hitTest = (event: React.PointerEvent<HTMLCanvasElement>): Hover | null => {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    const x = event.clientX - rect.left;
    const y = event.clientY - rect.top;
    const cx = size.width / 2;
    const cy = size.height / 2;
    const dx = x - cx;
    const dy = y - cy;
    const radius = Math.hypot(dx, dy);
    let angle = Math.atan2(dy, dx) + Math.PI / 2;
    if (angle < 0) angle += Math.PI * 2;
    let best: { node: LaidNode; x0: number; x1: number; y0: number; y1: number } | null = null;
    for (const entry of nodesRef.current) {
      if (angle >= entry.x0 && angle <= entry.x1 && radius >= entry.y0 && radius <= entry.y1) {
        if (!best || entry.node.depth > best.node.depth) best = entry;
      }
    }
    if (!best) return null;
    return { node: best.node, x, y };
  };

  return (
    <div ref={hostRef} className={cn("chart-canvas-host", className)}>
      <canvas
        ref={canvasRef}
        className="chart-canvas"
        role="img"
        aria-label={`${t("chart.sunburst")}: ${focus.name || t("inspector.allLocations")}, ${formatBytes(
          metric === "logical" ? focus.size : focus.allocated,
          locale,
        )}`}
        onPointerMove={(event) => setHover(hitTest(event))}
        onPointerLeave={() => setHover(null)}
        onClick={() => {
          if (!hover) return;
          if (hover.node.data.is_other) return;
          onFocus(hover.node.data.id);
        }}
        style={{ cursor: hover && !hover.node.data.is_other ? "pointer" : "default" }}
      />
      {hover ? (
        <div
          className="chart-tooltip"
          style={{
            left: Math.min(Math.max(12, hover.x + 18), size.width - 220),
            top: Math.min(Math.max(12, hover.y + 18), size.height - 96),
          }}
        >
          <strong dir="auto">{hover.node.data.name || t("chart.otherShort", { count: hover.node.data.other_count })}</strong>
          <span>{formatBytes(metric === "logical" ? hover.node.data.size : hover.node.data.allocated, locale)}</span>
          <small>
            {hover.node.parent && hover.node.parent.value
              ? formatPercent((hover.node.value ?? 0) / hover.node.parent.value, locale)
              : ""}
          </small>
          {hover.node.data.is_other ? (
            <em>{t("inspector.otherGroupHint")}</em>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

function branchIndex(node: LaidNode, root: LaidNode): number {
  let current: LaidNode = node;
  while (current.parent && current.parent !== root) {
    current = current.parent;
  }
  if (!root.children) return 0;
  return Math.max(0, root.children.indexOf(current));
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
