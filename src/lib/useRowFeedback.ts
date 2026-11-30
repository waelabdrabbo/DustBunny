import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { FeedbackItem, FeedbackNotice } from "./feedback";
import { interactionOrigin } from "./interactionOrigin";
import {
  startDismissTimer,
  successTime,
  type DismissTimer,
} from "./feedbackTimer";

export interface RowFeedbackApi<Id> {
  items: ReadonlyMap<Id, FeedbackItem>;
  report: (id: Id, notice: FeedbackNotice) => void;
  clear: (id: Id) => void;
  clearAll: () => void;
  /** Drops the reports of rows that the latest data no longer holds. */
  retain: (ids: Iterable<Id>) => void;
}

let rowFeedbackId = 0;

/**
 * Per-row inline reports for one list: failures wait for dismissal or the next
 * action, confirmations clear themselves unless they carry an action.
 */
export function useRowFeedback<Id>(): RowFeedbackApi<Id> {
  const [items, setItems] = useState<Map<Id, FeedbackItem>>(() => new Map());
  const timers = useRef(new Map<Id, DismissTimer>());

  const stop = useCallback((id: Id) => {
    timers.current.get(id)?.cancel();
    timers.current.delete(id);
  }, []);

  const clear = useCallback(
    (id: Id) => {
      stop(id);
      setItems((current) => {
        if (!current.has(id)) return current;
        const next = new Map(current);
        next.delete(id);
        return next;
      });
    },
    [stop],
  );

  const clearAll = useCallback(() => {
    for (const timer of timers.current.values()) timer.cancel();
    timers.current.clear();
    setItems((current) => (current.size === 0 ? current : new Map()));
  }, []);

  const retain = useCallback((ids: Iterable<Id>) => {
    const keep = new Set(ids);
    setItems((current) => {
      const removed = [...current.keys()].filter((id) => !keep.has(id));
      if (removed.length === 0) return current;
      for (const id of removed) {
        timers.current.get(id)?.cancel();
        timers.current.delete(id);
      }
      const next = new Map(current);
      for (const id of removed) next.delete(id);
      return next;
    });
  }, []);

  const report = useCallback(
    (id: Id, notice: FeedbackNotice) => {
      stop(id);
      const next: FeedbackItem = {
        ...notice,
        id: ++rowFeedbackId,
        origin: interactionOrigin(),
      };
      if (notice.tone === "success") {
        const timer = startDismissTimer(successTime(notice), () => {
          timers.current.delete(id);
          setItems((current) => {
            if (current.get(id)?.id !== next.id) return current;
            const updated = new Map(current);
            updated.delete(id);
            return updated;
          });
        });
        timers.current.set(id, timer);
        next.hold = timer.hold;
      }
      setItems((current) => {
        const updated = new Map(current);
        updated.set(id, next);
        return updated;
      });
    },
    [stop],
  );

  useEffect(() => {
    const pending = timers.current;
    return () => {
      for (const timer of pending.values()) timer.cancel();
      pending.clear();
    };
  }, []);

  return useMemo(
    () => ({ items, report, clear, clearAll, retain }),
    [items, report, clear, clearAll, retain],
  );
}
