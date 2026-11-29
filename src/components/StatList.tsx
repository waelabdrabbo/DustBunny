import type { ReactNode } from "react";
import { cn } from "@/lib/format";

export interface Stat {
  label: string;
  value: ReactNode;
  /** Draws a missing or unknown value quietly. */
  muted?: boolean;
  /** A quiet line under the value, e.g. what it changed from. */
  caption?: ReactNode;
  /** Keeps paths and dimensions LTR inside RTL layouts. */
  ltr?: boolean;
}

interface Props {
  items: readonly Stat[];
  /**
   * `rows` lists label and value on one ruled line, `figures` stacks a large
   * figure under its label, `band` boxes a few totals side by side.
   */
  variant?: "rows" | "figures" | "band";
  className?: string;
}

/** A labelled set of figures, as a description list. */
export default function StatList({
  items,
  variant = "rows",
  className,
}: Props) {
  return (
    <dl className={cn("stat-list", `is-${variant}`, className)}>
      {items.map((item) => (
        <div key={item.label}>
          <dt>{item.label}</dt>
          <dd
            className={item.muted ? "is-muted" : undefined}
            dir={item.ltr ? "ltr" : undefined}
          >
            {item.value}
          </dd>
          {item.caption ? (
            <dd className="stat-list-caption">{item.caption}</dd>
          ) : null}
        </div>
      ))}
    </dl>
  );
}
