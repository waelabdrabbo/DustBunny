import { useEffect, useState } from "react";
import { useReducedMotion } from "./useReducedMotion";

const EASE_OUT = "cubic-bezier(0.16, 1, 0.3, 1)";

/**
 * Eases an auto-height element between its old and new size whenever its
 * content resizes it. The element keeps its natural height: the animation
 * only overrides it while running, and resizes reported during a run are
 * picked up once it ends. Returns a callback ref, so an element a portal
 * mounts after the first render is still found.
 */
export function useAnimatedHeight<T extends HTMLElement>(
  enabled = true,
  duration = 180,
) {
  const [element, setElement] = useState<T | null>(null);
  const reduced = useReducedMotion();
  useEffect(() => {
    if (
      !enabled ||
      reduced ||
      !element ||
      typeof element.animate !== "function"
    ) {
      return;
    }
    let last = element.offsetHeight;
    let running: Animation | null = null;
    const settle = () => {
      const next = element.offsetHeight;
      const from = last;
      last = next;
      if (next === from || from <= 0 || next <= 0) return;
      const animation = element.animate(
        [{ height: `${from}px` }, { height: `${next}px` }],
        { duration, easing: EASE_OUT },
      );
      running = animation;
      animation.onfinish = () => {
        if (running !== animation) return;
        running = null;
        settle();
      };
    };
    const observer = new ResizeObserver(() => {
      if (!running) settle();
    });
    observer.observe(element);
    return () => {
      observer.disconnect();
      running?.cancel();
      running = null;
    };
  }, [element, enabled, reduced, duration]);
  return setElement;
}
