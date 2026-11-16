import type { ReactNode } from "react";
import { cn } from "@/lib/format";

interface Props {
  /** The quiet line over the figure, e.g. "3 selected". */
  label: string;
  /** The figure under the label, e.g. "1.2 GB". Omitted for a count-only bar. */
  value?: string;
  /** A short instruction beside the figure. */
  hint?: string;
  /** The trailing actions, right-aligned. */
  children: ReactNode;
  /** Floats over a scrolling page instead of closing a pane. */
  sticky?: boolean;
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
  sticky = false,
  className,
}: Props) {
  return (
    <div className={cn("selection-bar", sticky && "is-sticky", className)}>
      <div className="selection-bar-figure">
        <span aria-live="polite">{label}</span>
        {value ? <strong>{value}</strong> : null}
      </div>
      {hint ? <p className="selection-bar-hint">{hint}</p> : null}
      <div className="selection-bar-actions">{children}</div>
    </div>
  );
}
