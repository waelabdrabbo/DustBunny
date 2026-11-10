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

export function useListNavigation<T extends HTMLElement = HTMLDivElement>({
  itemSelector,
  roving = false,
  count,
  onActivate,
}: Options) {
  const containerRef = useRef<T>(null);
  const [activeIndex, setActiveIndex] = useState(0);
  const pendingFocus = useRef<number | null>(null);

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
      if (event.key === "ArrowDown") next = Math.min(total - 1, current + 1);
      else if (event.key === "ArrowUp") next = Math.max(0, current - 1);
      else if (event.key === "Home") next = 0;
      else if (event.key === "End") next = total - 1;
      else return;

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
