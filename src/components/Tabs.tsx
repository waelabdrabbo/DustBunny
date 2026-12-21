import { useRef, type KeyboardEvent, type ReactNode } from "react";
import { cn } from "@/lib/format";

export interface TabItem {
  value: string;
  label: ReactNode;
  icon?: ReactNode;
  /** A count beside the label, e.g. the number of coverage issues. */
  badge?: number;
  /** A small status dot beside the label, e.g. a denied permission or update. */
  dot?: "warning" | "accent";
  disabled?: boolean;
}

interface Props {
  items: TabItem[];
  value: string;
  onChange: (value: string) => void;
  /** The tab strip's accessible name. */
  label: string;
  /** Prefix for `id`; each tab becomes `${idPrefix}-${value}`. */
  idPrefix: string;
  /** The panel a tab controls, for `aria-controls`. */
  controlsId?: (value: string) => string;
  orientation?: "horizontal" | "vertical";
  className?: string;
}

/**
 * The app's tab strip: one skin, one roving tab stop and one arrow-key model,
 * shared by the scan workspace, the remote scan dialog and the settings dialog.
 */
export default function Tabs({
  items,
  value,
  onChange,
  label,
  idPrefix,
  controlsId,
  orientation = "horizontal",
  className,
}: Props) {
  const listRef = useRef<HTMLDivElement>(null);

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const rtl = document.documentElement.dir === "rtl";
    const vertical = orientation === "vertical";
    const forward = vertical ? "ArrowDown" : rtl ? "ArrowLeft" : "ArrowRight";
    const backward = vertical ? "ArrowUp" : rtl ? "ArrowRight" : "ArrowLeft";
    const enabledIndexes = items
      .map((item, index) => (item.disabled ? -1 : index))
      .filter((index) => index >= 0);
    if (enabledIndexes.length === 0) return;
    const currentPos = enabledIndexes.indexOf(
      items.findIndex((item) => item.value === value),
    );
    let next: number;
    if (event.key === forward) {
      next = enabledIndexes[(currentPos + 1) % enabledIndexes.length]!;
    } else if (event.key === backward) {
      next =
        enabledIndexes[
          (currentPos - 1 + enabledIndexes.length) % enabledIndexes.length
        ]!;
    } else if (event.key === "Home") {
      next = enabledIndexes[0]!;
    } else if (event.key === "End") {
      next = enabledIndexes[enabledIndexes.length - 1]!;
    } else {
      return;
    }
    event.preventDefault();
    const nextItem = items[next];
    if (!nextItem || nextItem.disabled) return;
    onChange(nextItem.value);
    const buttons =
      listRef.current?.querySelectorAll<HTMLElement>('[role="tab"]');
    buttons?.[next]?.focus();
  };

  return (
    <div
      ref={listRef}
      className={cn("scan-tabs", className)}
      role="tablist"
      aria-label={label}
      aria-orientation={orientation}
      onKeyDown={onKeyDown}
    >
      {items.map((item) => (
        <button
          key={item.value}
          type="button"
          id={`${idPrefix}-${item.value}`}
          role="tab"
          disabled={item.disabled}
          aria-selected={value === item.value}
          aria-controls={controlsId?.(item.value)}
          tabIndex={value === item.value ? 0 : -1}
          className={cn("scan-tab", value === item.value && "is-active")}
          onClick={() => {
            if (!item.disabled) onChange(item.value);
          }}
        >
          {item.icon}
          {item.label}
          {item.badge ? <span className="tab-badge">{item.badge}</span> : null}
          {item.dot ? (
            <span
              className={cn("tab-dot", `is-${item.dot}`)}
              aria-hidden="true"
            />
          ) : null}
        </button>
      ))}
    </div>
  );
}
