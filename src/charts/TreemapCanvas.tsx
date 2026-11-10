import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { hierarchy, treemap, treemapSquarify } from "d3-hierarchy";
import { useTranslation } from "react-i18next";
import { cn, formatBytes, formatPercent } from "@/lib/format";
import { useReducedMotion } from "@/lib/useReducedMotion";
import type { ChartMetric, LayoutNode } from "@/lib/types";
import {
  blendOver,
  brighten,
  chartBase,
  chartSurface,
  familyFill,
  inkFor,
  paletteFor,
  REMAINDER_ALPHA,
  rgb,
} from "./colors";
import {
  TreemapAnimator,
  treemapHeader,
  treemapTargets,
  type TreemapAnimatedTile,
  type TreemapNode,
} from "./treemapMotion";

type LaidNode = TreemapNode;

type LaidLayout = {
  root: LaidNode;
  nodes: LaidNode[];
  headers: WeakMap<TreemapNode, number>;
};

const OUTER_PADDING = 4;
const INNER_PADDING = 2;

interface Props {
  focus: LayoutNode;
  metric: ChartMetric;
  locale: string;
  theme: string;
  onFocus: (id: number) => void;
  onReveal?: (id: number) => void;
  className?: string;
}

interface Hover {
  key: string;
  node: LaidNode;
  x: number;
  y: number;
}

interface LabelTarget {
  tile: TreemapAnimatedTile;
  ink: string;
  header: boolean;
}

