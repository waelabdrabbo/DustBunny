import { useCallback, useEffect, useRef, useState } from "react";

/** A short-lived visible flag, for the "copied" state of a control. */
export function useTransientFlag(durationMs = 1600): [boolean, () => void] {
  const [on, setOn] = useState(false);
  const timer = useRef<number | null>(null);

  const clear = useCallback(() => {
    if (timer.current === null) return;
    window.clearTimeout(timer.current);
    timer.current = null;
  }, []);

  const mark = useCallback(() => {
    clear();
    setOn(true);
    timer.current = window.setTimeout(() => {
      timer.current = null;
      setOn(false);
    }, durationMs);
  }, [clear, durationMs]);

  useEffect(() => clear, [clear]);

  return [on, mark];
}
