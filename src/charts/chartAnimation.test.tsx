import { act, fireEvent, render } from "@testing-library/react";
import * as TooltipPrimitive from "@radix-ui/react-tooltip";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import type { LayoutNode } from "@/lib/types";
import SunburstCanvas from "./SunburstCanvas";
import TreemapCanvas from "./TreemapCanvas";

function makeNode(
  id: number,
  name: string,
  allocated: number,
  children: LayoutNode[] = [],
): LayoutNode {
  return {
    id,
    name,
    kind: children.length > 0 ? "dir" : "file",
    size: allocated,
    allocated,
    mtime: 1_700_000_000,
    file_count: children.length > 0 ? children.length : 1,
    dir_count: children.length > 0 ? 1 : 0,
    flags: 0,
    is_dir: children.length > 0,
    is_other: false,
    other_count: 0,
    children,
  };
}

function makeFixture() {
  const leafA = makeNode(31, "alpha.bin", 300);
  const leafB = makeNode(32, "beta.bin", 200);
  const apps = makeNode(21, "Applications", 500, [leafA, leafB]);
  const users = makeNode(22, "Users", 400, [makeNode(33, "docs.bin", 400)]);
  const root = makeNode(1, "Root", 900, [apps, users]);
  return { root, apps };
}

function stubCanvasContext() {
  const gradient = { addColorStop: vi.fn() };
  const ctx = {
    setTransform: vi.fn(),
    clearRect: vi.fn(),
    save: vi.fn(),
    restore: vi.fn(),
    beginPath: vi.fn(),
    arc: vi.fn(),
    closePath: vi.fn(),
    fill: vi.fn(),
    stroke: vi.fn(),
    fillRect: vi.fn(),
    strokeRect: vi.fn(),
    rect: vi.fn(),
    clip: vi.fn(),
    translate: vi.fn(),
    rotate: vi.fn(),
    fillText: vi.fn(),
    measureText: vi.fn((text: string) => ({ width: text.length * 6 })),
    createConicGradient: vi.fn(() => gradient),
    createLinearGradient: vi.fn(() => gradient),
    createPattern: vi.fn(() => ({})),
    moveTo: vi.fn(),
    lineTo: vi.fn(),
    drawImage: vi.fn(),
    globalAlpha: 1,
    fillStyle: "",
    strokeStyle: "",
    lineWidth: 1,
    font: "",
    textAlign: "left",
    textBaseline: "alphabetic",
  };
  return vi
    .spyOn(HTMLCanvasElement.prototype, "getContext")
    .mockReturnValue(ctx as unknown as CanvasRenderingContext2D);
}

