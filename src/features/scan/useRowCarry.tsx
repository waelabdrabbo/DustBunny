import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { FileIcon, FolderIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import type { NodeRow } from "@/lib/types";
import { EMPTY_QUEUE } from "./trashQueue";

/** How far the pointer travels before a press becomes a carried row. */
const CARRY_INTENT = 8;

type Press = {
  /** The rows that travel together: the selection, or the pressed row alone. */
  rows: NodeRow[];
  pointerId: number;
  x: number;
  y: number;
  active: boolean;
};

/**
 * Pressing a row and moving it carries it towards the cleanup tray. A carry
 * that lands on the tray hands its rows to `onDrop`; the click that ends the
 * gesture is swallowed so it does not also select or open the row.
 */
export function useRowCarry(
  rowSelector: string,
  onDrop: (rows: NodeRow[]) => void,
) {
  const { t } = useTranslation();
  const [carry, setCarry] = useState<NodeRow[] | null>(null);
  const [overTray, setOverTray] = useState(false);
  const press = useRef<Press | null>(null);
  const overTrayRef = useRef(false);
  const suppressClick = useRef(0);
  const ghostRef = useRef<HTMLDivElement>(null);
  const trayRef = useRef<HTMLDivElement>(null);
  const point = useRef({ x: 0, y: 0 });

  useLayoutEffect(() => {
    const ghost = ghostRef.current;
    if (!ghost) return;
    ghost.style.left = `${point.current.x}px`;
    ghost.style.top = `${point.current.y}px`;
  }, [carry]);

  // Browser delivery of `pointerover` can trail the pointer by a frame, so the
  // release also asks the tray's box where it landed.
  const releaseLandsOnTray = useCallback((x: number, y: number) => {
    if (overTrayRef.current) return true;
    const box = trayRef.current?.getBoundingClientRect();
    if (!box) return false;
    return x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
  }, []);

  const grab = useCallback(
    (event: ReactPointerEvent<HTMLElement>, rows: NodeRow[]) => {
      if (event.button !== 0 || event.pointerType === "touch") return;
      press.current = {
        rows,
        pointerId: event.pointerId,
        x: event.clientX,
        y: event.clientY,
        active: false,
      };
    },
    [],
  );

  useEffect(() => {
    const drop = () => {
      press.current = null;
      overTrayRef.current = false;
      setCarry(null);
      setOverTray(false);
    };
    const move = (event: PointerEvent) => {
      const current = press.current;
      if (!current || current.pointerId !== event.pointerId) return;
      if (!current.active) {
        if (
          Math.hypot(event.clientX - current.x, event.clientY - current.y) <
          CARRY_INTENT
        ) {
          return;
        }
        current.active = true;
        setCarry(current.rows);
      }
      event.preventDefault();
      point.current = { x: event.clientX, y: event.clientY };
      const ghost = ghostRef.current;
      if (!ghost) return;
      ghost.style.left = `${event.clientX}px`;
      ghost.style.top = `${event.clientY}px`;
    };
    const release = (event: PointerEvent) => {
      const current = press.current;
      if (!current || current.pointerId !== event.pointerId) return;
      const carried = current.active;
      const droppedOnTray =
        carried && releaseLandsOnTray(event.clientX, event.clientY);
      drop();
      if (!carried) return;
      suppressClick.current = performance.now() + 300;
      if (droppedOnTray) onDrop(current.rows);
    };
    const cancel = (event: KeyboardEvent | PointerEvent) => {
      if (event instanceof KeyboardEvent && event.key !== "Escape") return;
      if (press.current?.active) {
        suppressClick.current = performance.now() + 300;
      }
      drop();
    };
    const swallowClick = (event: MouseEvent) => {
      if (performance.now() >= suppressClick.current) return;
      const target = event.target;
      if (!(target instanceof Element) || !target.closest(rowSelector)) return;
      event.preventDefault();
      event.stopPropagation();
    };
    // Tracked on the window: the row stops receiving the pointer as soon as a
    // carry leaves it, and the release has to end the gesture either way.
    window.addEventListener("pointermove", move, { passive: false });
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", cancel);
    window.addEventListener("blur", drop);
    window.addEventListener("click", swallowClick, true);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", cancel);
      window.removeEventListener("blur", drop);
      window.removeEventListener("click", swallowClick, true);
    };
  }, [onDrop, releaseLandsOnTray, rowSelector]);

  const carriedIds = useMemo(
    () => new Set((carry ?? EMPTY_QUEUE).map((row) => row.id)),
    [carry],
  );

  const trayHandlers = useMemo(
    () => ({
      onPointerOver: () => {
        overTrayRef.current = true;
        setOverTray(true);
      },
      onPointerOut: (event: ReactPointerEvent<HTMLDivElement>) => {
        if (event.currentTarget.contains(event.relatedTarget as Node)) return;
        overTrayRef.current = false;
        setOverTray(false);
      },
    }),
    [],
  );

  const ghost = carry ? (
    <div className="carry-ghost" ref={ghostRef} aria-hidden="true">
      {carry[0]?.is_dir ? <FolderIcon size={14} /> : <FileIcon size={14} />}
      <span dir="auto">
        {carry.length === 1
          ? carry[0]?.name
          : t("inspector.queuedMany", { count: carry.length })}
      </span>
    </div>
  ) : null;

  return {
    carrying: carry !== null,
    carriedIds,
    overTray,
    trayRef,
    trayHandlers,
    grab,
    ghost,
  };
}
