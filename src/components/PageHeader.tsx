import type { ReactNode } from "react";
import { cn } from "@/lib/format";

interface Props {
  title: ReactNode;
  subtitle?: ReactNode;
  eyebrow?: string;
  /** Trailing controls, wrapped in the shared action group. */
  actions?: ReactNode;
  /** Read-only text beside the actions, e.g. a save state or counts. */
  meta?: ReactNode;
  className?: string;
  /** Kept for callers that still pass their controls as children. */
  children?: ReactNode;
}

/** The one page title block: heading, supporting line, and trailing actions. */
export default function PageHeader({
  title,
  subtitle,
  eyebrow,
  actions,
  meta,
  className,
  children,
}: Props) {
  const controls = actions ?? children;

  return (
    <header className={cn("page-head", className)}>
      <div>
        {eyebrow ? <p className="micro-label">{eyebrow}</p> : null}
        <h1 className="display-title">{title}</h1>
        {subtitle ? <p className="page-subtitle">{subtitle}</p> : null}
      </div>
      {meta || controls ? (
        <div className="head-side">
          {meta ? <div className="head-meta">{meta}</div> : null}
          {controls ? <div className="head-actions">{controls}</div> : null}
        </div>
      ) : null}
    </header>
  );
}
