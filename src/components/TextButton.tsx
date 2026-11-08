import type { ComponentPropsWithRef } from "react";
import { cn } from "@/lib/format";

/** A quiet inline action, for navigation and secondary row commands. */
export default function TextButton({
  className,
  children,
  type = "button",
  ...rest
}: ComponentPropsWithRef<"button">) {
  return (
    <button {...rest} type={type} className={cn("text-button", className)}>
      {children}
    </button>
  );
}
