import * as TooltipPrimitive from "@radix-ui/react-tooltip";
import { createContext, useContext, type ReactNode } from "react";

interface Props {
  /** What the value is, shown above it. */
  label?: string;
  /** A path or value, shown in the mono face. */
  value?: string;
  /** A sentence hint, shown in the body face. */
  hint?: string;
  side?: "top" | "bottom" | "left" | "right";
  children: ReactNode;
}

const inProviderContext = createContext(false);

/** Shares one open timer across every hint in the app. */
export function TooltipProvider({ children }: { children: ReactNode }) {
  return (
    <inProviderContext.Provider value={true}>
      <TooltipPrimitive.Provider delayDuration={300} disableHoverableContent>
        {children}
      </TooltipPrimitive.Provider>
    </inProviderContext.Provider>
  );
}

/** A hint for a trigger whose full text has no room on screen. */
export default function Tooltip({
  label,
  value,
  hint,
  side = "bottom",
  children,
}: Props) {
  const inProvider = useContext(inProviderContext);
  if (!label && !value && !hint) return <>{children}</>;

  const tooltip = (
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
          {value ? (
            <span className="tooltip-value" dir="auto">
              {value}
            </span>
          ) : null}
          {hint ? (
            <span className="tooltip-hint" dir="auto">
              {hint}
            </span>
          ) : null}
        </TooltipPrimitive.Content>
      </TooltipPrimitive.Portal>
    </TooltipPrimitive.Root>
  );

  return inProvider ? (
    tooltip
  ) : (
    <TooltipPrimitive.Provider delayDuration={300} disableHoverableContent>
      {tooltip}
    </TooltipPrimitive.Provider>
  );
}
