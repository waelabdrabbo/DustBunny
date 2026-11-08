import type { ReactNode } from "react";
import { cn } from "@/lib/format";

interface Props {
  title: ReactNode;
  subtitle?: ReactNode;
  eyebrow?: string;
  /** The header's trailing controls, usually a `.head-actions` group. */
  children?: ReactNode;
  className?: string;
}

/** The one page title block: heading, supporting line, and trailing actions. */
export default function PageHeader({
  title,
  subtitle,
  eyebrow,
  children,
  className,
}: Props) {
  return (
    <header className={cn("page-head", className)}>
      <div>
        {eyebrow ? <p className="micro-label">{eyebrow}</p> : null}
        <h1 className="display-title">{title}</h1>
        {subtitle ? <p className="page-subtitle">{subtitle}</p> : null}
      </div>
      {children}
    </header>
  );
}