describe("chart drill animation across container resizes", () => {
  let resizeCallback: ResizeObserverCallback | null = null;
  let rafQueue: Map<number, FrameRequestCallback>;
  let nextRafId: number;
  let now: number;
  let getContextSpy: ReturnType<typeof stubCanvasContext>;

  function emitResize(width: number, height: number) {
    act(() => {
      resizeCallback?.(
        [
          {
            contentRect: { width, height } as DOMRectReadOnly,
          } as ResizeObserverEntry,
        ],
        {} as ResizeObserver,
      );
    });
  }

  function flushFrames(count: number, stepMs = 16): number {
    let executed = 0;
    for (let i = 0; i < count; i += 1) {
      const pending = Array.from(rafQueue.entries());
      if (pending.length === 0) break;
      rafQueue.clear();
      now += stepMs;
      act(() => {
        for (const [, cb] of pending) {
          cb(now);
        }
      });
      executed += 1;
    }
    return executed;
  }

  beforeEach(() => {
    resizeCallback = null;
    rafQueue = new Map();
    nextRafId = 1;
    now = 1_000;
    getContextSpy = stubCanvasContext();

    class FakeResizeObserver {
      constructor(cb: ResizeObserverCallback) {
        resizeCallback = cb;
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    }

    vi.stubGlobal("ResizeObserver", FakeResizeObserver);
    vi.spyOn(performance, "now").mockImplementation(() => now);
    vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb) => {
      const id = nextRafId++;
      rafQueue.set(id, cb);
      return id;
    });
    vi.spyOn(window, "cancelAnimationFrame").mockImplementation((id) => {
      rafQueue.delete(id);
    });
    vi.stubGlobal(
      "matchMedia",
      vi.fn((query: string) => ({
        matches: false,
        media: query,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
        addListener: vi.fn(),
        removeListener: vi.fn(),
        onchange: null,
        dispatchEvent: vi.fn(),
      })),
    );
  });

  afterEach(() => {
    getContextSpy.mockRestore();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("keeps SunburstCanvas animating when container resizes right after drilling between levels 1 and 2", () => {
    const { root, apps } = makeFixture();
    const onFocus = vi.fn();
    const wrap = (focus: LayoutNode, onUp?: () => void) => (
      <TooltipPrimitive.Provider>
        <SunburstCanvas
          focus={focus}
          metric="allocated"
          locale="en"
          theme="dark"
          onFocus={onFocus}
          onUp={onUp}
        />
      </TooltipPrimitive.Provider>
    );

    const { rerender } = render(wrap(root));
    emitResize(640, 524);
    flushFrames(240);
    expect(rafQueue.size).toBe(0);

    rerender(wrap(apps, vi.fn()));
    emitResize(640, 498);
    const drillInFrames = flushFrames(240);
    expect(drillInFrames).toBeGreaterThan(5);

    rerender(wrap(root));
    emitResize(640, 524);
    const drillBackFrames = flushFrames(240);
    expect(drillBackFrames).toBeGreaterThan(5);

    emitResize(600, 524);
    const idleResizeFrames = flushFrames(10);
    expect(idleResizeFrames).toBe(0);
  });

  it("blits the cached settled Sunburst bitmap on hover without rebuilding conic gradients", () => {
    const { root } = makeFixture();
    const { container } = render(
      <TooltipPrimitive.Provider>
        <SunburstCanvas
          focus={root}
          metric="allocated"
          locale="en"
          theme="dark"
          onFocus={vi.fn()}
        />
      </TooltipPrimitive.Provider>,
    );

    emitResize(640, 524);
    flushFrames(240);

    const canvas = container.querySelector("canvas")!;
    vi.spyOn(canvas, "getBoundingClientRect").mockReturnValue({
      left: 0,
      top: 0,
      right: 640,
      bottom: 524,
      width: 640,
      height: 524,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });

    const ctx = canvas.getContext("2d") as unknown as {
      createConicGradient: ReturnType<typeof vi.fn>;
      drawImage: ReturnType<typeof vi.fn>;
    };
    ctx.createConicGradient.mockClear();
    ctx.drawImage.mockClear();

    // Move across the right (Applications) and left (Users) slices.
    fireEvent.pointerMove(canvas, { clientX: 430, clientY: 262 });
    flushFrames(5);
    expect(container.querySelector(".chart-tooltip strong")?.textContent).toBe(
      "Applications",
    );

    fireEvent.pointerMove(canvas, { clientX: 210, clientY: 262 });
    flushFrames(5);
    expect(container.querySelector(".chart-tooltip strong")?.textContent).toBe(
      "Users",
    );

    expect(ctx.createConicGradient).not.toHaveBeenCalled();
    expect(ctx.drawImage).toHaveBeenCalledTimes(2);
  });

  it("never lets Sunburst separators cover the slices they divide", () => {
    const slivers = Array.from({ length: 400 }, (_, index) =>
      makeNode(100 + index, `sliver-${index}.bin`, 1),
    );
    const root = makeNode(1, "Root", 800, [
      makeNode(21, "Many", 400, slivers),
      makeNode(22, "Large", 400, [makeNode(33, "large.bin", 400)]),
    ]);
    const { container } = render(
      <TooltipPrimitive.Provider>
        <SunburstCanvas
          focus={root}
          metric="allocated"
          locale="en"
          theme="dark"
          onFocus={vi.fn()}
        />
      </TooltipPrimitive.Provider>,
    );
    const ctx = container
      .querySelector("canvas")!
      .getContext("2d") as unknown as {
      beginPath: ReturnType<typeof vi.fn>;
      arc: ReturnType<typeof vi.fn>;
      stroke: ReturnType<typeof vi.fn>;
      lineWidth: number;
    };
    let arcs: number[] = [];
    let widest = 0;
    let worstCover = 0;
    ctx.beginPath.mockImplementation(() => {
      arcs = [];
    });
    ctx.arc.mockImplementation(
      (_x: number, _y: number, r: number, a0: number, a1: number) => {
        arcs.push(Math.abs(a1 - a0) * r);
      },
    );
    ctx.stroke.mockImplementation(() => {
      widest = Math.max(widest, ctx.lineWidth);
      for (let index = 0; index + 1 < arcs.length; index += 2) {
        const middle = (arcs[index]! + arcs[index + 1]!) / 2;
        worstCover = Math.max(worstCover, ctx.lineWidth / middle);
      }
    });

    emitResize(640, 524);
    flushFrames(240);

    expect(widest).toBe(2);
    expect(worstCover).toBeLessThanOrEqual(0.5);
  });

  it("keeps TreemapCanvas animating when container resizes right after drilling between levels 1 and 2", () => {
    const { root, apps } = makeFixture();
    const onFocus = vi.fn();
    const wrap = (focus: LayoutNode) => (
      <TreemapCanvas
        focus={focus}
        metric="allocated"
        locale="en"
        theme="dark"
        onFocus={onFocus}
      />
    );

    const { rerender } = render(wrap(root));
    emitResize(640, 524);
    flushFrames(240);
    expect(rafQueue.size).toBe(0);

    rerender(wrap(apps));
    emitResize(640, 498);
    const drillInFrames = flushFrames(240);
    expect(drillInFrames).toBeGreaterThan(5);

    rerender(wrap(root));
    emitResize(640, 524);
    const drillBackFrames = flushFrames(240);
    expect(drillBackFrames).toBeGreaterThan(5);

    emitResize(600, 524);
    const idleResizeFrames = flushFrames(10);
    expect(idleResizeFrames).toBe(0);
  });
});
