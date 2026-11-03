import * as TooltipPrimitive from "@radix-ui/react-tooltip";
import type { ReactNode } from "react";

interface Props {
  /** What the value is, shown above it. */
  label?: string;
  value: string;
  side?: "top" | "bottom" | "left" | "right";
  children: ReactNode;
}

/** A hint for a trigger whose full value has no room on screen. */
export default function Tooltip({
  label,
  value,
  side = "bottom",
  children,
}: Props) {
  return (
    <TooltipPrimitive.Provider delayDuration={300}>
      <TooltipPrimitive.Root>
        <TooltipPrimitive.Trigger asChild>{children}</TooltipPrimitive.Trigger>
        <TooltipPrimitive.Portal>
          <TooltipPrimitive.Content
            className="tooltip"
            side={side}
            sideOffset={8}
            collisionPadding={8}
          >
            {label ? <span className="tooltip-label">{label}</span> : null}
            <span className="tooltip-value" dir="auto">
              {value}
            </span>
          </TooltipPrimitive.Content>
        </TooltipPrimitive.Portal>
      </TooltipPrimitive.Root>
    </TooltipPrimitive.Provider>
  );
}
