import type { ReactNode } from "react";
import { cn } from "@/lib/format";
import Spinner from "./Spinner";

interface Props {
  label: ReactNode;
  /** `block` fills a pane or dialog body; `row` sits under a field or list. */
  layout?: "block" | "row";
  className?: string;
}

/** A wait that has no rows to sketch: a spinner and what it is waiting on. */
export default function InlineLoading({
  label,
  layout = "block",
  className,
}: Props) {
  return (
    <div
      className={cn("inline-loading", layout === "row" && "is-row", className)}
      role="status"
    >
      <Spinner size={layout === "row" ? 16 : 18} />
      <span>{label}</span>
    </div>
  );
}
