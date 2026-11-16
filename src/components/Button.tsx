import {
  cloneElement,
  isValidElement,
  type ComponentPropsWithRef,
  type ReactNode,
} from "react";
import { cn } from "@/lib/format";
import Spinner from "./Spinner";

export type ButtonVariant =
  "default" | "primary" | "ghost" | "subtle" | "danger" | "danger-ghost";
export type ButtonSize = "md" | "sm";

interface Props extends ComponentPropsWithRef<"button"> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  /** Leading icon, replaced by the spinner while `loading`. */
  icon?: ReactNode;
  loading?: boolean;
}

/**
 * The app's action control. Variants pick an existing button skin; nothing
 * here introduces a new shape, so every surface keeps the shared metrics.
 */
export default function Button({
  variant = "default",
  size = "md",
  icon,
  loading = false,
  disabled,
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
        "button",
        variant !== "default" && variant,
        size === "sm" && "small",
        className,
      )}
      disabled={disabled || loading}
      aria-busy={loading || undefined}
    >
      {loading ? (
        <Spinner size={size === "sm" ? 13 : 14} />
      ) : isValidElement<{ size?: number }>(icon) ? (
        cloneElement(icon, { size: size === "sm" ? 13 : 14 })
      ) : (
        icon
      )}
      {children}
    </button>
  );
}
