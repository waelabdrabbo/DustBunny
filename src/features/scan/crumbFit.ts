import { useLayoutEffect, useState } from "react";

/**
 * How many middle crumbs to fold into the ellipsis so the trail fits. The
 * first and last crumbs always stay; the oldest middle levels fold first.
 * `widths` are the crumbs' own widths, separators included.
 */
export function hiddenCrumbCount(
  widths: readonly number[],
  available: number,
  ellipsis: number,
  gap: number,
): number {
  const count = widths.length;
  const foldable = Math.max(0, count - 2);
  for (let hidden = 0; hidden <= foldable; hidden += 1) {
    const shown = [widths[0] ?? 0, ...widths.slice(1 + hidden)];
    const items = shown.length + (hidden > 0 ? 1 : 0);
    const total =
      shown.reduce((sum, width) => sum + width, 0) +
      (hidden > 0 ? ellipsis : 0) +
      gap * Math.max(0, items - 1);
    if (total <= available + 0.5) return hidden;
  }
  return foldable;
}

/**
 * Measures an off-screen copy of the trail, whose last child is the ellipsis,
 * against the width the trail is given, and reports how many middle crumbs
 * to fold. The copy is observed too, so new crumbs are measured as they land.
 */
export function useCrumbFit() {
  const [nav, setNav] = useState<HTMLElement | null>(null);
  const [measure, setMeasure] = useState<HTMLDivElement | null>(null);
  const [hidden, setHidden] = useState(0);

  useLayoutEffect(() => {
    if (!nav || !measure) return;
    const update = () => {
      const children = Array.from(measure.children) as HTMLElement[];
      const ellipsis = children.pop();
      if (!ellipsis) return;
      const widths = children.map(
        (child) => child.getBoundingClientRect().width,
      );
      const gap = Number.parseFloat(getComputedStyle(nav).columnGap) || 0;
      setHidden(
        hiddenCrumbCount(
          widths,
          nav.clientWidth,
          ellipsis.getBoundingClientRect().width,
          gap,
        ),
      );
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(nav);
    observer.observe(measure);
    return () => observer.disconnect();
  }, [nav, measure]);

  return { setNav, setMeasure, hidden };
}
