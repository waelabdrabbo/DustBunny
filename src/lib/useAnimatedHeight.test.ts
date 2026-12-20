import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useAnimatedHeight } from "./useAnimatedHeight";

type Resize = () => void;

let resize: Resize = () => {};
let height = 100;
let animations: {
  keyframes: Keyframe[];
  animation: { onfinish: (() => void) | null; cancel: () => void };
}[] = [];

function makeElement() {
  const element = document.createElement("div");
  Object.defineProperty(element, "offsetHeight", { get: () => height });
  element.animate = vi.fn((keyframes: Keyframe[]) => {
    const animation = { onfinish: null, cancel: vi.fn() };
    animations.push({ keyframes, animation });
    return animation as unknown as Animation;
  });
  return element;
}

describe("useAnimatedHeight", () => {
  const OriginalObserver = globalThis.ResizeObserver;

  beforeEach(() => {
    height = 100;
    animations = [];
    resize = () => {};
    globalThis.ResizeObserver = class {
      constructor(callback: Resize) {
        resize = callback;
      }
      observe() {}
      disconnect() {}
    } as unknown as typeof ResizeObserver;
  });

  afterEach(() => {
    globalThis.ResizeObserver = OriginalObserver;
  });

  it("eases from the old height to the new one", () => {
    const element = makeElement();
    const { result } = renderHook(() => useAnimatedHeight());
    act(() => result.current(element));

    height = 240;
    resize();

    expect(animations).toHaveLength(1);
    expect(animations[0]!.keyframes).toEqual([
      { height: "100px" },
      { height: "240px" },
    ]);
  });

  it("picks up a resize that lands while it runs", () => {
    const element = makeElement();
    const { result } = renderHook(() => useAnimatedHeight());
    act(() => result.current(element));

    height = 240;
    resize();
    height = 180;
    resize();
    expect(animations).toHaveLength(1);

    animations[0]!.animation.onfinish?.();
    expect(animations).toHaveLength(2);
    expect(animations[1]!.keyframes).toEqual([
      { height: "240px" },
      { height: "180px" },
    ]);
  });

  it("stays still when disabled", () => {
    const element = makeElement();
    const { result } = renderHook(() => useAnimatedHeight(false));
    act(() => result.current(element));

    height = 240;
    resize();

    expect(animations).toHaveLength(0);
  });
});
