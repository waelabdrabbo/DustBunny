import type { HTMLAttributes } from "react";
import { cn } from "@/lib/format";

export type TagTone = "neutral" | "quiet" | "warning" | "danger" | "live";

interface Props extends HTMLAttributes<HTMLSpanElement> {
  tone?: TagTone;
}

/** A short status word; the tone carries meaning only beside its label. */
export default function Tag({
  tone = "neutral",
  className,
  children,
  ...rest
}: Props) {
  return (
    <span
      className={cn("tag", tone !== "neutral" && tone, className)}
      {...rest}
    >
      {children}
    </span>
  );
}
