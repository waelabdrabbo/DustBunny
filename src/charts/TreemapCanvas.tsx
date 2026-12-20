import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { hierarchy, treemap, treemapSquarify } from "d3-hierarchy";
import { flushSync } from "react-dom";
import { useTranslation } from "react-i18next";
import {
  cn,
  formatBytes,
  formatPercent,
  percentOf,
  shortName,
} from "@/lib/format";
import { detectOs } from "@/lib/platform";
import { useReducedMotion } from "@/lib/useReducedMotion";
import type { ChartLens, ChartMetric, LayoutNode } from "@/lib/types";
import {
  blendOver,
  brighten,
  chartSurface,
  familyFill,
  inkFor,
  paletteFor,
  REMAINDER_ALPHA,
  rgb,
} from "./colors";
import {
  buildDominantTypeIndex,
  buildReclaimableIndex,
  lensFill,
} from "./lenses";
import type { ChartCarryDrop, ChartCarryItem } from "./SunburstCanvas";
import {
  TreemapAnimator,
  treemapHeader,
  treemapTargets,
  treemapTileRadius,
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
  lens?: ChartLens;
  reclaimableIds?: ReadonlySet<number>;
  hoveredId?: number | null;
  onHoverId?: (id: number | null) => void;
  selectedIds?: ReadonlySet<number>;
  onSelect?: (id: number | null) => void;
  locale: string;
  theme: string;
  onFocus: (id: number) => void;
  onReveal?: (id: number) => void;
  onGroup?: () => void;
  onCarryStart?: (item: ChartCarryItem, x: number, y: number) => void;
  onCarryPoint?: (x: number, y: number) => void;
  onCarryEnd?: (drop: ChartCarryDrop | null) => void;
  className?: string;
}

const EMPTY_SET: ReadonlySet<number> = new Set();
const DRAG_THRESHOLD = 9;

function createHatchPattern(
  ctx: CanvasRenderingContext2D,
): CanvasPattern | null {
  if (typeof document === "undefined") return null;
  const tile = document.createElement("canvas");
  tile.width = 8;
  tile.height = 8;
  const tctx = tile.getContext("2d");
  if (!tctx) return null;
  tctx.strokeStyle = "rgba(255, 255, 255, 0.24)";
  tctx.lineWidth = 1.5;
  tctx.beginPath();
  tctx.moveTo(-2, 6);
  tctx.lineTo(6, -2);
  tctx.moveTo(2, 10);
  tctx.lineTo(10, 2);
  tctx.stroke();
  return ctx.createPattern(tile, "repeat");
}

function tilePath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  width: number,
  height: number,
) {
  ctx.beginPath();
  const radius = treemapTileRadius(width, height);
  if (radius > 0 && typeof ctx.roundRect === "function") {
    ctx.roundRect(x, y, width, height, radius);
  } else {
    ctx.rect(x, y, width, height);
  }
}

interface HitResult {
  key: string;
  node: LaidNode;
}

function hasAncestorId(node: LaidNode, targetId: number): boolean {
  let cursor: LaidNode | null = node;
  while (cursor) {
    if (cursor.data.id === targetId) return true;
    cursor = cursor.parent;
  }
  return false;
}

function hasSelectedAncestor(
  node: LaidNode,
  selectedIds: ReadonlySet<number>,
): boolean {
  let cursor: LaidNode | null = node;
  while (cursor) {
    if (selectedIds.has(cursor.data.id)) return true;
    cursor = cursor.parent;
  }
  return false;
}

function topAncestorId(node: LaidNode): number {
  let cursor: LaidNode | null = node;
  while (cursor) {
    if (cursor.depth === 1) return cursor.data.id;
    cursor = cursor.parent;
  }
  return node.data.id;
}

interface LabelTarget {
  tile: TreemapAnimatedTile;
  ink: string;
  header: boolean;
}

