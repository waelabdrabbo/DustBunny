import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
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
import Tooltip from "@/components/Tooltip";
import {
  blendOver,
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
  separatorWidth,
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
const WIDE_GRADIENT_SPAN = 0.14;
const HOVER_SEPARATOR = 1.2;
const LABEL_FONT =
  '500 11px "Inter Variable", "IBM Plex Sans Arabic", sans-serif';
const LABEL_LINE_HEIGHT = 13;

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
  a0: number;
  a1: number;
  depth: number;
  branch: number;
}

interface LabelTarget {
  wedge: SunburstAnimatedWedge;
  ink: string;
  x0: number;
  x1: number;
  r0: number;
  r1: number;
}

interface RenderedLabel {
  key: string;
  lines: string[];
  x: number;
  y: number;
  angle: number;
  ink: string;
}

interface WedgeStyle {
  tone: string;
  fillRgb: string;
  brightRgb: string;
  midRgb: string;
  ink: string;
  neutral: boolean;
  settledAlpha: number;
  reclaimableDirect: boolean;
}

interface BranchRange {
  x0: number;
  x1: number;
}

interface BaseCache {
  canvas: HTMLCanvasElement;
  layout: SunburstLayout;
  lens: ChartLens;
  theme: string;
  metric: ChartMetric;
  locale: string;
  centerCaption: string | undefined;
  reclaimable: ReturnType<typeof buildReclaimableIndex>;
  dominantTypes: ReturnType<typeof buildDominantTypeIndex> | undefined;
  pixelWidth: number;
  pixelHeight: number;
  slices: HitSlice[];
  sliceByKey: Map<string, HitSlice>;
  labelByKey: Map<string, RenderedLabel>;
}

interface GradientCache {
  ctx: CanvasRenderingContext2D;
  layout: SunburstLayout;
  lens: ChartLens;
  theme: string;
  cx: number;
  cy: number;
  width: number;
  height: number;
  rings: Map<number, CanvasGradient | CanvasPattern | null>;
}

interface TooltipSnapshot {
  name: string;
  bytes: string;
  share: string;
}

function addWedgeSubpath(
  ctx: CanvasRenderingContext2D,
  cx: number,
  cy: number,
  r0: number,
  r1: number,
  a0: number,
  a1: number,
): void {
  ctx.moveTo(cx + Math.cos(a0) * r1, cy + Math.sin(a0) * r1);
  ctx.arc(cx, cy, r1, a0, a1);
  ctx.arc(cx, cy, r0, a1, a0, true);
  ctx.closePath();
}

function strokeSeparators(
  ctx: CanvasRenderingContext2D,
  slices: readonly HitSlice[],
  cx: number,
  cy: number,
  color: string,
  scale = 1,
): void {
  const byWidth = new Map<number, HitSlice[]>();
  for (const slice of slices) {
    const width = separatorWidth(slice);
    if (width === 0) continue;
    const list = byWidth.get(width);
    if (list) list.push(slice);
    else byWidth.set(width, [slice]);
  }
  ctx.globalAlpha = 1;
  ctx.strokeStyle = color;
  for (const [width, list] of byWidth) {
    ctx.beginPath();
    for (const s of list) {
      addWedgeSubpath(ctx, cx, cy, s.y0, s.y1, s.a0, s.a1);
    }
    ctx.lineWidth = width * scale;
    ctx.stroke();
  }
}

