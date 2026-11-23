import { useCallback, useEffect, useRef, useState } from "react";

interface Options {
  /** Selector for the focusable row inside the container. */
  itemSelector: string;
  /** Keep only the active row in the tab order (use for long lists). */
  roving?: boolean;
  /** Total item count when only a window of the list is rendered. */
  count?: number;
  /** Bring an index into view; virtualized lists need this before focus. */
  onActivate?: (index: number) => void;
}

type ItemProps = { tabIndex?: number; onFocus?: () => void };

const EMPTY_ITEM_PROPS: ItemProps = {};

/** Rows a PageUp/PageDown moves through. */
const PAGE = 10;

/** After this pause a new keystroke starts a different prefix. */
const TYPE_AHEAD_RESET = 700;

function rowName(row: HTMLElement): string {
  return (row.getAttribute("data-name") ?? "").toLowerCase();
}

export function useListNavigation<T extends HTMLElement = HTMLDivElement>({
  itemSelector,
  roving = false,
  count,
  onActivate,
}: Options) {
  const containerRef = useRef<T>(null);
  const [activeIndex, setActiveIndex] = useState(0);
  const pendingFocus = useRef<number | null>(null);
  const typed = useRef({ buffer: "", at: 0 });

  const focusIndex = useCallback(
    (index: number) => {
      const container = containerRef.current;
      if (!container) return false;
      const row = container.querySelector<HTMLElement>(
        `${itemSelector}[data-index="${index}"]`,
      );
      if (!row) return false;
      row.focus();
      return true;
    },
    [itemSelector],
  );

  // A windowed list renders the target row on a later commit than the key
  // press; retry after each render until it exists.
  useEffect(() => {
    if (pendingFocus.current === null) return;
    if (focusIndex(pendingFocus.current)) pendingFocus.current = null;
  });

  const onKeyDown = useCallback(
    (event: React.KeyboardEvent<T>) => {
      if (event.defaultPrevented) return;
      const jump = event.metaKey || event.ctrlKey;
      const isNavKey =
        event.key === "ArrowDown" ||
        event.key === "ArrowUp" ||
        event.key === "Home" ||
        event.key === "End" ||
        event.key === "PageDown" ||
        event.key === "PageUp" ||
        (!jump && !event.altKey && event.key.length === 1 && event.key !== " ");
      if (!isNavKey) return;
      const container = containerRef.current;
      if (!container) return;
      const rows = Array.from(
        container.querySelectorAll<HTMLElement>(itemSelector),
      );
      if (rows.length === 0) return;
      const target = event.target as HTMLElement;
      const rawIndex = target.dataset.index;
      const current =
        rawIndex === undefined || rawIndex === ""
          ? rows.indexOf(target)
          : Number(rawIndex);
      if (!Number.isInteger(current) || current < 0) return;
      const total = count ?? rows.length;

      let next = current;
      if (event.key === "ArrowDown") next = jump ? total - 1 : current + 1;
      else if (event.key === "ArrowUp") next = jump ? 0 : current - 1;
      else if (event.key === "Home") next = 0;
      else if (event.key === "End") next = total - 1;
      else if (event.key === "PageDown") next = current + PAGE;
      else if (event.key === "PageUp") next = current - PAGE;
      else if (
        !jump &&
        !event.altKey &&
        event.key.length === 1 &&
        event.key !== " "
      ) {
        const now = performance.now();
        const state = typed.current;
        state.buffer =
          now - state.at > TYPE_AHEAD_RESET
            ? event.key
            : state.buffer + event.key;
        state.at = now;
        const needle = state.buffer.toLowerCase();
        const match = (start: number) => {
          for (let step = 1; step <= total; step += 1) {
            const index = (start + step) % total;
            const row = rows[index];
            if (row && rowName(row).startsWith(needle)) return index;
          }
          return -1;
        };
        const found = needle.length === 1 ? match(current) : match(current - 1);
        // An unmatched letter belongs to the page's shortcuts, not this list.
        if (found < 0) return;
        event.preventDefault();
        setActiveIndex(found);
        onActivate?.(found);
        if (!focusIndex(found)) {
          rows[found]?.focus();
          pendingFocus.current = null;
        }
        return;
      } else return;

      next = Math.max(0, Math.min(total - 1, next));
      event.preventDefault();
      setActiveIndex(next);
      onActivate?.(next);
      if (focusIndex(next)) {
        pendingFocus.current = null;
      } else if (count === undefined) {
        rows[next]?.focus();
        pendingFocus.current = null;
      } else {
        pendingFocus.current = next;
      }
    },
    [count, focusIndex, itemSelector, onActivate],
  );

  const getItemProps = (index: number): ItemProps =>
    roving
      ? {
          tabIndex: index === activeIndex ? 0 : -1,
          onFocus: () => setActiveIndex(index),
        }
      : EMPTY_ITEM_PROPS;

  return { containerRef, onKeyDown, activeIndex, setActiveIndex, getItemProps };
}
