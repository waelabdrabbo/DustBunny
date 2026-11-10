import { useEffect, useRef, useState } from "react";
import { useReducedMotion } from "./useReducedMotion";

interface Presence {
  /** Whether the element should stay mounted. */
  present: boolean;
  /** True while the exit animation is playing. */
  leaving: boolean;
}

/**
 * Keeps a conditionally rendered surface mounted long enough to play its exit
 * animation. Reopening during the exit cancels the pending unmount, so rapid
 * interactions do not leave a stale closing element behind.
 */
export function usePresence(open: boolean, exitMs = 180): Presence {
  const reduced = useReducedMotion();
  const [present, setPresent] = useState(open);
  const [leaving, setLeaving] = useState(false);
  const timer = useRef<number | null>(null);

  useEffect(() => {
    if (timer.current !== null) {
      window.clearTimeout(timer.current);
      timer.current = null;
    }
    if (open) {
      setPresent(true);
      setLeaving(false);
      return;
    }
    if (!present) return;
    if (reduced) {
      setPresent(false);
      setLeaving(false);
      return;
    }
    setLeaving(true);
    timer.current = window.setTimeout(() => {
      timer.current = null;
      setPresent(false);
      setLeaving(false);
    }, exitMs);
    return () => {
      if (timer.current !== null) {
        window.clearTimeout(timer.current);
        timer.current = null;
      }
    };
  }, [open, present, reduced, exitMs]);

  return { present, leaving };
}
