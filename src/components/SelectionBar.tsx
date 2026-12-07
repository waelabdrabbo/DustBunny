import { Fragment, useEffect, useRef, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { cn, formatCount } from "@/lib/format";
import { findFootScroller, watchScrollFoot } from "@/lib/scrollEdges";

export interface SelectionSummaryItem {
  id: string;
  name: string;
  icon?: ReactNode;
}

export function SelectionSummaryMark({ children }: { children: ReactNode }) {
  return (
    <span className="selection-bar-summary-mark" aria-hidden="true">
      {children}
    </span>
  );
}

export function SelectionSummary({
  items,
  locale,
  maxIcons = 10,
}: {
  items: SelectionSummaryItem[];
  locale: string;
  maxIcons?: number;
}) {
  const { t } = useTranslation();
  if (items.length === 0) return null;
  const shown = items.slice(0, 2);
  const extra = items.length - shown.length;
  const names =
    shown.length === 2
      ? t("common.selectionPair", {
          first: shown[0]!.name,
          second: shown[1]!.name,
        })
      : shown[0]!.name;
  const icons = items.filter((item) => item.icon != null).slice(0, maxIcons);
  return (
    <span className="selection-bar-summary">
      {icons.length > 0 ? (
        <span className="selection-bar-summary-icons" aria-hidden="true">
          {icons.map((item) => (
            <Fragment key={item.id}>{item.icon}</Fragment>
          ))}
        </span>
      ) : null}
      <span className="selection-bar-summary-names" dir="auto">
        {names}
      </span>
      {extra > 0 ? (
        <span className="selection-bar-summary-more">
          {t("common.selectionMore", { count: formatCount(extra, locale) })}
        </span>
      ) : null}
    </span>
  );
}

interface Props {
  /** The quiet count beside the figure, e.g. "3 selected". Omit for a hint-only bar. */
  label?: string;
  /** The figure, e.g. "1.2 GB". Omitted for a count-only bar. */
  value?: string;
  /** A short instruction beside the figure. */
  hint?: ReactNode;
  /** The trailing actions, right-aligned. */
  children?: ReactNode;
  /** Live work shown in place of the figure and actions while it runs. */
  status?: ReactNode;
  /** Floats over a scrolling page instead of closing a pane. */
  sticky?: boolean;
  /** `compact` closes a dense list: one line, the figure before its count. */
  density?: "comfortable" | "compact";
  className?: string;
}

/**
 * The one selection summary and commit row: a live count, an optional figure,
 * and the action that follows from the selection.
 */
export default function SelectionBar({
  label,
  value,
  hint,
  children,
  status,
  sticky = false,
  density = "compact",
  className,
}: Props) {
  const compact = density === "compact";
  const barRef = useRef<HTMLDivElement>(null);
  const footRef = useRef<{ scroller: HTMLElement; stop: () => void } | null>(
    null,
  );

  useEffect(() => {
    const scroller =
      !sticky && barRef.current ? findFootScroller(barRef.current) : null;
    if (footRef.current?.scroller === scroller) return;
    footRef.current?.stop();
    footRef.current = scroller
      ? { scroller, stop: watchScrollFoot(scroller) }
      : null;
  });

  useEffect(
    () => () => {
      footRef.current?.stop();
      footRef.current = null;
    },
    [],
  );

  const count = label ? <span aria-live="polite">{label}</span> : null;
  const figure = value ? <strong>{value}</strong> : null;

  return (
    <div
      ref={barRef}
      className={cn(
        "selection-bar",
        sticky && "is-sticky",
        compact ? "is-compact" : "is-comfortable",
        className,
      )}
    >
      {status ? (
        <div className="selection-bar-status">{status}</div>
      ) : (
        <>
          {count || figure ? (
            <div className="selection-bar-figure">
              {compact ? figure : count}
              {compact ? count : figure}
            </div>
          ) : null}
          {hint ? <p className="selection-bar-hint">{hint}</p> : null}
          {children ? (
            <div className="selection-bar-actions">{children}</div>
          ) : null}
        </>
      )}
    </div>
  );
}