function wedgeGap(span: number): number {
  return Math.min(span * 0.25, Math.min(0.006, Math.max(0.0012, span * 0.035)));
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
  const hoveredIdRef = useRef<number | null>(hoveredId);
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
  const baseCacheRef = useRef<BaseCache | null>(null);
  const gradientCacheRef = useRef<GradientCache | null>(null);
  const dragRef = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    active: boolean;
    item: ChartCarryItem;
  } | null>(null);
  const suppressClickRef = useRef(0);
  const [tooltipVisible, setTooltipVisible] = useState(false);
  const tooltipKeyRef = useRef<string | null>(null);
  const tooltipDataRef = useRef<TooltipSnapshot | null>(null);
  const tooltipRef = useRef<HTMLDivElement>(null);
  const tooltipNameRef = useRef<HTMLElement>(null);
  const tooltipBytesRef = useRef<HTMLSpanElement>(null);
  const tooltipShareRef = useRef<HTMLElement>(null);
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

  const topLevel = useMemo(() => {
    if (!layout) return [];
    return layout.nodes
      .filter(
        (node) => node.depth === 1 && node.data.id >= 0 && !node.data.is_other,
      )
      .sort((left, right) => left.x0 - right.x0);
  }, [layout]);

  const branchRanges = useMemo(() => {
    const map = new Map<number, BranchRange>();
    if (!layout) return map;
    for (const node of topLevel) {
      const branch = layout.branchOf(node);
      if (branch >= 0) map.set(branch, { x0: node.x0, x1: node.x1 });
    }
    return map;
  }, [layout, topLevel]);

  const styleMap = useMemo(() => {
    const map = new WeakMap<LaidNode, WedgeStyle>();
    if (!layout) return map;
    const useStructureSheen = lens === "structure" && topLevel.length >= 2;
    for (const node of layout.nodes) {
      const branch = layout.branchOf(node);
      const level = Math.max(0, node.depth - 1);
      const tone = lensFill(
        node.data,
        lens,
        branch,
        level,
        palette,
        theme,
        reclaimable,
        nowSec,
        dominantTypes,
      );
      const neutral = node.data.id < 0 || node.data.is_other;
      const fillRgb = rgb(tone);
      let midRgb = fillRgb;
      if (useStructureSheen && !neutral && branch >= 0) {
        const range = branchRanges.get(branch);
        if (range && range.x1 > range.x0) {
          const midAngle = (node.x0 + node.x1) / 2;
          const tPos = Math.max(
            0,
            Math.min(1, (midAngle - range.x0) / (range.x1 - range.x0)),
          );
          const base = palette[branch] ?? palette[0]!;
          const startColor = familyFill(base, level, theme);
          const sheenColor = familyFill(base, level + 0.5, theme);
          midRgb = rgb(blendOver(sheenColor, startColor, tPos));
        }
      }
      map.set(node, {
        tone,
        fillRgb,
        brightRgb: rgb(brighten(tone)),
        midRgb,
        ink: inkFor(tone),
        neutral,
        settledAlpha: node.data.is_other ? REMAINDER_ALPHA : 1,
        reclaimableDirect:
          lens === "reclaimable" && reclaimable.direct.has(node.data.id),
      });
    }
    return map;
  }, [
    branchRanges,
    dominantTypes,
    layout,
    lens,
    nowSec,
    palette,
    reclaimable,
    theme,
    topLevel.length,
  ]);

  const scheduleHoverDraw = useCallback(() => {
    if (animatingRef.current || hoverRafRef.current) return;
    hoverRafRef.current = requestAnimationFrame(() => {
      hoverRafRef.current = 0;
      drawRef.current();
    });
  }, []);

  const setHoverKey = useCallback(
    (nextKey: string | null) => {
      if (hoverKeyRef.current === nextKey) return;
      hoverKeyRef.current = nextKey;
      scheduleHoverDraw();
    },
    [scheduleHoverDraw],
  );

  useEffect(() => {
    hoveredIdRef.current = hoveredId;
    if (hoverKeyRef.current !== null || animatingRef.current) return;
    scheduleHoverDraw();
  }, [hoveredId, scheduleHoverDraw]);

  useEffect(() => {
    tooltipKeyRef.current = null;
    tooltipDataRef.current = null;
    setTooltipVisible(false);
  }, [focus, locale, metric]);

  const syncTooltipDom = useCallback(() => {
    const tip = tooltipRef.current;
    const data = tooltipDataRef.current;
    if (!tip || !data) return;
    tip.style.left = `${tooltipPointRef.current.x}px`;
    tip.style.top = `${tooltipPointRef.current.y}px`;
    if (tooltipNameRef.current) tooltipNameRef.current.textContent = data.name;
    if (tooltipBytesRef.current)
      tooltipBytesRef.current.textContent = data.bytes;
    if (tooltipShareRef.current)
      tooltipShareRef.current.textContent = data.share;
  }, []);

  useLayoutEffect(() => {
    if (tooltipVisible) syncTooltipDom();
  }, [syncTooltipDom, tooltipVisible]);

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
      nodesRef.current = [];
      baseCacheRef.current = null;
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

    const cx = size.width / 2;
    const cy = size.height / 2;
    const innerRadius = layout.innerRadius;
    const surfaceColor = chartSurface(theme);
    const hoverKey = hoverKeyRef.current;
    const activeExternalId = hoverKey ? null : hoveredIdRef.current;
    const canUseConic =
      lens === "structure" &&
      topLevel.length >= 2 &&
      typeof ctx.createConicGradient === "function";

    const getRingFill = (
      targetCtx: CanvasRenderingContext2D,
      level: number,
      preferPattern: boolean,
    ): CanvasGradient | CanvasPattern | null => {
      if (!canUseConic) return null;
      let cache = gradientCacheRef.current;
      if (
        preferPattern &&
        (!cache ||
          cache.ctx !== targetCtx ||
          cache.layout !== layout ||
          cache.lens !== lens ||
          cache.theme !== theme ||
          cache.cx !== cx ||
          cache.cy !== cy ||
          cache.width !== size.width ||
          cache.height !== size.height)
      ) {
        cache = {
          ctx: targetCtx,
          layout,
          lens,
          theme,
          cx,
          cy,
          width: size.width,
          height: size.height,
          rings: new Map(),
        };
        gradientCacheRef.current = cache;
      }
      if (preferPattern && cache) {
        const cached = cache.rings.get(level);
        if (cached !== undefined) return cached;
      }
      const stops: { offset: number; color: string }[] = [];
      let last = "";
      for (const node of topLevel) {
        const branch = layout.branchOf(node);
        if (branch < 0) continue;
        const base = palette[branch] ?? palette[0]!;
        const color = familyFill(base, level, theme);
        const sheen = familyFill(base, level + 0.5, theme);
        const start = node.x0 / (Math.PI * 2);
        const end = node.x1 / (Math.PI * 2);
        if (stops.length === 0) stops.push({ offset: 0, color });
        stops.push({ offset: start, color });
        stops.push({ offset: end, color: sheen });
        last = sheen;
      }
      if (stops.length === 0) {
        if (preferPattern && cache) cache.rings.set(level, null);
        return null;
      }
      stops.push({ offset: 1, color: last });
      stops.sort((left, right) => left.offset - right.offset);

      // CoreGraphics software-rasterizes conic gradients on every fill(); bake
      // each ring's conic field once into a half-scale offscreen canvas pattern
      // so animation frames sample a GPU texture instead.
      if (
        preferPattern &&
        typeof document !== "undefined" &&
        typeof DOMMatrix !== "undefined" &&
        typeof targetCtx.createPattern === "function" &&
        size.width > 0 &&
        size.height > 0
      ) {
        const scale = 0.5;
        const field = document.createElement("canvas");
        field.width = Math.max(2, Math.ceil(size.width * scale));
        field.height = Math.max(2, Math.ceil(size.height * scale));
        const fctx = field.getContext("2d");
        if (fctx && typeof fctx.createConicGradient === "function") {
          const gradient = fctx.createConicGradient(
            -Math.PI / 2,
            cx * scale,
            cy * scale,
          );
          for (const stop of stops) {
            gradient.addColorStop(
              Math.max(0, Math.min(1, stop.offset)),
              stop.color,
            );
          }
          fctx.fillStyle = gradient;
          fctx.fillRect(0, 0, field.width, field.height);
          const pattern = targetCtx.createPattern(field, "no-repeat");
          if (pattern && typeof pattern.setTransform === "function") {
            pattern.setTransform(new DOMMatrix().scale(1 / scale, 1 / scale));
            cache?.rings.set(level, pattern);
            return pattern;
          }
        }
      }

      const gradient = targetCtx.createConicGradient(-Math.PI / 2, cx, cy);
      for (const stop of stops) {
        gradient.addColorStop(
          Math.max(0, Math.min(1, stop.offset)),
          stop.color,
        );
      }
      if (preferPattern && cache) cache.rings.set(level, gradient);
      return gradient;
    };

    const getStyle = (wedge: SunburstAnimatedWedge | HitSlice): WedgeStyle => {
      const existing = styleMap.get(wedge.node);
      if (existing) return existing;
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
      const fillRgb = rgb(tone);
      return {
        tone,
        fillRgb,
        brightRgb: rgb(brighten(tone)),
        midRgb: fillRgb,
        ink: inkFor(tone),
        neutral: wedge.node.data.id < 0 || wedge.node.data.is_other,
        settledAlpha: wedge.node.data.is_other ? REMAINDER_ALPHA : 1,
        reclaimableDirect:
          lens === "reclaimable" && reclaimable.direct.has(wedge.node.data.id),
      };
    };

    const drawCenterDisc = (targetCtx: CanvasRenderingContext2D) => {
      const center = centerInks(theme);
      targetCtx.beginPath();
      targetCtx.arc(cx, cy, innerRadius, 0, Math.PI * 2);
      targetCtx.fillStyle = center.disc;
      targetCtx.fill();
      targetCtx.lineWidth = 1;
      targetCtx.strokeStyle = center.ring;
      targetCtx.stroke();

      const centerName = focus.is_other
        ? "+"
        : shortName(focus.name) || t("inspector.allLocations");
      const centerValue = formatBytes(
        metric === "logical" ? focus.size : focus.allocated,
        locale,
      );
      targetCtx.direction = "ltr";
      targetCtx.textAlign = "center";
      targetCtx.textBaseline = "middle";
      targetCtx.fillStyle = center.title;
      targetCtx.font = `${Math.max(13, Math.min(22, innerRadius * 0.15))}px "Inter Variable", "IBM Plex Sans Arabic", sans-serif`;
      targetCtx.fillText(
        truncate(targetCtx, centerName, innerRadius * 1.8),
        cx,
        cy - innerRadius * 0.14,
      );
      targetCtx.fillStyle = center.meta;
      targetCtx.font =
        '500 12px "Inter Variable", "IBM Plex Sans Arabic", monospace';
      targetCtx.fillText(centerValue, cx, cy + innerRadius * 0.2);
      if (centerCaption && innerRadius >= 34) {
        targetCtx.font = `500 ${Math.max(9, Math.min(11, innerRadius * 0.07))}px "Inter Variable", "IBM Plex Sans Arabic", monospace`;
        targetCtx.fillText(
          truncate(targetCtx, centerCaption, innerRadius * 1.7),
          cx,
          cy + innerRadius * 0.44,
        );
      }
    };

    const layoutAndDrawLabels = (
      targetCtx: CanvasRenderingContext2D,
      labels: LabelTarget[],
      record?: Map<string, RenderedLabel>,
    ) => {
      targetCtx.direction = "ltr";
      targetCtx.textAlign = "center";
      targetCtx.textBaseline = "middle";
      targetCtx.font = LABEL_FONT;
      const measure = (text: string) => measureWidth(targetCtx, text);

      for (const { wedge, ink, x0, x1, r0, r1 } of labels) {
        const span = x1 - x0;
        const mid = (x0 + x1) / 2;
        const radius = (r0 + r1) / 2;
        const thickness = r1 - r0;
        const gap = wedgeGap(span);
        const innerSpan = Math.max(0, span - gap * 2);
        const label =
          wedge.node.data.name ||
          t("chart.otherShort", { count: wedge.node.data.other_count });
        const labelWidth = measure(label);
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
            ? Math.min(2, Math.floor((thickness - 8) / LABEL_LINE_HEIGHT))
            : 1;
        const lines = upright
          ? [label]
          : wrapLines(measure, label, room, maxLines);
        if (lines.length === 0) continue;
        const rendered = lines.join(" ");
        if (rendered.includes("…") && rendered.replace(/…/g, "").length < 5) {
          continue;
        }
        const x = cx + Math.cos(mid - Math.PI / 2) * radius;
        const y = cy + Math.sin(mid - Math.PI / 2) * radius;
        const angle = upright ? 0 : labelAngle(mid);
        drawRenderedLabel(targetCtx, lines, x, y, angle, ink, wedge.alpha);
        if (record) {
          record.set(wedge.key, {
            key: wedge.key,
            lines,
            x,
            y,
            angle,
            ink,
          });
        }
      }
      targetCtx.globalAlpha = 1;
    };

    const drawSettledScene = (
      targetCtx: CanvasRenderingContext2D,
      recordLabels?: Map<string, RenderedLabel>,
    ): HitSlice[] => {
      targetCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
      targetCtx.clearRect(0, 0, size.width, size.height);
      if (lens === "reclaimable" && !hatchRef.current) {
        hatchRef.current = createHatchPattern(targetCtx);
      }

      const drawn: HitSlice[] = [];
      const labels: LabelTarget[] = [];
      const gradientByLevel = new Map<number, HitSlice[]>();
      const solidByColor = new Map<string, HitSlice[]>();
      const neutralSlices: { slice: HitSlice; style: WedgeStyle }[] = [];
      const hatchSlices: HitSlice[] = [];

      for (const wedge of animator.drawn) {
        if (wedge.alpha <= 0.001 || wedge.grow <= 0) continue;
        const span = wedge.x1 - wedge.x0;
        if (span <= 0) continue;
        const r0 = Math.max(innerRadius + 2, wedge.y0 + 1);
        const r1 = Math.max(r0 + 1, wedge.y1 - 1);
        if (r1 - r0 < 1) continue;
        const gap = wedgeGap(span);
        const a0 = wedge.x0 - Math.PI / 2 + gap;
        const a1 = wedge.x1 - Math.PI / 2 - gap;
        if (a1 <= a0) continue;

        const slice: HitSlice = {
          key: wedge.key,
          node: wedge.node,
          x0: wedge.x0,
          x1: wedge.x1,
          y0: r0,
          y1: r1,
          a0,
          a1,
          depth: wedge.depth,
          branch: wedge.branch,
        };
        drawn.push(slice);

        const style = getStyle(wedge);
        if (style.neutral) {
          neutralSlices.push({ slice, style });
        } else if (canUseConic) {
          const level = Math.max(0, wedge.depth - 1);
          let list = gradientByLevel.get(level);
          if (!list) {
            list = [];
            gradientByLevel.set(level, list);
          }
          list.push(slice);
        } else {
          let list = solidByColor.get(style.fillRgb);
          if (!list) {
            list = [];
            solidByColor.set(style.fillRgb, list);
          }
          list.push(slice);
        }

        if (style.reclaimableDirect && hatchRef.current) {
          hatchSlices.push(slice);
        }

        const thickness = r1 - r0;
        if (wedge.depth <= 3 && span >= 0.12 && thickness >= 20) {
          labels.push({
            wedge,
            ink: style.ink,
            x0: wedge.x0,
            x1: wedge.x1,
            r0,
            r1,
          });
        }
      }

      targetCtx.globalAlpha = 1;
      for (const [level, list] of gradientByLevel) {
        const gradient = getRingFill(targetCtx, level, false);
        if (!gradient) continue;
        targetCtx.beginPath();
        for (const s of list) {
          addWedgeSubpath(targetCtx, cx, cy, s.y0, s.y1, s.a0, s.a1);
        }
        targetCtx.fillStyle = gradient;
        targetCtx.fill();
      }

      for (const [fillColor, list] of solidByColor) {
        targetCtx.beginPath();
        for (const s of list) {
          addWedgeSubpath(targetCtx, cx, cy, s.y0, s.y1, s.a0, s.a1);
        }
        targetCtx.fillStyle = fillColor;
        targetCtx.fill();
      }

      for (const { slice, style } of neutralSlices) {
        targetCtx.globalAlpha = style.settledAlpha;
        targetCtx.beginPath();
        addWedgeSubpath(
          targetCtx,
          cx,
          cy,
          slice.y0,
          slice.y1,
          slice.a0,
          slice.a1,
        );
        targetCtx.fillStyle = style.fillRgb;
        targetCtx.fill();
      }

      if (hatchSlices.length > 0 && hatchRef.current) {
        targetCtx.globalAlpha = 1;
        targetCtx.beginPath();
        for (const s of hatchSlices) {
          addWedgeSubpath(targetCtx, cx, cy, s.y0, s.y1, s.a0, s.a1);
        }
        targetCtx.fillStyle = hatchRef.current;
        targetCtx.fill();
      }

      strokeSeparators(targetCtx, drawn, cx, cy, surfaceColor);

      drawCenterDisc(targetCtx);
      layoutAndDrawLabels(targetCtx, labels, recordLabels);
      return drawn;
    };

    const drawHighlightSlice = (
      targetCtx: CanvasRenderingContext2D,
      slice: HitSlice,
      labelByKey: Map<string, RenderedLabel> | null,
    ) => {
      const style = getStyle(slice);
      targetCtx.beginPath();
      addWedgeSubpath(
        targetCtx,
        cx,
        cy,
        slice.y0,
        slice.y1,
        slice.a0,
        slice.a1,
      );
      if (!style.neutral && canUseConic) {
        targetCtx.globalAlpha = 1;
        targetCtx.fillStyle = "rgba(255,255,255,0.14)";
        targetCtx.fill();
      } else {
        targetCtx.globalAlpha = style.settledAlpha;
        targetCtx.fillStyle = style.brightRgb;
        targetCtx.fill();
        if (style.reclaimableDirect && hatchRef.current) {
          targetCtx.fillStyle = hatchRef.current;
          targetCtx.fill();
        }
      }
      strokeSeparators(
        targetCtx,
        [slice],
        cx,
        cy,
        surfaceColor,
        HOVER_SEPARATOR,
      );

      const label = labelByKey?.get(slice.key);
      if (label) {
        targetCtx.direction = "ltr";
        targetCtx.textAlign = "center";
        targetCtx.textBaseline = "middle";
        targetCtx.font = LABEL_FONT;
        drawRenderedLabel(
          targetCtx,
          label.lines,
          label.x,
          label.y,
          label.angle,
          label.ink,
          1,
        );
      }
    };

    // Fast path when settled: reuse the baked resting chart bitmap and paint
    // only the highlighted wedge(s) on hover or selection.
    const canCacheBase =
      animator.isSettled &&
      typeof document !== "undefined" &&
      typeof ctx.drawImage === "function" &&
      pixelWidth > 0 &&
      pixelHeight > 0;

    if (canCacheBase) {
      let cache = baseCacheRef.current;
      const valid =
        cache !== null &&
        cache.layout === layout &&
        cache.lens === lens &&
        cache.theme === theme &&
        cache.metric === metric &&
        cache.locale === locale &&
        cache.centerCaption === centerCaption &&
        cache.reclaimable === reclaimable &&
        cache.dominantTypes === dominantTypes &&
        cache.pixelWidth === pixelWidth &&
        cache.pixelHeight === pixelHeight;

      if (!valid) {
        const offscreen = cache?.canvas ?? document.createElement("canvas");
        if (
          offscreen.width !== pixelWidth ||
          offscreen.height !== pixelHeight
        ) {
          offscreen.width = pixelWidth;
          offscreen.height = pixelHeight;
        }
        const offCtx = offscreen.getContext("2d");
        if (offCtx) {
          const labelByKey = new Map<string, RenderedLabel>();
          const slices = drawSettledScene(offCtx, labelByKey);
          const sliceByKey = new Map<string, HitSlice>();
          for (const s of slices) sliceByKey.set(s.key, s);
          cache = {
            canvas: offscreen,
            layout,
            lens,
            theme,
            metric,
            locale,
            centerCaption,
            reclaimable,
            dominantTypes,
            pixelWidth,
            pixelHeight,
            slices,
            sliceByKey,
            labelByKey,
          };
          baseCacheRef.current = cache;
        }
      }

      if (cache) {
        nodesRef.current = cache.slices;
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
        ctx.clearRect(0, 0, size.width, size.height);
        ctx.drawImage(cache.canvas, 0, 0, size.width, size.height);

        if (
          hoverKey !== null &&
          activeExternalId === null &&
          selectedIds.size === 0
        ) {
          const slice = cache.sliceByKey.get(hoverKey);
          if (slice) drawHighlightSlice(ctx, slice, cache.labelByKey);
        } else if (
          hoverKey !== null ||
          activeExternalId !== null ||
          selectedIds.size > 0
        ) {
          for (const slice of cache.slices) {
            const matchesExternal =
              activeExternalId !== null &&
              hasAncestorId(slice.node, activeExternalId);
            const isSelected =
              selectedIds.size > 0 &&
              hasSelectedAncestor(slice.node, selectedIds);
            if (hoverKey === slice.key || matchesExternal || isSelected) {
              drawHighlightSlice(ctx, slice, cache.labelByKey);
            }
          }
        }
        ctx.globalAlpha = 1;
        return;
      }
    }

    // Animated path (or jsdom without drawImage): batch standing rings and use
    // midpoint fills for narrow arriving slivers to avoid per-sliver conic
    // gradient rasterization during 120 Hz reveal frames.
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, size.width, size.height);
    if (lens === "reclaimable" && !hatchRef.current) {
      hatchRef.current = createHatchPattern(ctx);
    }

    const drawn: HitSlice[] = [];
    const labels: LabelTarget[] = [];
    const standingByLevel = new Map<number, HitSlice[]>();
    const standingSolid = new Map<string, HitSlice[]>();
    const standingHatch: HitSlice[] = [];
    const arrivingWedges: {
      wedge: SunburstAnimatedWedge;
      slice: HitSlice;
      style: WedgeStyle;
      span: number;
      isHovered: boolean;
    }[] = [];
    const batchedStrokes: HitSlice[] = [];
    const hoveredSlices: HitSlice[] = [];
    const fadingCount = animator.fadingCount;
    const hasFading = fadingCount > 0;

    const drawSingleWedge = (
      wedge: SunburstAnimatedWedge,
      slice: HitSlice,
      style: WedgeStyle,
      span: number,
      isHovered: boolean,
      batchStroke: boolean,
    ) => {
      const useConicForWedge =
        !style.neutral && canUseConic && span >= WIDE_GRADIENT_SPAN;
      ctx.beginPath();
      addWedgeSubpath(ctx, cx, cy, slice.y0, slice.y1, slice.a0, slice.a1);
      ctx.globalAlpha = wedge.alpha * style.settledAlpha;
      if (useConicForWedge) {
        const gradient = getRingFill(ctx, Math.max(0, wedge.depth - 1), true);
        ctx.fillStyle = gradient ?? style.midRgb;
        ctx.fill();
        if (isHovered) {
          ctx.fillStyle = "rgba(255,255,255,0.14)";
          ctx.fill();
        }
      } else {
        ctx.fillStyle = isHovered
          ? style.brightRgb
          : !style.neutral && canUseConic
            ? style.midRgb
            : style.fillRgb;
        ctx.fill();
      }
      if (style.reclaimableDirect && hatchRef.current) {
        ctx.fillStyle = hatchRef.current;
        ctx.fill();
      }
      if (isHovered) {
        hoveredSlices.push(slice);
      } else if (batchStroke || wedge.alpha >= 0.95) {
        batchedStrokes.push(slice);
      } else {
        const width = separatorWidth(slice);
        if (width > 0) {
          ctx.globalAlpha = wedge.alpha;
          ctx.lineWidth = width;
          ctx.strokeStyle = surfaceColor;
          ctx.stroke();
        }
      }
    };

    // animator.drawn is ordered [fading..., standing..., arriving...]. Preserve
    // that paint order while batching standing rings and separator strokes.
    for (let index = 0; index < animator.drawn.length; index += 1) {
      const wedge = animator.drawn[index]!;
      if (wedge.alpha <= 0.001 || wedge.grow <= 0) continue;
      const span = wedge.x1 - wedge.x0;
      if (span <= 0) continue;
      const outer = wedge.y0 + (wedge.y1 - wedge.y0) * sunburstEase(wedge.grow);
      if (outer - wedge.y0 < 1) continue;
      const r0 = Math.max(innerRadius + 2, wedge.y0 + 1);
      const r1 = Math.max(r0 + 1, outer - 1);
      if (r1 - r0 < 1) continue;
      const gap = wedgeGap(span);
      const a0 = wedge.x0 - Math.PI / 2 + gap;
      const a1 = wedge.x1 - Math.PI / 2 - gap;
      if (a1 <= a0) continue;

      const slice: HitSlice = {
        key: wedge.key,
        node: wedge.node,
        x0: wedge.x0,
        x1: wedge.x1,
        y0: r0,
        y1: r1,
        a0,
        a1,
        depth: wedge.depth,
        branch: wedge.branch,
      };
      if (wedge.alpha >= 0.3) drawn.push(slice);

      const style = getStyle(wedge);
      const matchesExternal =
        activeExternalId !== null &&
        hasAncestorId(wedge.node, activeExternalId);
      const isSelected =
        selectedIds.size > 0 && hasSelectedAncestor(wedge.node, selectedIds);
      const isHovered = hoverKey === wedge.key || matchesExternal || isSelected;
      const isFading = index < fadingCount;
      const isStanding = !isFading && wedge.alpha >= 0.999 && wedge.grow >= 1;

      if (isFading) {
        drawSingleWedge(wedge, slice, style, span, isHovered, false);
      } else if (isStanding && !style.neutral && !isHovered) {
        if (canUseConic) {
          const level = Math.max(0, wedge.depth - 1);
          let list = standingByLevel.get(level);
          if (!list) {
            list = [];
            standingByLevel.set(level, list);
          }
          list.push(slice);
        } else {
          let list = standingSolid.get(style.fillRgb);
          if (!list) {
            list = [];
            standingSolid.set(style.fillRgb, list);
          }
          list.push(slice);
        }
        if (style.reclaimableDirect && hatchRef.current) {
          standingHatch.push(slice);
        }
        batchedStrokes.push(slice);
      } else {
        arrivingWedges.push({ wedge, slice, style, span, isHovered });
      }

      const thickness = r1 - r0;
      if (
        wedge.depth <= 3 &&
        wedge.alpha > 0.5 &&
        span >= 0.12 &&
        thickness >= 20
      ) {
        labels.push({
          wedge,
          ink: style.ink,
          x0: wedge.x0,
          x1: wedge.x1,
          r0,
          r1,
        });
      }
    }

    ctx.globalAlpha = 1;
    for (const [level, list] of standingByLevel) {
      const gradient = getRingFill(ctx, level, true);
      if (!gradient) continue;
      ctx.beginPath();
      for (const s of list)
        addWedgeSubpath(ctx, cx, cy, s.y0, s.y1, s.a0, s.a1);
      ctx.fillStyle = gradient;
      ctx.fill();
    }
    for (const [fillColor, list] of standingSolid) {
      ctx.beginPath();
      for (const s of list)
        addWedgeSubpath(ctx, cx, cy, s.y0, s.y1, s.a0, s.a1);
      ctx.fillStyle = fillColor;
      ctx.fill();
    }
    if (standingHatch.length > 0 && hatchRef.current) {
      ctx.beginPath();
      for (const s of standingHatch) {
        addWedgeSubpath(ctx, cx, cy, s.y0, s.y1, s.a0, s.a1);
      }
      ctx.fillStyle = hatchRef.current;
      ctx.fill();
    }
    for (const item of arrivingWedges) {
      drawSingleWedge(
        item.wedge,
        item.slice,
        item.style,
        item.span,
        item.isHovered,
        !hasFading,
      );
    }
    strokeSeparators(ctx, batchedStrokes, cx, cy, surfaceColor);
    strokeSeparators(ctx, hoveredSlices, cx, cy, surfaceColor, HOVER_SEPARATOR);

    nodesRef.current = drawn;
    drawCenterDisc(ctx);
    layoutAndDrawLabels(ctx, labels);
  }, [
    centerCaption,
    dominantTypes,
    focus,
    layout,
    lens,
    locale,
    metric,
    nowSec,
    palette,
    reclaimable,
    selectedIds,
    size,
    styleMap,
    t,
    theme,
    topLevel,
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

  const hitAtPoint = (x: number, y: number): HitResult | null => {
    const hit = sliceAt(
      nodesRef.current,
      x,
      y,
      size.width / 2,
      size.height / 2,
    );
    return hit ? { key: hit.key, node: hit.node } : null;
  };

  const hitTest = (event: {
    clientX: number;
    clientY: number;
  }): HitResult | null => {
    const canvas = canvasRef.current;
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    return hitAtPoint(event.clientX - rect.left, event.clientY - rect.top);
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
              tooltipDataRef.current = null;
              setTooltipVisible(false);
            }
            return;
          }
          const canvas = canvasRef.current;
          if (!canvas) return;
          const rect = canvas.getBoundingClientRect();
          const hit = hitAtPoint(
            event.clientX - rect.left,
            event.clientY - rect.top,
          );
          setHoverKey(hit?.key ?? null);
          if (hit) {
            const x = Math.max(
              8,
              Math.min(event.clientX - rect.left + 14, rect.width - 215),
            );
            const y = Math.max(
              8,
              Math.min(event.clientY - rect.top + 14, rect.height - 76),
            );
            tooltipPointRef.current = { x, y };
            if (tooltipKeyRef.current !== hit.key) {
              const wasVisible = tooltipKeyRef.current !== null;
              tooltipKeyRef.current = hit.key;
              const bytes =
                metric === "logical"
                  ? hit.node.data.size
                  : hit.node.data.allocated;
              const focusTotal =
                metric === "logical" ? focus.size : focus.allocated;
              tooltipDataRef.current = {
                name: hit.node.data.is_other
                  ? t("chart.otherShort", {
                      count: hit.node.data.other_count,
                    })
                  : shortName(hit.node.data.name) || hit.node.data.name,
                bytes: formatBytes(bytes, locale),
                share: formatPercent(percentOf(bytes, focusTotal), locale),
              };
              if (!wasVisible) setTooltipVisible(true);
              else syncTooltipDom();
            } else if (tooltipRef.current) {
              tooltipRef.current.style.left = `${x}px`;
              tooltipRef.current.style.top = `${y}px`;
            }
          } else if (tooltipKeyRef.current !== null) {
            tooltipKeyRef.current = null;
            tooltipDataRef.current = null;
            setTooltipVisible(false);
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
            tooltipDataRef.current = null;
            setTooltipVisible(false);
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
      {tooltipVisible ? (
        <div
          ref={tooltipRef}
          className="chart-tooltip"
          role="presentation"
          aria-hidden="true"
        >
          <strong ref={tooltipNameRef} dir="auto" />
          <span ref={tooltipBytesRef} />
          <small ref={tooltipShareRef} />
        </div>
      ) : null}
    </div>
  );
});

