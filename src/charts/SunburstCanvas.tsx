import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import {
  cn,
  formatBytes,
  formatPercent,
  percentOf,
  shortName,
} from "@/lib/format";
import { useReducedMotion } from "@/lib/useReducedMotion";
import type { ChartLens, ChartMetric, LayoutNode } from "@/lib/types";
import Tooltip from "@/components/Tooltip";
import {
  brighten,
  centerInks,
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
import { chordWidth, fitsHorizontally, labelAngle, wrapLines } from "./labels";
import {
  layoutSunburst,
  sliceAt,
  type DrawnSlice,
  type LaidNode,
  type SunburstLayout,
} from "./sunburstLayout";
import {
  sunburstEase,
  SunburstAnimator,
  wedgeTargets,
  type SunburstAnimatedWedge,
} from "./sunburstMotion";

export interface ChartCarryItem {
  id: number;
  name: string;
  is_dir: boolean;
  bytes: number;
}

export interface ChartCarryDrop extends ChartCarryItem {
  x: number;
  y: number;
}

interface Props {
  focus: LayoutNode;
  metric: ChartMetric;
  lens?: ChartLens;
  reclaimableIds?: ReadonlySet<number>;
  hoveredId?: number | null;
  onHoverId?: (id: number | null) => void;
  selectedIds?: ReadonlySet<number>;
  onSelect?: (id: number | null) => void;
  /** Names what the centre figure counts when it is more than the focus itself. */
  centerCaption?: string;
  locale: string;
  theme: string;
  onFocus: (id: number) => void;
  /** Reveal a file in the system file browser instead of drilling into it. */
  onReveal?: (id: number) => void;
  /** Drill into the folded remainder slice as its own chart and list. */
  onGroup?: () => void;
  /** Leave the focused folder for its parent; absent at the top of the tree. */
  onUp?: () => void;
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

interface HitSlice extends DrawnSlice {
  key: string;
}

interface LabelTarget {
  wedge: SunburstAnimatedWedge;
  tone: string;
  x0: number;
  x1: number;
  r0: number;
  r1: number;
}

const SunburstCanvas = memo(function SunburstCanvas({
  focus,
  metric,
  lens = "structure",
  reclaimableIds = EMPTY_SET,
  hoveredId = null,
  onHoverId,
  selectedIds = EMPTY_SET,
  onSelect,
  centerCaption,
  locale,
  theme,
  onFocus,
  onReveal,
  onGroup,
  onUp,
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
  const nodesRef = useRef<HitSlice[]>([]);
  const reducedMotion = useReducedMotion();
  const animatorRef = useRef<SunburstAnimator | null>(null);
  if (animatorRef.current === null)
    animatorRef.current = new SunburstAnimator();
  const [animating, setAnimating] = useState(false);
  const animatingRef = useRef(false);
  const drawRef = useRef<() => void>(() => {});
  const targetedLayoutRef = useRef<SunburstLayout | null>(null);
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
  const reclaimable = useMemo(
    () => buildReclaimableIndex(focus, reclaimableIds),
    [focus, reclaimableIds],
  );
  const dominantTypes = useMemo(
    () => (lens === "type" ? buildDominantTypeIndex(focus) : undefined),
    [focus, lens],
  );

  const layout = useMemo(
    () => layoutSunburst(focus, metric, size.width, size.height),
    [focus, metric, size.height, size.width],
  );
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
    tooltipKeyRef.current = null;
    setTooltip(null);
  }, [focus, metric]);

  useLayoutEffect(() => {
    const tip = tooltipRef.current;
    if (!tip || !tooltip) return;
    tip.style.left = `${tooltipPointRef.current.x}px`;
    tip.style.top = `${tooltipPointRef.current.y}px`;
  }, [tooltip]);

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
      lastInputRef.current = null;
      nodesRef.current = [];
      setAnimating(false);
      return;
    }
    if (targetedLayoutRef.current === layout) return;
    // A pane or window resize re-divides the same rings; adopting it keeps the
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
      wedgeTargets(layout),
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

    const cx = size.width / 2;
    const cy = size.height / 2;
    const innerRadius = layout.innerRadius;
    const drawn: HitSlice[] = [];
    const labels: LabelTarget[] = [];
    const hoverKey = hoverKeyRef.current;
    const activeExternalId = hoverKey ? null : hoveredId;
    if (lens === "reclaimable" && !hatchRef.current) {
      hatchRef.current = createHatchPattern(ctx);
    }

    // Each ring is a conic field of per-slice sheens: a slice stays in its own
    // hue and lightens across its arc, so a wide branch never turns into the
    // next branch's colour.
    const ringGradients = new Map<number, CanvasGradient | null>();
    const topLevel = layout.nodes
      .filter(
        (node) => node.depth === 1 && node.data.id >= 0 && !node.data.is_other,
      )
      .sort((left, right) => left.x0 - right.x0);
    const ringGradient = (level: number): CanvasGradient | null => {
      if (
        lens !== "structure" ||
        topLevel.length < 2 ||
        typeof ctx.createConicGradient !== "function"
      )
        return null;
      const cached = ringGradients.get(level);
      if (cached !== undefined) return cached;
      const stops: { offset: number; color: string }[] = [];
      let last = "";
      topLevel.forEach((node) => {
        const branch = layout.branchOf(node);
        if (branch < 0) return;
        const color = familyFill(palette[branch] ?? palette[0]!, level, theme);
        const sheen = familyFill(
          palette[branch] ?? palette[0]!,
          level + 0.5,
          theme,
        );
        const start = node.x0 / (Math.PI * 2);
        const end = node.x1 / (Math.PI * 2);
        if (stops.length === 0) stops.push({ offset: 0, color });
        stops.push({ offset: start, color });
        stops.push({ offset: end, color: sheen });
        last = sheen;
      });
      if (stops.length === 0) {
        ringGradients.set(level, null);
        return null;
      }
      stops.push({ offset: 1, color: last });
      const gradient = ctx.createConicGradient(-Math.PI / 2, cx, cy);
      for (const stop of stops.sort(
        (left, right) => left.offset - right.offset,
      )) {
        gradient.addColorStop(
          Math.max(0, Math.min(1, stop.offset)),
          stop.color,
        );
      }
      ringGradients.set(level, gradient);
      return gradient;
    };

    for (const wedge of animator.drawn) {
      if (wedge.alpha <= 0.001 || wedge.grow <= 0) continue;
      // Keep the partition's angles (zero at twelve o'clock, clockwise) for hit
      // testing; canvas arcs start at three o'clock, so the drawing shifts only
      // here. Testing against shifted angles would be a quarter turn off.
      const span = wedge.x1 - wedge.x0;
      if (span <= 0) continue;
      const outer = wedge.y0 + (wedge.y1 - wedge.y0) * sunburstEase(wedge.grow);
      if (outer - wedge.y0 < 1) continue;
      const r0 = Math.max(innerRadius + 2, wedge.y0 + 1);
      const r1 = Math.max(r0 + 1, outer - 1);
      if (r1 - r0 < 1) continue;
      const level = Math.max(0, wedge.depth - 1);
      const tone = lensFill(
        wedge.node.data,
        lens,
        wedge.branch,
        level,
        palette,
        theme,
        reclaimable,
        nowSec,
        dominantTypes,
      );
      const matchesExternal =
        activeExternalId !== null &&
        hasAncestorId(wedge.node, activeExternalId);
      const isSelected =
        selectedIds.size > 0 && hasSelectedAncestor(wedge.node, selectedIds);
      const isHovered = hoverKey === wedge.key || matchesExternal || isSelected;
      const neutral = wedge.node.data.id < 0 || wedge.node.data.is_other;
      const settled = wedge.node.data.is_other ? REMAINDER_ALPHA : 1;
      const fill = isHovered ? brighten(tone) : tone;
      const gradient = neutral ? null : ringGradient(level);
      // Cap the gap at a quarter of the slice on each side. A fixed gap larger
      // than the slice would make a0 pass a1, and canvas draws that reversed
      // arc the long way round — one hairline becomes a huge accidental wedge.
      const gap = Math.min(
        span * 0.25,
        Math.min(0.006, Math.max(0.0012, span * 0.035)),
      );
      const a0 = wedge.x0 - Math.PI / 2 + gap;
      const a1 = wedge.x1 - Math.PI / 2 - gap;
      if (a1 <= a0) continue;

      ctx.beginPath();
      ctx.arc(cx, cy, r1, a0, a1);
      ctx.arc(cx, cy, r0, a1, a0, true);
      ctx.closePath();
      ctx.globalAlpha = wedge.alpha * settled;
      if (gradient) {
        ctx.fillStyle = gradient;
        ctx.fill();
        if (isHovered) {
          ctx.fillStyle = "rgba(255,255,255,0.14)";
          ctx.fill();
        }
      } else {
        ctx.fillStyle = rgb(fill);
        ctx.fill();
      }
      if (
        lens === "reclaimable" &&
        reclaimable.direct.has(wedge.node.data.id) &&
        hatchRef.current
      ) {
        ctx.fillStyle = hatchRef.current;
        ctx.fill();
      }
      ctx.globalAlpha = wedge.alpha;
      // The slices are separated by the angular gap above; the stroke closes
      // that gap with the card colour so a slice has no outline of its own.
      ctx.lineWidth = isHovered ? 2.4 : 2;
      ctx.strokeStyle = chartSurface(theme);
      ctx.stroke();
      ctx.globalAlpha = 1;

      if (wedge.alpha >= 0.3) {
        drawn.push({
          key: wedge.key,
          node: wedge.node,
          x0: wedge.x0,
          x1: wedge.x1,
          y0: r0,
          y1: r1,
        });
      }
      const thickness = r1 - r0;
      if (
        wedge.depth <= 3 &&
        wedge.alpha > 0.5 &&
        span >= 0.12 &&
        thickness >= 20
      ) {
        labels.push({ wedge, tone, x0: wedge.x0, x1: wedge.x1, r0, r1 });
      }
    }
    nodesRef.current = drawn;

    // center disc
    const center = centerInks(theme);
    ctx.beginPath();
    ctx.arc(cx, cy, innerRadius, 0, Math.PI * 2);
    ctx.fillStyle = center.disc;
    ctx.fill();
    ctx.lineWidth = 1;
    ctx.strokeStyle = center.ring;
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
    ctx.fillStyle = center.title;
    ctx.font = `${Math.max(13, Math.min(22, innerRadius * 0.15))}px "Inter Variable", "IBM Plex Sans Arabic", sans-serif`;
    ctx.fillText(
      truncate(ctx, centerName, innerRadius * 1.8),
      cx,
      cy - innerRadius * 0.14,
    );
    ctx.fillStyle = center.meta;
    ctx.font = '500 12px "Inter Variable", "IBM Plex Sans Arabic", monospace';
    ctx.fillText(centerValue, cx, cy + innerRadius * 0.2);
    if (centerCaption && innerRadius >= 34) {
      ctx.font = `500 ${Math.max(9, Math.min(11, innerRadius * 0.07))}px "Inter Variable", "IBM Plex Sans Arabic", monospace`;
      ctx.fillText(
        truncate(ctx, centerCaption, innerRadius * 1.7),
        cx,
        cy + innerRadius * 0.44,
      );
    }

    // Labels sit in the middle of their ring: across it where the words fit
    // upright, along the arc where they do not, wrapped rather than clipped.
    const lineHeight = 13;
    ctx.direction = "ltr";
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.font = '500 11px "Inter Variable", "IBM Plex Sans Arabic", sans-serif';
    for (const { wedge, tone, x0, x1, r0, r1 } of labels) {
      const span = x1 - x0;
      const mid = (x0 + x1) / 2;
      const radius = (r0 + r1) / 2;
      const thickness = r1 - r0;
      const gap = Math.min(
        span * 0.25,
        Math.min(0.006, Math.max(0.0012, span * 0.035)),
      );
      const innerSpan = Math.max(0, span - gap * 2);
      const label =
        wedge.node.data.name ||
        t("chart.otherShort", { count: wedge.node.data.other_count });
      const labelWidth = ctx.measureText(label).width;
      const upright = fitsHorizontally(
        mid,
        radius,
        Math.max(0, innerSpan - 0.02),
        r0 + 2,
        r1 - 2,
        labelWidth + 6,
        12,
      );
      const room = Math.min(
        chordWidth(innerSpan, r0 + Math.min(6, thickness * 0.25)) * 0.84,
        148,
      );
      if (!upright && room < Math.min(44, labelWidth + 4)) continue;
      const maxLines =
        thickness >= 42
          ? Math.min(2, Math.floor((thickness - 8) / lineHeight))
          : 1;
      const lines = upright
        ? [label]
        : wrapLines(
            (text) => ctx.measureText(text).width,
            label,
            room,
            maxLines,
          );
      if (lines.length === 0) continue;
      const rendered = lines.join(" ");
      if (rendered.includes("…") && rendered.replace(/…/g, "").length < 5) {
        continue;
      }
      const x = cx + Math.cos(mid - Math.PI / 2) * radius;
      const y = cy + Math.sin(mid - Math.PI / 2) * radius;
      ctx.save();
      ctx.translate(x, y);
      ctx.rotate(upright ? 0 : labelAngle(mid));
      ctx.globalAlpha = wedge.alpha;
      ctx.fillStyle = inkFor(tone);
      const top = -((lines.length - 1) * lineHeight) / 2;
      lines.forEach((line, index) => {
        ctx.fillText(line, 0, top + index * lineHeight);
      });
      ctx.restore();
    }
    ctx.globalAlpha = 1;
  }, [
    centerCaption,
    dominantTypes,
    focus,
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
    return hit ? { key: hit.key, node: hit.node } : null;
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
        )}${centerCaption ? ` ${centerCaption}` : ""}`}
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
      {onUp && layout ? (
        // The centre disc is drawn on the canvas, so the way up needs a real
        // element to be clickable, focusable and named. It sits exactly over
        // the disc and lets the drawing show through.
        <Tooltip hint={t("chart.backToParent")}>
          <button
            type="button"
            className="chart-center-button"
            onClick={onUp}
            aria-label={t("chart.backToParent")}
            style={{
              width: layout.innerRadius * 2,
              height: layout.innerRadius * 2,
            }}
          />
        </Tooltip>
      ) : null}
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

export default SunburstCanvas;

const TRUNCATE_CACHE_LIMIT = 4000;
const truncateCache = new Map<string, string>();

function truncate(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number,
): string {
  if (!text) return "";
  const widthKey = Math.max(0, Math.floor(maxWidth));
  const key = `${ctx.font}\0${widthKey}\0${text}`;
  const cached = truncateCache.get(key);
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
  if (truncateCache.size >= TRUNCATE_CACHE_LIMIT) {
    truncateCache.clear();
  }
  truncateCache.set(key, result);
  return result;
}
