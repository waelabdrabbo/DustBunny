export type HoldSource = "pointer" | "focus";

export interface DismissTimer {
  /** Pauses the countdown while the reader points at or focuses the message. */
  hold: (source: HoldSource, held: boolean) => void;
  cancel: () => void;
}

export const SUCCESS_MIN_MS = 4000;
export const SUCCESS_MAX_MS = 9000;
const MS_PER_CHARACTER = 50;

/** Long enough to read: a floor for short confirmations, more for longer ones. */
export function successDuration(text: {
  title?: string;
  message?: string;
}): number {
  const length = (text.title?.length ?? 0) + (text.message?.length ?? 0);
  return Math.min(SUCCESS_MAX_MS, SUCCESS_MIN_MS + length * MS_PER_CHARACTER);
}

/**
 * Runs `onExpire` after `ms` of unheld time. A hold from either source stops
 * the clock; releasing every hold resumes it with the time that was left.
 */
export function startDismissTimer(
  ms: number,
  onExpire: () => void,
): DismissTimer {
  let remaining = ms;
  let startedAt = 0;
  let timer: number | null = null;
  let done = false;
  const holds = new Set<HoldSource>();

  const run = () => {
    if (done || timer !== null || holds.size > 0) return;
    startedAt = Date.now();
    timer = window.setTimeout(() => {
      timer = null;
      done = true;
      onExpire();
    }, remaining);
  };

  const stop = () => {
    if (timer === null) return;
    window.clearTimeout(timer);
    timer = null;
    remaining = Math.max(0, remaining - (Date.now() - startedAt));
  };

  run();
  return {
    hold: (source, held) => {
      if (done) return;
      if (held) {
        holds.add(source);
        stop();
      } else {
        holds.delete(source);
        run();
      }
    },
    cancel: () => {
      done = true;
      stop();
    },
  };
}

/** A confirmation with a follow-up action gets the longest time to reach it. */
export function successTime(notice: {
  title?: string;
  message?: string;
  action?: unknown;
}): number {
  return notice.action ? SUCCESS_MAX_MS : successDuration(notice);
}
