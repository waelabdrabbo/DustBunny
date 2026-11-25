import type { HTMLAttributes } from "react";
import { cn } from "@/lib/format";

/** One key or key glyph, drawn as a keycap. */
export default function Kbd({
  className,
  children,
  ...rest
}: HTMLAttributes<HTMLElement>) {
  return (
    <kbd className={cn("kbd", className)} {...rest}>
      {children}
    </kbd>
  );
}
