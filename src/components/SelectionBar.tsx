import type { ReactNode } from "react";
import { cn } from "@/lib/format";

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
  const count = label ? <span aria-live="polite">{label}</span> : null;
  const figure = value ? <strong>{value}</strong> : null;

  return (
    <div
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
