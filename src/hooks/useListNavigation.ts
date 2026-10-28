import { useCallback, useRef, useState } from "react";

interface Options {
  /** Selector for the focusable row inside the container. */
  itemSelector: string;
  /** Keep only the active row in the tab order (use for long lists). */
  roving?: boolean;
}

export function useListNavigation<T extends HTMLElement = HTMLDivElement>({
  itemSelector,
  roving = false,
}: Options) {
  const containerRef = useRef<T>(null);
  const [activeIndex, setActiveIndex] = useState(0);

  const onKeyDown = useCallback(
    (event: React.KeyboardEvent<T>) => {
      if (event.defaultPrevented) return;
      const container = containerRef.current;
      if (!container) return;
      const list = Array.from(container.querySelectorAll<HTMLElement>(itemSelector));
      if (list.length === 0) return;
      const current = list.indexOf(event.target as HTMLElement);
      if (current < 0) return;

      let next = current;
      if (event.key === "ArrowDown") next = Math.min(list.length - 1, current + 1);
      else if (event.key === "ArrowUp") next = Math.max(0, current - 1);
      else if (event.key === "Home") next = 0;
      else if (event.key === "End") next = list.length - 1;
      else return;

      event.preventDefault();
      setActiveIndex(next);
      list[next]?.focus();
    },
    [itemSelector],
  );

  const getItemProps = (index: number) =>
    roving
      ? {
          tabIndex: index === activeIndex ? 0 : -1,
          onFocus: () => setActiveIndex(index),
        }
      : {};

  return { containerRef, onKeyDown, activeIndex, setActiveIndex, getItemProps };
}
