import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createSmoothScroll,
  isDiscreteWheelEvent,
  isWebKitEngine,
} from "./smoothScroll";

function makeScroller(options: {
  scrollHeight?: number;
  clientHeight?: number;
  scrollWidth?: number;
  clientWidth?: number;
  overflowY?: string;
  overflowX?: string;
  overscrollBehaviorY?: string;
  quantize?: boolean;
}) {
  const el = document.createElement("div");
  el.style.overflowY = options.overflowY ?? "auto";
  if (options.overflowX) el.style.overflowX = options.overflowX;
  if (options.overscrollBehaviorY) {
    el.style.overscrollBehaviorY = options.overscrollBehaviorY;
  }

  let top = 0;
  let left = 0;
  Object.defineProperties(el, {
    scrollHeight: {
      configurable: true,
      get: () => options.scrollHeight ?? 1000,
    },
    clientHeight: {
      configurable: true,
      get: () => options.clientHeight ?? 200,
    },
    scrollWidth: {
      configurable: true,
      get: () => options.scrollWidth ?? 200,
    },
    clientWidth: {
      configurable: true,
      get: () => options.clientWidth ?? 200,
    },
    scrollTop: {
      configurable: true,
      get: () => top,
      set: (value: number) => {
        const clamped = Math.min(
          Math.max(0, value),
          Math.max(
            0,
            (options.scrollHeight ?? 1000) - (options.clientHeight ?? 200),
          ),
        );
        top = options.quantize ? Math.round(clamped) : clamped;
      },
    },
    scrollLeft: {
      configurable: true,
      get: () => left,
      set: (value: number) => {
        const clamped = Math.min(
          Math.max(0, value),
          Math.max(
            0,
            (options.scrollWidth ?? 200) - (options.clientWidth ?? 200),
          ),
        );
        left = options.quantize ? Math.round(clamped) : clamped;
      },
    },
  });
  return el;
}

function dispatchWheel(
  target: Element,
  init: WheelEventInit & { wheelDeltaY?: number; wheelDeltaX?: number },
): WheelEvent {
  const event = new WheelEvent("wheel", {
    bubbles: true,
    cancelable: true,
    ...init,
  });
  if (init.wheelDeltaY !== undefined) {
    Object.defineProperty(event, "wheelDeltaY", { value: init.wheelDeltaY });
  }
  if (init.wheelDeltaX !== undefined) {
    Object.defineProperty(event, "wheelDeltaX", { value: init.wheelDeltaX });
  }
  target.dispatchEvent(event);
  return event;
}

