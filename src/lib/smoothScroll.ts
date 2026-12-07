/**
 * WebKit applies discrete mouse wheel ticks in one jump instead of animating
 * them across frames the way Chromium does. This module interpolates discrete
 * wheel deltas smoothly with frame-rate-independent exponential decay while
 * leaving precise trackpad, Magic Mouse, and smooth-scroll-daemon events on
 * WebKit's native scroll path.
 */

declare global {
  interface Window {
    __dustbunnyWheelDevice?: "discrete" | "precise";
  }
}

type Axis = "x" | "y";

interface AxisState {
  current: number;
  target: number;
  lastWritten: number;
}

export interface SmoothScrollOptions {
  /** Override engine detection (used by unit tests). */
  force?: boolean;
  /** Time constant in milliseconds for exponential approach. */
  tauMs?: number;
}

const DEFAULT_TAU_MS = 62;
const LINE_PX = 32;
const PAGE_RATIO = 0.875;
const STOP_EPSILON = 0.35;
const EXTERNAL_DRIFT_EPSILON = 1.5;
const MIN_DT_MS = 4;
const MAX_DT_MS = 50;

const CANCEL_KEYS = new Set([
  "ArrowUp",
  "ArrowDown",
  "ArrowLeft",
  "ArrowRight",
  "PageUp",
  "PageDown",
  "Home",
  "End",
  " ",
]);

let installed = false;

export function isWebKitEngine(
  userAgent = typeof navigator === "undefined" ? "" : navigator.userAgent,
): boolean {
  return (
    /AppleWebKit/i.test(userAgent) &&
    !/Chrome|Chromium|Edg|Firefox/i.test(userAgent)
  );
}

function prefersReducedMotion(): boolean {
  if (typeof window === "undefined" || !window.matchMedia) return false;
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/**
 * Distinguishes discrete notched mouse wheel ticks from continuous trackpad or
 * Magic Mouse input. When macOS's native scroll observer has classified the
 * active device (`__dustbunnyWheelDevice`), that ground truth wins; otherwise
 * we fall back to wheel event metrics.
 */
export function isDiscreteWheelEvent(
  event: WheelEvent,
  deviceHint: "discrete" | "precise" | undefined = typeof window === "undefined"
    ? undefined
    : window.__dustbunnyWheelDevice,
): boolean {
  if (deviceHint === "discrete") return true;
  if (deviceHint === "precise") return false;

  if (event.deltaMode !== 0) return true;

  const { deltaX, deltaY } = event;
  if (Math.abs(deltaX) > 0 && Math.abs(deltaY) > 0) return false;
  if (!Number.isInteger(deltaX) || !Number.isInteger(deltaY)) return false;

  const legacy = event as WheelEvent & {
    wheelDeltaX?: number;
    wheelDeltaY?: number;
  };
  const wheelDelta =
    Math.abs(deltaY) >= Math.abs(deltaX)
      ? legacy.wheelDeltaY
      : legacy.wheelDeltaX;
  if (typeof wheelDelta === "number") {
    return wheelDelta !== 0 && Math.abs(wheelDelta) % 120 === 0;
  }

  return Math.max(Math.abs(deltaX), Math.abs(deltaY)) >= 40;
}

function getScrollPosition(el: Element, axis: Axis): number {
  return axis === "y" ? el.scrollTop : el.scrollLeft;
}

function setScrollPosition(el: Element, axis: Axis, value: number): void {
  if (axis === "y") el.scrollTop = value;
  else el.scrollLeft = value;
}

function getMaxScroll(el: Element, axis: Axis): number {
  return axis === "y"
    ? Math.max(0, el.scrollHeight - el.clientHeight)
    : Math.max(0, el.scrollWidth - el.clientWidth);
}

function getClientExtent(el: Element, axis: Axis): number {
  return axis === "y" ? el.clientHeight : el.clientWidth;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max);
}

function isScrollableOverflow(overflow: string): boolean {
  return overflow === "auto" || overflow === "scroll" || overflow === "overlay";
}

function blocksChaining(overscrollBehavior: string): boolean {
  return overscrollBehavior === "contain" || overscrollBehavior === "none";
}

function normalizeDelta(
  raw: number,
  deltaMode: number,
  scroller: Element,
  axis: Axis,
): number {
  if (raw === 0) return 0;
  if (deltaMode === 1) return raw * LINE_PX;
  if (deltaMode === 2) {
    return (
      raw * Math.max(LINE_PX, getClientExtent(scroller, axis) * PAGE_RATIO)
    );
  }
  return raw;
}

function findScrollTarget(
  start: Element | null,
  axis: Axis,
  direction: number,
  states: Map<Element, AxisState>,
): Element | null {
  let el: Element | null = start;
  while (el) {
    const style = getComputedStyle(el);
    const overflow = axis === "y" ? style.overflowY : style.overflowX;
    if (isScrollableOverflow(overflow)) {
      const max = getMaxScroll(el, axis);
      if (max > 0.5) {
        const actual = getScrollPosition(el, axis);
        const active = states.get(el);
        const pos = active ? clamp(active.target, 0, max) : actual;
        const canMove = direction > 0 ? pos < max - 0.5 : pos > 0.5;
        const glidingToEdge =
          Boolean(active) &&
          (direction > 0 ? actual < max - 0.5 : actual > 0.5);
        if (canMove || glidingToEdge) return el;
      }
      const overscroll =
        (axis === "y"
          ? style.overscrollBehaviorY
          : style.overscrollBehaviorX) || style.overscrollBehavior;
      if (blocksChaining(overscroll)) return null;
    }
    if (el === document.body || el === document.documentElement) break;
    el = el.parentElement;
  }
  return null;
}

