import type { ReactNode } from "react";
import { cn } from "@/lib/format";

interface Props {
  children: ReactNode;
  /** `band` heads a list with its own padding and rule; `inline` sits in a header. */
  variant?: "band" | "inline";
  className?: string;
}

/** The row of search, filters and actions that narrows a list. */
export default function Toolbar({
  children,
  variant = "band",
  className,
}: Props) {
  return (
    <div className={cn("toolbar", variant === "band" && "is-band", className)}>
      {children}
    </div>
  );
}
