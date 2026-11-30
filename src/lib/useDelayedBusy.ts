import { useEffect, useRef, useState } from "react";

export const BUSY_SHOW_DELAY_MS = 300;
export const BUSY_MIN_VISIBLE_MS = 500;

/**
 * Whether a wait is long enough to show: false for work that finishes within
 * `delay`, and once true it stays true for at least `minimum` so it never
 * blinks.
 */
export function useDelayedBusy(
  active: boolean,
  delay = BUSY_SHOW_DELAY_MS,
  minimum = BUSY_MIN_VISIBLE_MS,
): boolean {
  const [shown, setShown] = useState(false);
  const shownAt = useRef(0);

  useEffect(() => {
    if (active === shown) return;
    const wait = active
      ? delay
      : Math.max(0, minimum - (Date.now() - shownAt.current));
    const timer = window.setTimeout(() => {
      if (active) shownAt.current = Date.now();
      setShown(active);
    }, wait);
    return () => window.clearTimeout(timer);
  }, [active, delay, minimum, shown]);

  return shown;
}