const TreemapCanvas = memo(function TreemapCanvas({
  focus,
  metric,
  lens = "structure",
  reclaimableIds = EMPTY_SET,
  hoveredId = null,
  onHoverId,
  selectedIds = EMPTY_SET,
  onSelect,
  locale,
  theme,
  onFocus,
  onReveal,
  onGroup,
  onCarryStart,
  onCarryPoint,
  onCarryEnd,
  className,
}: Props) {
  const { t } = useTranslation();
  const hostRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const hoverKeyRef = useRef<string | null>(null);
  const lastHoverIdRef = useRef<number | null>(null);
  const hoverRafRef = useRef(0);
  const reducedMotion = useReducedMotion();
  const animatorRef = useRef<TreemapAnimator | null>(null);
  if (animatorRef.current === null) animatorRef.current = new TreemapAnimator();
  const [animating, setAnimating] = useState(false);
  const animatingRef = useRef(false);
  const drawRef = useRef<() => void>(() => {});
  const targetedLayoutRef = useRef<LaidLayout | null>(null);
  const lastSizeRef = useRef<{ width: number; height: number } | null>(null);
  const lastInputRef = useRef<{
    focus: LayoutNode;
    metric: ChartMetric;
  } | null>(null);
  const hatchRef = useRef<CanvasPattern | null>(null);
  const dragRef = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    active: boolean;
    item: ChartCarryItem;
  } | null>(null);
  const suppressClickRef = useRef(0);
  const [tooltip, setTooltip] = useState<{
    key: string;
    name: string;
    bytes: number;
    share: number;
  } | null>(null);
  const tooltipKeyRef = useRef<string | null>(null);
  const tooltipRef = useRef<HTMLDivElement>(null);
  const tooltipPointRef = useRef({ x: 0, y: 0 });
  const [nowSec] = useState(() => Math.floor(Date.now() / 1000));

  useEffect(() => {
    tooltipKeyRef.current = null;
    setTooltip(null);
  }, [focus, metric]);

  useLayoutEffect(() => {
    const tip = tooltipRef.current;
    if (!tip || !tooltip) return;
    tip.style.left = `${tooltipPointRef.current.x}px`;
    tip.style.top = `${tooltipPointRef.current.y}px`;
  }, [tooltip]);
  const reclaimable = useMemo(
    () => buildReclaimableIndex(focus, reclaimableIds),
    [focus, reclaimableIds],
  );
  const dominantTypes = useMemo(
    () => (lens === "type" ? buildDominantTypeIndex(focus) : undefined),
    [focus, lens],
  );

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

  const setHoverKey = useCallback((nextKey: string | null) => {
    if (hoverKeyRef.current === nextKey) return;
    hoverKeyRef.current = nextKey;
    if (animatingRef.current || hoverRafRef.current) return;
    hoverRafRef.current = requestAnimationFrame(() => {
      hoverRafRef.current = 0;
      drawRef.current();
    });
  }, []);

  useEffect(() => {
    return () => {
      if (hoverRafRef.current) {
        cancelAnimationFrame(hoverRafRef.current);
        hoverRafRef.current = 0;
      }
    };
  }, []);

  useEffect(() => {
    hoverKeyRef.current = null;
    lastHoverIdRef.current = null;
  }, [focus.id]);

  useEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const redrawsAtOnce = detectOs() === "linux";
    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      const width = Math.floor(entry.contentRect.width);
      const height = Math.floor(entry.contentRect.height);
      const resize = () =>
        setSize((current) =>
          current.width === width && current.height === height
            ? current
            : { width, height },
        );
      if (redrawsAtOnce) flushSync(resize);
      else resize();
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
      lastInputRef.current = null;
      setAnimating(false);
      return;
    }
    if (targetedLayoutRef.current === layout) return;
    // A pane or window resize re-divides the same boxes; adopting it keeps the
    // picture attached to the pointer instead of sliding under it.
    const previousSize = lastSizeRef.current;
    const previousInput = lastInputRef.current;
    lastSizeRef.current = { width: size.width, height: size.height };
    lastInputRef.current = { focus, metric };
    targetedLayoutRef.current = layout;
    const sizeChanged =
      previousSize !== null &&
      (previousSize.width !== size.width ||
        previousSize.height !== size.height);
    const resizeOnly =
      sizeChanged &&
      animator.isSettled &&
      previousInput !== null &&
      previousInput.focus === focus &&
      previousInput.metric === metric;
    animator.setTarget(
      treemapTargets(layout.nodes, layout.root, layout.headers),
      !reducedMotion && !resizeOnly,
      !reducedMotion,
    );
    setAnimating(!animator.isSettled);
  }, [focus, layout, metric, reducedMotion, size]);

  useEffect(() => {
    if (!reducedMotion) return;
    const animator = animatorRef.current;
    if (!animator || animator.isSettled) return;
    animator.settle();
    setAnimating(false);
    drawRef.current();
  }, [reducedMotion]);

  useEffect(() => {
    animatingRef.current = animating;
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
      if (settled) {
        animatingRef.current = false;
        setAnimating(false);
      } else raf = requestAnimationFrame(tick);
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
    if (canvas.width !== pixelWidth || canvas.height !== pixelHeight) {
      canvas.width = pixelWidth;
      canvas.height = pixelHeight;
      canvas.style.width = `${size.width}px`;
      canvas.style.height = `${size.height}px`;
    }
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, size.width, size.height);

    const labels: LabelTarget[] = [];
    const hoverKey = hoverKeyRef.current;
    const activeExternalId = hoverKey ? null : hoveredId;
    const inset = 1;
    if (lens === "reclaimable" && !hatchRef.current) {
      hatchRef.current = createHatchPattern(ctx);
    }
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
      const level = Math.max(0, tile.depth - 1);
      const tone = lensFill(
        tile.node.data,
        lens,
        tile.branch,
        level,
        palette,
        theme,
        reclaimable,
        nowSec,
        dominantTypes,
      );
      const toneEnd =
        lens === "structure" ? familyFill(tone, 1.1, theme) : tone;
      const matchesExternal =
        activeExternalId !== null && hasAncestorId(tile.node, activeExternalId);
      const isSelected =
        selectedIds.size > 0 && hasSelectedAncestor(tile.node, selectedIds);
      const isHovered = hoverKey === tile.key || matchesExternal || isSelected;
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
      // The ink is chosen from the resting fill at full strength, so a label
      // does not flip between dark and light on hover or fade-in.
      const rendered = blendOver(tone, parentSurface ?? backdrop, alpha);
      surfaces.set(tile.node, rendered);
      // Inset fills leave the parent fill showing as a 2px seam instead of
      // drawing an outline around every nested box.
      ctx.globalAlpha = tile.alpha;
      if (fill === fillEnd) {
        ctx.fillStyle = rgb(fill, alpha);
      } else {
        const gradient = ctx.createLinearGradient(
          tile.x0,
          tile.y0,
          tile.x1,
          tile.y1,
        );
        gradient.addColorStop(0, rgb(fill, alpha));
        gradient.addColorStop(1, rgb(fillEnd, alpha));
        ctx.fillStyle = gradient;
      }
      tilePath(
        ctx,
        tile.x0 + inset,
        tile.y0 + inset,
        Math.max(0, width - inset * 2),
        Math.max(0, height - inset * 2),
      );
      ctx.fill();
      if (
        lens === "reclaimable" &&
        reclaimable.direct.has(tile.node.data.id) &&
        hatchRef.current
      ) {
        ctx.fillStyle = hatchRef.current;
        ctx.fill();
      }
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
      tilePath(
        ctx,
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
          '500 10.5px "Inter Variable", "IBM Plex Sans Arabic", monospace';
        const sizeWidth = ctx.measureText(value).width;
        ctx.font =
          '650 11.5px "Inter Variable", "IBM Plex Sans Arabic", sans-serif';
        const text = fitText(ctx, label, width - sizeWidth - 22);
        if (text) ctx.fillText(text, tile.x0 + 7, middle);
        ctx.font =
          '500 10.5px "Inter Variable", "IBM Plex Sans Arabic", monospace';
        ctx.textAlign = "right";
        ctx.globalAlpha = 0.8 * tile.alpha;
        ctx.fillText(value, tile.x1 - 7, middle);
        ctx.restore();
        continue;
      }
      ctx.globalAlpha = tile.alpha;
      ctx.font =
        '600 11px "Inter Variable", "IBM Plex Sans Arabic", sans-serif';
      const text = fitText(ctx, label, width - 12);
      if (text) ctx.fillText(text, tile.x0 + 6, tile.y0 + 5);
      if (height > 32) {
        ctx.font =
          '500 11px "Inter Variable", "IBM Plex Sans Arabic", monospace';
        ctx.globalAlpha = 0.78 * tile.alpha;
        const valueText = fitText(ctx, value, width - 12);
        if (valueText) ctx.fillText(valueText, tile.x0 + 6, tile.y0 + 20);
      }
      ctx.restore();
    }
  }, [
    dominantTypes,
    hoveredId,
    layout,
    lens,
    locale,
    metric,
    nowSec,
    palette,
    reclaimable,
    selectedIds,
    size,
    t,
    theme,
  ]);

  useEffect(() => {
    if (!onCarryStart && !onCarryPoint && !onCarryEnd) return;
    const cancelDrag = () => {
      if (!dragRef.current) return;
      const wasActive = dragRef.current.active;
      dragRef.current = null;
      if (wasActive) {
        suppressClickRef.current = performance.now() + 300;
        onCarryEnd?.(null);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || !dragRef.current) return;
      event.preventDefault();
      cancelDrag();
    };
    const onMove = (event: PointerEvent) => {
      const current = dragRef.current;
      if (!current || current.pointerId !== event.pointerId) return;
      if (!current.active) {
        if (
          Math.hypot(
            event.clientX - current.startX,
            event.clientY - current.startY,
          ) < DRAG_THRESHOLD
        ) {
          return;
        }
        current.active = true;
        setHoverKey(null);
        onCarryStart?.(current.item, event.clientX, event.clientY);
      }
      event.preventDefault();
      onCarryPoint?.(event.clientX, event.clientY);
    };
    const onUp = (event: PointerEvent) => {
      const current = dragRef.current;
      if (!current || current.pointerId !== event.pointerId) return;
      const wasActive = current.active;
      const item = current.item;
      dragRef.current = null;
      if (!wasActive) return;
      suppressClickRef.current = performance.now() + 300;
      onCarryEnd?.({ ...item, x: event.clientX, y: event.clientY });
    };
    window.addEventListener("pointermove", onMove, { passive: false });
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", cancelDrag);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("blur", cancelDrag);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", cancelDrag);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("blur", cancelDrag);
    };
  }, [onCarryEnd, onCarryPoint, onCarryStart, setHoverKey]);

  useEffect(() => {
    drawRef.current = draw;
    draw();
  }, [draw]);

  const hitTest = (event: {
    clientX: number;
    clientY: number;
  }): HitResult | null => {
    const canvas = canvasRef.current;
    const animator = animatorRef.current;
    if (!canvas || !animator) return null;
    const rect = canvas.getBoundingClientRect();
    const x = event.clientX - rect.left;
    const y = event.clientY - rect.top;
    const tile = animator.tileAt(x, y);
    return tile ? { key: tile.key, node: tile.node } : null;
  };

  // The remainder tile has no click action, so it keeps the arrow.

  return (
    <div ref={hostRef} className={cn("chart-canvas-host", className)}>
      <canvas
        ref={canvasRef}
        className="chart-canvas"
        role="img"
        aria-label={`${t("chart.treemap")}: ${focus.name || t("inspector.allLocations")}, ${formatBytes(
          metric === "logical" ? focus.size : focus.allocated,
          locale,
        )}`}
        onPointerDown={(event) => {
          if (
            event.button !== 0 ||
            event.pointerType === "touch" ||
            (!onCarryStart && !onCarryEnd)
          ) {
            return;
          }
          const hit = hitTest(event);
          if (
            !hit ||
            hit.node.data.is_other ||
            hit.node.data.id < 0 ||
            hit.node.data.ext_group !== undefined
          ) {
            return;
          }
          dragRef.current = {
            pointerId: event.pointerId,
            startX: event.clientX,
            startY: event.clientY,
            active: false,
            item: {
              id: hit.node.data.id,
              name: hit.node.data.name,
              is_dir: hit.node.data.is_dir,
              bytes:
                metric === "logical"
                  ? hit.node.data.size
                  : hit.node.data.allocated,
            },
          };
        }}
        onPointerMove={(event) => {
          if (dragRef.current?.active) {
            if (tooltipKeyRef.current !== null) {
              tooltipKeyRef.current = null;
              setTooltip(null);
            }
            return;
          }
          const hit = hitTest(event);
          setHoverKey(hit?.key ?? null);
          const host = hostRef.current;
          if (hit && host) {
            const rect = host.getBoundingClientRect();
            const x = Math.max(
              8,
              Math.min(event.clientX - rect.left + 14, rect.width - 215),
            );
            const y = Math.max(
              8,
              Math.min(event.clientY - rect.top + 14, rect.height - 76),
            );
            tooltipPointRef.current = { x, y };
            if (tooltipRef.current) {
              tooltipRef.current.style.left = `${x}px`;
              tooltipRef.current.style.top = `${y}px`;
            }
            if (tooltipKeyRef.current !== hit.key) {
              tooltipKeyRef.current = hit.key;
              const bytes =
                metric === "logical"
                  ? hit.node.data.size
                  : hit.node.data.allocated;
              const focusTotal =
                metric === "logical" ? focus.size : focus.allocated;
              setTooltip({
                key: hit.key,
                name: hit.node.data.is_other
                  ? t("chart.otherShort", {
                      count: hit.node.data.other_count,
                    })
                  : shortName(hit.node.data.name) || hit.node.data.name,
                bytes,
                share: percentOf(bytes, focusTotal),
              });
            }
          } else if (tooltipKeyRef.current !== null) {
            tooltipKeyRef.current = null;
            setTooltip(null);
          }
          if (onHoverId) {
            let nextHoverId: number | null = null;
            if (hit?.node.data.is_other && hit.node.depth === 1) {
              nextHoverId = hit.node.data.id;
            } else if (
              hit &&
              !hit.node.data.is_other &&
              hit.node.data.id >= 0
            ) {
              nextHoverId = topAncestorId(hit.node);
            }
            if (lastHoverIdRef.current !== nextHoverId) {
              lastHoverIdRef.current = nextHoverId;
              onHoverId(nextHoverId);
            }
          }
        }}
        onPointerLeave={() => {
          setHoverKey(null);
          if (tooltipKeyRef.current !== null) {
            tooltipKeyRef.current = null;
            setTooltip(null);
          }
          if (lastHoverIdRef.current !== null) {
            lastHoverIdRef.current = null;
            onHoverId?.(null);
          }
        }}
        onClick={(event) => {
          if (performance.now() < suppressClickRef.current) return;
          const hit = hitTest(event);
          if (!hit) {
            onSelect?.(null);
            return;
          }
          if (hit.node.data.is_other) {
            if (hit.node.depth === 1 && onGroup) onGroup();
            return;
          }
          if (hit.node.data.id < 0 || hit.node.data.ext_group !== undefined) {
            onFocus(hit.node.data.id);
            return;
          }
          onSelect?.(topAncestorId(hit.node));
        }}
        onDoubleClick={(event) => {
          const hit = hitTest(event);
          if (!hit || hit.node.data.is_other) return;
          if (hit.node.data.is_dir) onFocus(hit.node.data.id);
          else onReveal?.(hit.node.data.id);
        }}
      />
      {tooltip ? (
        <div
          ref={tooltipRef}
          className="chart-tooltip"
          role="presentation"
          aria-hidden="true"
        >
          <strong dir="auto">{tooltip.name}</strong>
          <span>{formatBytes(tooltip.bytes, locale)}</span>
          <small>{formatPercent(tooltip.share, locale)}</small>
        </div>
      ) : null}
    </div>
  );
});

export default TreemapCanvas;

const FIT_TEXT_CACHE_LIMIT = 4000;
const fitTextCache = new Map<string, string>();

function fitText(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number,
): string {
  if (!text) return "";
  const widthKey = Math.max(0, Math.floor(maxWidth));
  const key = `${ctx.font}\0${widthKey}\0${text}`;
  const cached = fitTextCache.get(key);
  if (cached !== undefined) return cached;

  let result: string;
  if (ctx.measureText(text).width <= maxWidth) {
    result = text;
  } else {
    let low = 0;
    let high = text.length;
    while (low < high) {
      const mid = Math.ceil((low + high) / 2);
      if (ctx.measureText(`${text.slice(0, mid)}…`).width <= maxWidth)
        low = mid;
      else high = mid - 1;
    }
    result = `${text.slice(0, low)}…`;
  }
  if (fitTextCache.size >= FIT_TEXT_CACHE_LIMIT) {
    fitTextCache.clear();
  }
  fitTextCache.set(key, result);
  return result;
}
