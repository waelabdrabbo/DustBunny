import { useRef } from "react";

interface Props {
  width: number;
  min?: number;
  max?: number;
  label: string;
  onChange: (width: number) => void;
  onReset: () => void;
  /** Pointer resizing is continuous; callers suspend layout transitions. */
  onResizeStart?: () => void;
  onResizeEnd?: () => void;
}

/**
 * Vertical split handle for the explorer. Pointer dragging, arrow keys, and
 * double-click reset all map to the same clamped width.
 */
export default function SplitResizer({
  width,
  min = 280,
  max = 380,
  label,
  onChange,
  onReset,
  onResizeStart,
  onResizeEnd,
}: Props) {
  const start = useRef<{ x: number; width: number } | null>(null);

  const clamp = (value: number) => Math.min(max, Math.max(min, value));

  return (
    <div
      className="split-resizer"
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-valuenow={Math.round(width)}
      tabIndex={0}
      onPointerDown={(event) => {
        event.preventDefault();
        event.currentTarget.setPointerCapture(event.pointerId);
        start.current = { x: event.clientX, width };
        onResizeStart?.();
      }}
      onPointerMove={(event) => {
        if (!start.current) return;
        const rtl = document.documentElement.dir === "rtl";
        const delta = event.clientX - start.current.x;
        onChange(clamp(start.current.width + (rtl ? delta : -delta)));
      }}
      onPointerUp={(event) => {
        start.current = null;
        if (event.currentTarget.hasPointerCapture(event.pointerId)) {
          event.currentTarget.releasePointerCapture(event.pointerId);
        }
        onResizeEnd?.();
      }}
      onPointerCancel={() => {
        start.current = null;
        onResizeEnd?.();
      }}
      onDoubleClick={onReset}
      onKeyDown={(event) => {
        const rtl = document.documentElement.dir === "rtl";
        const step = 16;
        let next: number | null = null;
        if (event.key === "ArrowLeft") next = width + (rtl ? -step : step);
        else if (event.key === "ArrowRight")
          next = width + (rtl ? step : -step);
        else if (event.key === "Home") next = min;
        else if (event.key === "End") next = max;
        if (next == null) return;
        event.preventDefault();
        onChange(clamp(next));
      }}
    >
      <span className="split-grip" aria-hidden="true" />
    </div>
  );
}
