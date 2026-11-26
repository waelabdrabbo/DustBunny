import {
  cloneElement,
  isValidElement,
  type ComponentPropsWithRef,
  type ReactNode,
} from "react";
import { cn } from "@/lib/format";
import Tooltip from "./Tooltip";

interface Props extends Omit<ComponentPropsWithRef<"button">, "aria-label"> {
  /** The accessible name; icon-only controls always carry one. */
  label: string;
  size?: "md" | "sm";
  tone?: "default" | "danger";
  /** Where the name appears. Defaults to below the control. */
  side?: "top" | "bottom" | "left" | "right";
  /** Set when a surrounding element already explains the control. */
  tooltip?: boolean;
  children: ReactNode;
}

/**
 * A round control for a single icon. Its name is kept on the element for
 * assistive tech and shown on hover and focus, so the icon carries the action
 * alone.
 */
export default function IconButton({
  label,
  size = "md",
  tone = "default",
  side = "bottom",
  tooltip = true,
  className,
  children,
  type = "button",
  ...rest
}: Props) {
  const button = (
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

  return tooltip ? (
    <Tooltip label={label} side={side}>
      {button}
    </Tooltip>
  ) : (
    button
  );
}
