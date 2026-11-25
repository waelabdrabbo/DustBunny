import type { ButtonHTMLAttributes, HTMLAttributes } from "react";
import { cn } from "@/lib/format";

/** A pill holding a short fact: a mark, a label, maybe a figure. */
export default function Chip({
  className,
  children,
  ...rest
}: HTMLAttributes<HTMLSpanElement>) {
  return (
    <span className={cn("chip", className)} {...rest}>
      {children}
    </span>
  );
}

/** A pill that runs a quick action, e.g. a suggested search. */
export function ChipButton({
  className,
  children,
  type = "button",
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement>) {
  return (
    <button type={type} className={cn("chip", className)} {...rest}>
      {children}
    </button>
  );
}
