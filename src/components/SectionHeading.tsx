import type { ReactNode } from "react";
import { cn } from "@/lib/format";

interface Props {
  title: ReactNode;
  /** Outline level under the page's h1; 3 is a section inside a panel. */
  level?: 2 | 3;
  id?: string;
  /** A quiet figure beside the title, e.g. a total or "12 of 40". */
  count?: ReactNode;
  /** Trailing controls or a status tag, pushed to the end. */
  children?: ReactNode;
  /** Tighter spacing above dense panel content. */
  compact?: boolean;
  className?: string;
}

/** The one section title row: heading, an optional count, trailing controls. */
export default function SectionHeading({
  title,
  level = 2,
  id,
  count,
  children,
  compact = false,
  className,
}: Props) {
  const Heading = level === 2 ? "h2" : "h3";
  return (
    <div className={cn("section-heading", compact && "compact", className)}>
      <Heading id={id}>{title}</Heading>
      {count !== undefined && count !== null ? (
        <span className="section-count">{count}</span>
      ) : null}
      {children}
    </div>
  );
}