export default function TreemapCanvas({
  focus,
  metric,
  locale,
  theme,
  onFocus,
  onReveal,
  className,
}: Props) {
  const { t } = useTranslation();
  const hostRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [hover, setHover] = useState<Hover | null>(null);
  const reducedMotion = useReducedMotion();
  const animatorRef = useRef<TreemapAnimator | null>(null);
  if (animatorRef.current === null) animatorRef.current = new TreemapAnimator();
  const [animating, setAnimating] = useState(false);
  const drawRef = useRef<() => void>(() => {});
  const targetedLayoutRef = useRef<LaidLayout | null>(null);
  const lastSizeRef = useRef<{ width: number; height: number } | null>(null);

  const root = useMemo(() => {
    const hierarchyRoot = hierarchy(focus) as ReturnType<
      typeof hierarchy<LayoutNode>
    > & {
      value?: number;
    };
    hierarchyRoot.each((node) => {
      (node as { value?: number }).value =
        metric === "logical" ? node.data.size : node.data.allocated;
    });
    return hierarchyRoot;
  }, [focus, metric]);

  const layout = useMemo(() => {
    if (size.width < 40 || size.height < 40) return null;
    // A folder's header is decided while its children are placed, and kept so
    // the strip that is drawn is exactly the space they left.
    const headers = new WeakMap<TreemapNode, number>();
    const laid = treemap<LayoutNode>()
      .size([size.width, size.height])
      .tile(treemapSquarify.ratio(1.618))
      .paddingOuter(OUTER_PADDING)
      .paddingInner(INNER_PADDING)
      .paddingTop((node) => {
        const header = treemapHeader(node);
        headers.set(node, header);
        return header || OUTER_PADDING;
      })
      .round(true)(root) as LaidNode;
    const nodes = laid
      .descendants()
      .filter((node) => node.depth > 0 && (node.value ?? 0) > 0)
      .sort((a, b) => a.depth - b.depth) as LaidNode[];
    return { root: laid, nodes, headers };
  }, [root, size.height, size.width]);

  const palette = paletteFor(theme, focus.children?.length ?? 1);

  useEffect(() => {
    // A drill changes the boxes under the pointer; a leftover hover would name
    // the previous folder's tile in the tooltip.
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
    const animator = animatorRef.current;
    if (!animator) return;
    if (!layout) {
      animator.reset();
      targetedLayoutRef.current = null;
      lastSizeRef.current = null;
      setAnimating(false);
      return;
    }
    if (targetedLayoutRef.current === layout) return;
    // A pane or window resize re-divides the same boxes; adopting it keeps the
    // picture attached to the pointer instead of sliding under it.
    const previous = lastSizeRef.current;
    lastSizeRef.current = { width: size.width, height: size.height };
    targetedLayoutRef.current = layout;
    const sizeChanged =
      previous !== null &&
      (previous.width !== size.width || previous.height !== size.height);
    animator.setTarget(
      treemapTargets(layout.nodes, layout.root, layout.headers),
      !reducedMotion && !sizeChanged,
      !reducedMotion,
    );
    setAnimating(!animator.isSettled);
  }, [layout, reducedMotion, size]);

  useEffect(() => {
    if (!reducedMotion) return;
    const animator = animatorRef.current;
    if (!animator || animator.isSettled) return;
    animator.settle();
    setAnimating(false);
    drawRef.current();
  }, [reducedMotion]);

  useEffect(() => {
    if (!animating) return;
    const animator = animatorRef.current;
    if (!animator) return;
    let raf = 0;
    let last = performance.now();
    const tick = (now: number) => {
      const elapsed = Math.min(Math.max((now - last) / 1000, 1 / 240), 0.1);
      last = now;
      const settled = animator.step(elapsed);
      drawRef.current();
      if (settled) setAnimating(false);
      else raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [animating]);

  const draw = useCallback(() => {
    const canvas = canvasRef.current;
    const animator = animatorRef.current;
    if (!canvas || !layout || !animator) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    // Resizing the backing store also clears it, so only do it when the pixel
    // size actually changes; every other draw clears the context itself.
    const pixelWidth = Math.floor(size.width * dpr);
    const pixelHeight = Math.floor(size.height * dpr);
    if (canvas.width !== pixelWidth) canvas.width = pixelWidth;
    if (canvas.height !== pixelHeight) canvas.height = pixelHeight;
    canvas.style.width = `${size.width}px`;
    canvas.style.height = `${size.height}px`;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, size.width, size.height);

    const labels: LabelTarget[] = [];
    const hoverKey = hover?.key ?? null;
    const inset = 1;
    // The canvas is transparent over the chart surface, so a folder's fill is
    // composited with what lies under it; its header ink has to be chosen from
    // that colour, not from the translucent tone alone.
    const backdrop = chartSurface(theme);
    const surfaces = new Map<TreemapNode, string>();

    for (const tile of animator.drawn) {
      if (tile.alpha <= 0.001) continue;
      const width = tile.x1 - tile.x0;
      const height = tile.y1 - tile.y0;
      if (width < 0.5 || height < 0.5) continue;
      const base = chartBase(tile.node.data, tile.branch, palette, theme);
      const level = Math.max(0, tile.depth - 1);
      const tone = familyFill(base, level, theme);
      const toneEnd = familyFill(base, level + 1.5, theme);
      const isHovered = hoverKey === tile.key;
      const fill = isHovered ? brighten(tone) : tone;
      const fillEnd = isHovered ? brighten(toneEnd) : toneEnd;
      const alpha = tile.node.data.is_other
        ? REMAINDER_ALPHA
        : tile.node.children
          ? 0.72
          : 1;
      const parentSurface = tile.node.parent
        ? surfaces.get(tile.node.parent)
        : undefined;
      // The ink is chosen from the colour the tile reaches at full strength,
      // so a label does not flip between dark and light as it fades in.
      const rendered = blendOver(fill, parentSurface ?? backdrop, alpha);
      surfaces.set(tile.node, rendered);
      // Inset fills leave the parent fill showing as a 2px seam instead of
      // drawing an outline around every nested box.
      ctx.globalAlpha = tile.alpha;
      const gradient = ctx.createLinearGradient(
        tile.x0,
        tile.y0,
        tile.x1,
        tile.y1,
      );
      gradient.addColorStop(0, rgb(fill, alpha));
      gradient.addColorStop(1, rgb(fillEnd, alpha));
      ctx.fillStyle = gradient;
      ctx.fillRect(
        tile.x0 + inset,
        tile.y0 + inset,
        Math.max(0, width - inset * 2),
        Math.max(0, height - inset * 2),
      );
      ctx.globalAlpha = 1;

      if (tile.alpha > 0.5) {
        const isLeaf = !tile.node.children || tile.node.children.length === 0;
        if (tile.header > 0 && width >= 60 && height >= tile.header + 12) {
          labels.push({ tile, ink: inkFor(rendered), header: true });
        } else if (isLeaf && width >= 54 && height >= 24) {
          labels.push({ tile, ink: inkFor(rendered), header: false });
        }
      }
    }

    // Labels are a second pass so a parent fill can never cover its child's
    // label. They follow the boxes while they move, so a name stays with the
    // folder it belongs to.
    ctx.direction = "ltr";
    ctx.textAlign = "left";
    ctx.textBaseline = "top";
    for (const { tile, ink, header } of labels) {
      const width = tile.x1 - tile.x0;
      const height = tile.y1 - tile.y0;
      const label =
        tile.node.data.name ||
        t("chart.otherShort", { count: tile.node.data.other_count });
      const value = formatBytes(
        metric === "logical" ? tile.node.data.size : tile.node.data.allocated,
        locale,
      );
      ctx.save();
      ctx.beginPath();
      ctx.rect(
        tile.x0 + 1,
        tile.y0 + 1,
        Math.max(0, width - 2),
        Math.max(0, height - 2),
      );
      ctx.clip();
      ctx.fillStyle = ink;
      if (header) {
        const middle = tile.y0 + tile.header / 2;
        ctx.textBaseline = "middle";
        ctx.globalAlpha = tile.alpha;
        ctx.font =
          '500 10.5px "Geist Mono Variable", "IBM Plex Sans Arabic", monospace';
        const sizeWidth = ctx.measureText(value).width;
        ctx.font =
          '650 11.5px "Geist Variable", "IBM Plex Sans Arabic", sans-serif';
        const text = fitText(ctx, label, width - sizeWidth - 22);
        if (text) ctx.fillText(text, tile.x0 + 7, middle);
        ctx.font =
          '500 10.5px "Geist Mono Variable", "IBM Plex Sans Arabic", monospace';
        ctx.textAlign = "right";
        ctx.globalAlpha = 0.8 * tile.alpha;
        ctx.fillText(value, tile.x1 - 7, middle);
        ctx.restore();
        continue;
      }
      ctx.globalAlpha = tile.alpha;
      ctx.font =
        '600 11px "Geist Variable", "IBM Plex Sans Arabic", sans-serif';
      const text = fitText(ctx, label, width - 12);
      if (text) ctx.fillText(text, tile.x0 + 6, tile.y0 + 5);
      if (height > 32) {
        ctx.font =
          '500 11px "Geist Mono Variable", "IBM Plex Sans Arabic", monospace';
        ctx.globalAlpha = 0.78 * tile.alpha;
        const valueText = fitText(ctx, value, width - 12);
        if (valueText) ctx.fillText(valueText, tile.x0 + 6, tile.y0 + 20);
      }
      ctx.restore();
    }
  }, [hover, layout, locale, metric, palette, size, t, theme]);

  useEffect(() => {
    drawRef.current = draw;
    draw();
  }, [draw]);

  const hitTest = (event: {
    clientX: number;
    clientY: number;
  }): Hover | null => {
    const canvas = canvasRef.current;
    const animator = animatorRef.current;
    if (!canvas || !animator) return null;
    const rect = canvas.getBoundingClientRect();
    const x = event.clientX - rect.left;
    const y = event.clientY - rect.top;
    const tile = animator.tileAt(x, y);
    return tile ? { key: tile.key, node: tile.node, x, y } : null;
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
        onClick={(event) => {
          const hit = hitTest(event);
          if (!hit || hit.node.data.is_other) return;
          if (hit.node.data.is_dir) onFocus(hit.node.data.id);
          else onReveal?.(hit.node.data.id);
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
            <em>{t("inspector.otherGroupHint")}</em>
          ) : null}
        </div>
      ) : null}
    </div>
  );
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
