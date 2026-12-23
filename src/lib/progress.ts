import { useEffect, useRef, useState } from "react";
import { useReducedMotion } from "./useReducedMotion";
import type { ScanProgress } from "./types";

const MIN_DISCOVERY_DIRS = 25;

/**
 * How far a scan has come, from 0 to 1: bytes against what the volume or
 * source reports in use when either is known, otherwise directories listed
 * against directories found. `null` before the scan has reported enough work
 * to form a stable estimate.
 */
export function scanShare(
  progress: ScanProgress | null | undefined,
  usedBytes?: number | null,
): number | null {
  if (!progress) return null;
  const expected =
    usedBytes && usedBytes > 0 ? usedBytes : (progress.expected_bytes ?? 0);
  if (expected > 0) return Math.min(1, progress.allocated / expected);
  const pending = progress.dirs_pending ?? 0;
  const total = progress.dirs_visited + pending;
  if (pending <= 0 || total < MIN_DISCOVERY_DIRS) return null;
  return progress.dirs_visited / total;
}

/**
 * Holds the highest share seen for `key`, so an estimate that dips while the
 * work grows never moves a bar backwards.
 */
export function useSteadyShare(
  share: number | null,
  key: string | null | undefined,
): number | null {
  const [held, setHeld] = useState<{
    key: string | null | undefined;
    share: number | null;
  }>({ key, share });
  const base = held.key === key ? held.share : null;
  const next = share !== null && (base === null || share > base) ? share : base;
  if (held.key !== key || held.share !== next) {
    setHeld({ key, share: next });
  }
  return next;
}

/**
 * Eases a discrete progress share at display refresh rate so arcs, tips, and
 * readouts glide between updates instead of stepping.
 */
export function useSmoothShare(
  target: number | null,
  key: string | null | undefined,
): number {
  const reduced = useReducedMotion();
  const clamped =
    target !== null && Number.isFinite(target)
      ? Math.min(1, Math.max(0, target))
      : 0;
  const [state, setState] = useState<{
    key: string | null | undefined;
    value: number;
  }>({ key, value: clamped });
  const keyRef = useRef(key);
  const currentRef = useRef(clamped);
  const targetRef = useRef(clamped);

  useEffect(() => {
    if (keyRef.current !== key) {
      keyRef.current = key;
      currentRef.current = clamped;
      targetRef.current = clamped;
      setState({ key, value: clamped });
      return;
    }
    targetRef.current = clamped;

    if (reduced) {
      currentRef.current = clamped;
      setState({ key, value: clamped });
      return;
    }
    if (Math.abs(targetRef.current - currentRef.current) < 0.0005) {
      currentRef.current = targetRef.current;
      setState({ key, value: targetRef.current });
      return;
    }

    let raf = 0;
    let last = performance.now();
    const step = (now: number) => {
      const dt = Math.min(0.05, Math.max(0, (now - last) / 1000));
      last = now;
      const goal = targetRef.current;
      const diff = goal - currentRef.current;
      if (Math.abs(diff) < 0.0005) {
        currentRef.current = goal;
        setState({ key, value: goal });
        return;
      }
      currentRef.current += diff * (1 - Math.exp(-dt * 5.5));
      setState({ key, value: currentRef.current });
      raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [clamped, key, reduced]);

  return reduced ? clamped : state.key === key ? state.value : clamped;
}