export function createSmoothScroll(
  options: SmoothScrollOptions = {},
): () => void {
  const tauMs = options.tauMs ?? DEFAULT_TAU_MS;
  const states: Record<Axis, Map<Element, AxisState>> = {
    x: new Map(),
    y: new Map(),
  };

  let rafId = 0;
  let lastTime = 0;

  const stopLoop = () => {
    if (rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }
    lastTime = 0;
  };

  const cancelAll = () => {
    states.x.clear();
    states.y.clear();
    stopLoop();
  };

  const stepAxis = (axis: Axis, alpha: number) => {
    const map = states[axis];
    for (const [el, state] of map) {
      if (!el.isConnected) {
        map.delete(el);
        continue;
      }
      const actual = getScrollPosition(el, axis);
      if (Math.abs(actual - state.lastWritten) > EXTERNAL_DRIFT_EPSILON) {
        map.delete(el);
        continue;
      }
      const max = getMaxScroll(el, axis);
      state.target = clamp(state.target, 0, max);
      const remaining = state.target - state.current;
      if (Math.abs(remaining) <= STOP_EPSILON) {
        setScrollPosition(el, axis, state.target);
        map.delete(el);
        continue;
      }
      state.current += remaining * alpha;
      setScrollPosition(el, axis, state.current);
      state.lastWritten = getScrollPosition(el, axis);
    }
  };

  const tick = (now: number) => {
    rafId = 0;
    const rawDt = lastTime ? now - lastTime : 16.67;
    lastTime = now;
    const dt = clamp(rawDt, MIN_DT_MS, MAX_DT_MS);
    const alpha = 1 - Math.exp(-dt / tauMs);

    stepAxis("y", alpha);
    stepAxis("x", alpha);

    if (states.x.size > 0 || states.y.size > 0) {
      rafId = requestAnimationFrame(tick);
    } else {
      lastTime = 0;
    }
  };

  const ensureLoop = () => {
    if (!rafId) {
      lastTime = performance.now();
      rafId = requestAnimationFrame(tick);
    }
  };

  const enqueue = (el: Element, axis: Axis, deltaPx: number) => {
    const map = states[axis];
    const max = getMaxScroll(el, axis);
    const actual = getScrollPosition(el, axis);
    let state = map.get(el);

    if (
      !state ||
      Math.abs(actual - state.lastWritten) > EXTERNAL_DRIFT_EPSILON
    ) {
      state = {
        current: actual,
        target: clamp(actual + deltaPx, 0, max),
        lastWritten: actual,
      };
      map.set(el, state);
    } else {
      const pending = state.target - state.current;
      const base =
        pending !== 0 && Math.sign(deltaPx) !== Math.sign(pending)
          ? state.current
          : state.target;
      state.target = clamp(base + deltaPx, 0, max);
    }

    ensureLoop();
  };

  const onWheel = (event: WheelEvent) => {
    if (event.defaultPrevented || event.ctrlKey || event.metaKey) return;
    if (prefersReducedMotion()) {
      cancelAll();
      return;
    }
    if (!isDiscreteWheelEvent(event)) {
      if (states.x.size > 0 || states.y.size > 0) cancelAll();
      return;
    }

    const start =
      event.target instanceof Element
        ? event.target
        : event.target instanceof Node
          ? event.target.parentElement
          : null;
    if (!start) return;

    let rawX = event.deltaX;
    let rawY = event.deltaY;
    if (event.shiftKey && rawX === 0 && rawY !== 0) {
      rawX = rawY;
      rawY = 0;
    }

    let handled = false;
    if (rawY !== 0) {
      const targetY = findScrollTarget(start, "y", rawY, states.y);
      if (targetY) {
        const deltaPx = normalizeDelta(rawY, event.deltaMode, targetY, "y");
        if (deltaPx !== 0) {
          enqueue(targetY, "y", deltaPx);
          handled = true;
        }
      }
    }

    if (rawX !== 0) {
      const targetX = findScrollTarget(start, "x", rawX, states.x);
      if (targetX) {
        const deltaPx = normalizeDelta(rawX, event.deltaMode, targetX, "x");
        if (deltaPx !== 0) {
          enqueue(targetX, "x", deltaPx);
          handled = true;
        }
      }
    }

    if (handled) event.preventDefault();
  };

  const onPointerDown = () => {
    if (states.x.size > 0 || states.y.size > 0) cancelAll();
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (
      CANCEL_KEYS.has(event.key) &&
      (states.x.size > 0 || states.y.size > 0)
    ) {
      cancelAll();
    }
  };

  window.addEventListener("wheel", onWheel, { passive: false });
  window.addEventListener("pointerdown", onPointerDown, {
    capture: true,
    passive: true,
  });
  window.addEventListener("keydown", onKeyDown, {
    capture: true,
    passive: true,
  });

  return () => {
    cancelAll();
    window.removeEventListener("wheel", onWheel);
    window.removeEventListener("pointerdown", onPointerDown, true);
    window.removeEventListener("keydown", onKeyDown, true);
  };
}

export default function installSmoothScroll(
  options: SmoothScrollOptions = {},
): void {
  if (installed) return;
  if (!options.force && !isWebKitEngine()) return;
  installed = true;
  createSmoothScroll(options);
}
