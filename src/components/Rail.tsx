import type { ReactNode } from "react";
import { cn } from "@/lib/format";

interface RailProps {
  /** The landmark's accessible name. */
  label: string;
  /** `RailHead` first, then the rail's list. */
  children: ReactNode;
  className?: string;
}

/** The side column of a rail-and-ledger page: a summary head over a picker. */
export default function Rail({ label, children, className }: RailProps) {
  return (
    <aside className={cn("rail-panel", className)} aria-label={label}>
      {children}
    </aside>
  );
}

interface RailHeadProps {
  eyebrow: string;
  value: ReactNode;
  /** The quiet line under the figure, e.g. an item count. */
  caption?: ReactNode;
  /** Sets the figure on the eyebrow's line, as a gauge reading. */
  inline?: boolean;
  /** Controls for the whole rail, set at the end of the eyebrow's line. */
  actions?: ReactNode;
  /** Extra content under the figure, e.g. a gauge. */
  children?: ReactNode;
  className?: string;
}

/** The rail's summary: an eyebrow, the figure it totals, and its caption. */
export function RailHead({
  eyebrow,
  value,
  caption,
  inline = false,
  actions,
  children,
  className,
}: RailHeadProps) {
  const eyebrowLabel = <span className="micro-label">{eyebrow}</span>;
  const label = actions ? (
    <div className="rail-panel-head-row">
      {eyebrowLabel}
      <div className="rail-panel-head-actions">{actions}</div>
    </div>
  ) : (
    eyebrowLabel
  );
  const figure = <span className="rail-panel-figure">{value}</span>;
  return (
    <div className={cn("rail-panel-head", className)}>
      {inline ? (
        <div className="rail-panel-head-top">
          {label}
          {figure}
        </div>
      ) : (
        <>
          {label}
          {figure}
        </>
      )}
      {caption ? <small className="rail-panel-caption">{caption}</small> : null}
      {children}
    </div>
  );
}

interface RailFooterProps {
  /** Scope, freshness, or environment context pinned to the start side. */
  children: ReactNode;
  /** Quiet rail-scoped controls pinned to the end side. */
  actions?: ReactNode;
  className?: string;
  "aria-label"?: string;
}

/** A quiet pinned footer at the base of a rail for scope or environment context. */
export function RailFooter({
  children,
  actions,
  className,
  "aria-label": ariaLabel,
}: RailFooterProps) {
  return (
    <div className={cn("rail-panel-foot", className)} aria-label={ariaLabel}>
      <div className="rail-panel-foot-copy">{children}</div>
      {actions ? (
        <div className="rail-panel-foot-actions">{actions}</div>
      ) : null}
    </div>
  );
}