export default SunburstCanvas;

function drawRenderedLabel(
  ctx: CanvasRenderingContext2D,
  lines: readonly string[],
  x: number,
  y: number,
  angle: number,
  ink: string,
  alpha: number,
): void {
  ctx.save();
  ctx.translate(x, y);
  if (angle !== 0) ctx.rotate(angle);
  ctx.globalAlpha = alpha;
  ctx.fillStyle = ink;
  const top = -((lines.length - 1) * LABEL_LINE_HEIGHT) / 2;
  for (let index = 0; index < lines.length; index += 1) {
    ctx.fillText(lines[index]!, 0, top + index * LABEL_LINE_HEIGHT);
  }
  ctx.restore();
}

const WIDTH_CACHE_LIMIT = 4000;
const widthCache = new Map<string, number>();

function measureWidth(ctx: CanvasRenderingContext2D, text: string): number {
  const key = `${ctx.font}\0${text}`;
  const cached = widthCache.get(key);
  if (cached !== undefined) return cached;
  const width = ctx.measureText(text).width;
  if (widthCache.size >= WIDTH_CACHE_LIMIT) widthCache.clear();
  widthCache.set(key, width);
  return width;
}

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
  if (measureWidth(ctx, text) <= maxWidth) {
    result = text;
  } else {
    let low = 0;
    let high = text.length;
    while (low < high) {
      const mid = Math.ceil((low + high) / 2);
      if (measureWidth(ctx, `${text.slice(0, mid)}…`) <= maxWidth) low = mid;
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
