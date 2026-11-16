import {
  cloneElement,
  isValidElement,
  type ComponentPropsWithRef,
  type ReactNode,
} from "react";
import { cn } from "@/lib/format";

interface Props extends Omit<ComponentPropsWithRef<"button">, "aria-label"> {
  /** The accessible name; icon-only controls must always carry one. */
  label: string;
  size?: "md" | "sm";
  tone?: "default" | "danger";
  children: ReactNode;
}

/** A square control for a single icon, with its name kept on the element. */
export default function IconButton({
  label,
  size = "md",
  tone = "default",
  className,
  children,
  type = "button",
  ...rest
}: Props) {
  return (
    <button
      {...rest}
      type={type}
      className={cn(
        "icon-button",
        size === "sm" && "tiny",
        tone === "danger" && "danger",
        className,
      )}
      aria-label={label}
    >
      {isValidElement<{ size?: number }>(children)
        ? cloneElement(children, { size: size === "sm" ? 14 : 16 })
        : children}
    </button>
  );
}