describe("smoothScroll", () => {
  let now = 0;
  let nextFrameId = 1;
  let frames = new Map<number, FrameRequestCallback>();
  let reducedMotion = false;
  let cleanup: (() => void) | null = null;

  const stepFrames = (count: number, dtMs = 16.67) => {
    for (let i = 0; i < count; i += 1) {
      now += dtMs;
      const queued = Array.from(frames.entries());
      frames.clear();
      for (const [, cb] of queued) cb(now);
    }
  };

  beforeEach(() => {
    now = 1000;
    nextFrameId = 1;
    frames = new Map();
    reducedMotion = false;
    delete window.__dustbunnyWheelDevice;

    vi.spyOn(performance, "now").mockImplementation(() => now);
    vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb) => {
      const id = nextFrameId++;
      frames.set(id, cb);
      return id;
    });
    vi.spyOn(window, "cancelAnimationFrame").mockImplementation((id) => {
      frames.delete(id);
    });
    Object.defineProperty(window, "matchMedia", {
      configurable: true,
      value: (query: string) => ({
        matches:
          query === "(prefers-reduced-motion: reduce)" ? reducedMotion : false,
        media: query,
        addEventListener: () => {},
        removeEventListener: () => {},
      }),
    });
  });

  afterEach(() => {
    cleanup?.();
    cleanup = null;
    document.body.innerHTML = "";
    delete window.__dustbunnyWheelDevice;
    vi.restoreAllMocks();
  });

  it("matches WebKit engines only", () => {
    expect(
      isWebKitEngine(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)",
      ),
    ).toBe(true);
    expect(
      isWebKitEngine(
        "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko)",
      ),
    ).toBe(true);
    expect(
      isWebKitEngine(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 Edg/130.0.0.0",
      ),
    ).toBe(false);
    expect(
      isWebKitEngine(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:130.0) Gecko/20100101 Firefox/130.0",
      ),
    ).toBe(false);
  });

  it("classifies discrete vs precise wheel events using native hint first, then metrics", () => {
    const smallPixel = new WheelEvent("wheel", { deltaY: 4, deltaMode: 0 });
    expect(isDiscreteWheelEvent(smallPixel, "discrete")).toBe(true);
    expect(isDiscreteWheelEvent(smallPixel, "precise")).toBe(false);

    const lineWheel = new WheelEvent("wheel", { deltaY: 3, deltaMode: 1 });
    expect(isDiscreteWheelEvent(lineWheel, undefined)).toBe(true);

    const fractionalTrackpad = new WheelEvent("wheel", {
      deltaY: 4.5,
      deltaMode: 0,
    });
    expect(isDiscreteWheelEvent(fractionalTrackpad, undefined)).toBe(false);

    const diagonalTrackpad = new WheelEvent("wheel", {
      deltaX: 2,
      deltaY: 40,
      deltaMode: 0,
    });
    expect(isDiscreteWheelEvent(diagonalTrackpad, undefined)).toBe(false);

    const discrete120 = new WheelEvent("wheel", { deltaY: 100, deltaMode: 0 });
    Object.defineProperty(discrete120, "wheelDeltaY", { value: -120 });
    expect(isDiscreteWheelEvent(discrete120, undefined)).toBe(true);

    const trackpadLegacy = new WheelEvent("wheel", {
      deltaY: 10,
      deltaMode: 0,
    });
    Object.defineProperty(trackpadLegacy, "wheelDeltaY", { value: -30 });
    expect(isDiscreteWheelEvent(trackpadLegacy, undefined)).toBe(false);
  });

  it("animates discrete wheel ticks smoothly across frames to the exact target", () => {
    const scroller = makeScroller({ scrollHeight: 1200, clientHeight: 200 });
    document.body.appendChild(scroller);
    window.__dustbunnyWheelDevice = "discrete";
    cleanup = createSmoothScroll();

    const event = dispatchWheel(scroller, { deltaY: 120, deltaMode: 0 });
    expect(event.defaultPrevented).toBe(true);
    expect(scroller.scrollTop).toBe(0);

    stepFrames(1);
    expect(scroller.scrollTop).toBeGreaterThan(15);
    expect(scroller.scrollTop).toBeLessThan(45);

    stepFrames(4);
    expect(scroller.scrollTop).toBeGreaterThan(70);
    expect(scroller.scrollTop).toBeLessThan(120);

    stepFrames(30);
    expect(scroller.scrollTop).toBeCloseTo(120, 1);
    expect(frames.size).toBe(0);
  });

  it("accumulates consecutive ticks and reverses cleanly from current position", () => {
    const scroller = makeScroller({ scrollHeight: 1200, clientHeight: 200 });
    document.body.appendChild(scroller);
    window.__dustbunnyWheelDevice = "discrete";
    cleanup = createSmoothScroll();

    dispatchWheel(scroller, { deltaY: 100, deltaMode: 0 });
    stepFrames(2);
    dispatchWheel(scroller, { deltaY: 100, deltaMode: 0 });
    stepFrames(35);
    expect(scroller.scrollTop).toBeCloseTo(200, 1);

    dispatchWheel(scroller, { deltaY: 200, deltaMode: 0 });
    stepFrames(1);
    const midPosition = scroller.scrollTop;
    expect(midPosition).toBeGreaterThan(200);
    expect(midPosition).toBeLessThan(300);

    // Reversing mid-glide starts from the current visual position instead of
    // burning through the unreached downward target first.
    dispatchWheel(scroller, { deltaY: -80, deltaMode: 0 });
    stepFrames(35);
    expect(scroller.scrollTop).toBeCloseTo(midPosition - 80, 1);
  });

  it("settles cleanly even when scrollTop quantizes to integer pixels", () => {
    const scroller = makeScroller({
      scrollHeight: 1200,
      clientHeight: 200,
      quantize: true,
    });
    document.body.appendChild(scroller);
    window.__dustbunnyWheelDevice = "discrete";
    cleanup = createSmoothScroll();

    dispatchWheel(scroller, { deltaY: 100, deltaMode: 0 });
    stepFrames(40);
    expect(scroller.scrollTop).toBe(100);
    expect(frames.size).toBe(0);
  });

  it("leaves precise trackpad wheel events untouched and cancels active glide", () => {
    const scroller = makeScroller({ scrollHeight: 1200, clientHeight: 200 });
    document.body.appendChild(scroller);
    window.__dustbunnyWheelDevice = "discrete";
    cleanup = createSmoothScroll();

    dispatchWheel(scroller, { deltaY: 200, deltaMode: 0 });
    stepFrames(1);
    const pos = scroller.scrollTop;

    window.__dustbunnyWheelDevice = "precise";
    const trackpadEvent = dispatchWheel(scroller, { deltaY: 10, deltaMode: 0 });
    expect(trackpadEvent.defaultPrevented).toBe(false);
    expect(frames.size).toBe(0);

    stepFrames(10);
    expect(scroller.scrollTop).toBe(pos);
  });

  it("respects overscroll-behavior: contain on nested scrollers", () => {
    const outer = makeScroller({ scrollHeight: 1200, clientHeight: 400 });
    const inner = makeScroller({
      scrollHeight: 400,
      clientHeight: 200,
      overscrollBehaviorY: "contain",
    });
    inner.scrollTop = 200;
    outer.appendChild(inner);
    document.body.appendChild(outer);
    window.__dustbunnyWheelDevice = "discrete";
    cleanup = createSmoothScroll();

    const event = dispatchWheel(inner, { deltaY: 80, deltaMode: 0 });
    expect(event.defaultPrevented).toBe(false);
    stepFrames(10);
    expect(outer.scrollTop).toBe(0);
  });

  it("stops gliding on pointerdown, scroll keys, reduced motion, and external jumps", () => {
    const scroller = makeScroller({ scrollHeight: 1200, clientHeight: 200 });
    document.body.appendChild(scroller);
    window.__dustbunnyWheelDevice = "discrete";
    cleanup = createSmoothScroll();

    dispatchWheel(scroller, { deltaY: 200, deltaMode: 0 });
    stepFrames(1);
    const afterPointer = scroller.scrollTop;
    window.dispatchEvent(new Event("pointerdown"));
    expect(frames.size).toBe(0);
    stepFrames(5);
    expect(scroller.scrollTop).toBe(afterPointer);

    dispatchWheel(scroller, { deltaY: 200, deltaMode: 0 });
    stepFrames(1);
    const afterKey = scroller.scrollTop;
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "PageDown" }));
    expect(frames.size).toBe(0);
    stepFrames(5);
    expect(scroller.scrollTop).toBe(afterKey);

    dispatchWheel(scroller, { deltaY: 200, deltaMode: 0 });
    stepFrames(1);
    scroller.scrollTop = 0;
    stepFrames(1);
    expect(scroller.scrollTop).toBe(0);
    expect(frames.size).toBe(0);

    reducedMotion = true;
    const reducedEvent = dispatchWheel(scroller, { deltaY: 100, deltaMode: 0 });
    expect(reducedEvent.defaultPrevented).toBe(false);
  });

  it("handles horizontal scroll via deltaX or Shift+wheel and ignores zoom gestures", () => {
    const scroller = makeScroller({
      scrollHeight: 200,
      clientHeight: 200,
      scrollWidth: 1000,
      clientWidth: 200,
      overflowY: "hidden",
      overflowX: "auto",
    });
    document.body.appendChild(scroller);
    window.__dustbunnyWheelDevice = "discrete";
    cleanup = createSmoothScroll();

    const zoomEvent = dispatchWheel(scroller, {
      deltaY: 100,
      ctrlKey: true,
      deltaMode: 0,
    });
    expect(zoomEvent.defaultPrevented).toBe(false);

    const shiftEvent = dispatchWheel(scroller, {
      deltaY: 120,
      shiftKey: true,
      deltaMode: 0,
    });
    expect(shiftEvent.defaultPrevented).toBe(true);
    stepFrames(35);
    expect(scroller.scrollLeft).toBeCloseTo(120, 1);
  });
});
