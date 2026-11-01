import { useEffect, useMemo, useRef, useState } from "react";
import {
  hierarchy,
  treemap,
  treemapSquarify,
  type HierarchyRectangularNode,
} from "d3-hierarchy";
import { useTranslation } from "react-i18next";
import { cn, formatBytes, formatPercent } from "@/lib/format";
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

export default function TreemapCanvas({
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
  const nodesRef = useRef<LaidNode[]>([]);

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

    const laid = treemap<LayoutNode>()
      .size([size.width, size.height])
      .tile(treemapSquarify.ratio(1.618))
      .paddingOuter(4)
      .paddingInner(2)
      .round(true)(root) as LaidNode;
    const nodes = laid
      .descendants()
      .filter((node) => node.depth > 0 && (node.value ?? 0) > 0)
      .sort((a, b) => a.depth - b.depth) as LaidNode[];
    nodesRef.current = nodes;
    const hovered = hover?.node ?? null;

    for (const node of nodes) {
      const width = node.x1 - node.x0;
      const height = node.y1 - node.y0;
      if (width < 0.5 || height < 0.5) continue;
      const branch = branchIndex(node, laid);
      const base = palette[branch % palette.length] ?? palette[0] ?? "#7900FF";
      const isHovered = hovered?.data.id === node.data.id;
      const related =
        hovered &&
        (node.ancestors().some((ancestor) => ancestor.data.id === hovered.data.id) ||
          hovered.ancestors().some((ancestor) => ancestor.data.id === node.data.id));
      const alpha = hovered ? (isHovered ? 1 : related ? 0.96 : 0.46) : node.children ? 0.72 : 1;
      // Inset fills leave the parent fill showing as a 1px seam instead of
      // drawing an outline around every nested box.
      ctx.fillStyle = rgb(base, alpha);
      const inset = isHovered ? 0 : 0.7;
      ctx.fillRect(
        node.x0 + inset,
        node.y0 + inset,
        Math.max(0, width - inset * 2),
        Math.max(0, height - inset * 2),
      );
      if (isHovered) {
        ctx.lineWidth = 2;
        ctx.strokeStyle = "rgba(255,255,255,0.92)";
        ctx.strokeRect(node.x0 + 1, node.y0 + 1, width - 2, height - 2);
      }
    }

    // Labels are a second pass so a parent fill can never cover its child's
    // label. Only leaves (and a few large branch headers) are labelled.
    for (const node of nodes) {
      const width = node.x1 - node.x0;
      const height = node.y1 - node.y0;
      const isLeaf = !node.children || node.children.length === 0;
      const isBranchHeader = false;
      if (!isLeaf && !isBranchHeader) continue;
      // A dimmed neighbour is not a label surface; its text would drop under
      // the contrast floor while the pointer is elsewhere.
      if (hovered) {
        const isHovered = hovered.data.id === node.data.id;
        const related =
          node.ancestors().some((ancestor) => ancestor.data.id === hovered.data.id) ||
          hovered.ancestors().some((ancestor) => ancestor.data.id === node.data.id);
        if (!isHovered && !related) continue;
      }
      if (width < 54 || height < 24) continue;
      const branch = branchIndex(node, laid);
      const base = palette[branch % palette.length] ?? palette[0] ?? "#7900FF";
      const label = node.data.name || t("chart.otherShort", { count: node.data.other_count });
      const value = formatBytes(
        metric === "logical" ? node.data.size : node.data.allocated,
        locale,
      );
      ctx.save();
      ctx.beginPath();
      ctx.rect(node.x0 + 1, node.y0 + 1, Math.max(0, width - 2), Math.max(0, height - 2));
      ctx.clip();
      ctx.direction = "ltr";
      ctx.fillStyle = inkFor(base);
      ctx.textAlign = "left";
      ctx.textBaseline = "top";
      ctx.font = `${isBranchHeader ? "650 13px" : "600 11px"} "Geist Variable", "IBM Plex Sans Arabic", sans-serif`;
      const text = fitText(ctx, label, width - (isBranchHeader ? 18 : 12));
      if (text) ctx.fillText(text, node.x0 + (isBranchHeader ? 9 : 6), node.y0 + (isBranchHeader ? 8 : 5));
      if (height > (isBranchHeader ? 42 : 32)) {
        ctx.font = '500 11px "Geist Mono Variable", "IBM Plex Sans Arabic", monospace';
        ctx.globalAlpha = 0.78;
        const valueText = fitText(ctx, value, width - 12);
        if (valueText) {
          ctx.fillText(
            valueText,
            node.x0 + (isBranchHeader ? 9 : 6),
            node.y0 + (isBranchHeader ? 27 : 20),
          );
        }
        ctx.globalAlpha = 1;
      }
      ctx.restore();
    }
  }, [focus, hover, locale, metric, palette, root, size, t, theme]);

  const hitTest = (event: React.PointerEvent<HTMLCanvasElement>): Hover | null => {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    const x = event.clientX - rect.left;
    const y = event.clientY - rect.top;
    let best: LaidNode | null = null;
    for (const node of nodesRef.current) {
      if (x >= node.x0 && x <= node.x1 && y >= node.y0 && y <= node.y1) {
        if (!best || node.depth > best.depth) best = node;
      }
    }
    if (!best) return null;
    return { node: best, x, y };
  };

  // The remainder tile has no click action, so it keeps the arrow.
  const clickable = Boolean(hover && !hover.node.data.is_other);

  return (
    <div ref={hostRef} className={cn("chart-canvas-host", className)}>
      <canvas
        ref={canvasRef}
        className="chart-canvas"
        role="img"
        style={{ cursor: clickable ? "pointer" : "default" }}
        aria-label={`${t("chart.treemap")}: ${focus.name || t("inspector.allLocations")}, ${formatBytes(
          metric === "logical" ? focus.size : focus.allocated,
          locale,
        )}`}
        onPointerMove={(event) => setHover(hitTest(event))}
        onPointerLeave={() => setHover(null)}
        onClick={() => {
          if (!hover || hover.node.data.is_other) return;
          onFocus(hover.node.data.id);
        }}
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
          {hover.node.data.is_other ? <em>{t("inspector.otherGroupHint")}</em> : null}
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

function fitText(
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
