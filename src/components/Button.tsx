import { type ComponentPropsWithRef } from "react";
import { cn } from "@/lib/format";
import { useDelayedBusy } from "@/lib/useDelayedBusy";
import Spinner from "./Spinner";

export type ButtonVariant =
  "default" | "primary" | "ghost" | "subtle" | "danger" | "danger-ghost";
export type ButtonSize = "md" | "sm";

interface Props extends ComponentPropsWithRef<"button"> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  /**
   * Blocks the action at once; the spinner and dimmed state appear only when
   * the wait is long enough to notice.
   */
  loading?: boolean;
}

/**
 * The app's action control for anything that keeps its words on screen. An
 * action whose label is implied by its icon is an `IconButton` instead.
 */
export default function Button({
  variant = "default",
  size = "md",
  loading = false,
  disabled,
  className,
  children,
  type = "button",
  onClick,
  ...rest
}: Props) {
  const showBusy = useDelayedBusy(loading);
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
      disabled={disabled || showBusy}
      aria-disabled={loading && !showBusy ? true : undefined}
      aria-busy={loading || undefined}
      onClick={(event) => {
        if (loading) {
          event.preventDefault();
          return;
        }
        onClick?.(event);
      }}
    >
      {showBusy ? <Spinner size={size === "sm" ? 13 : 14} /> : null}
      {children}
    </button>
  );
}
