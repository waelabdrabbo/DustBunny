import * as TooltipPrimitive from "@radix-ui/react-tooltip";
import {
  createContext,
  useContext,
  useRef,
  useState,
  type ReactNode,
} from "react";

interface Props {
  /** What the value is, shown above it. */
  label?: string;
  /** A path or value, shown in the mono face. */
  value?: string;
  /** A sentence hint, shown in the body face. */
  hint?: string;
  /** Structured content, such as a legend, shown in place of a sentence. */
  content?: ReactNode;
  side?: "top" | "bottom" | "left" | "right";
  children: ReactNode;
}

const inProviderContext = createContext(false);

/**
 * A value-only hint repeats what its trigger already shows unless the trigger
 * shortens it (a compacted path) or clips it (an ellipsis).
 */
function showsWholeValue(trigger: HTMLElement | null, value: string): boolean {
  if (!trigger) return false;
  const text = (trigger.textContent ?? "")
    .replace(/[\u2066-\u2069]/g, "")
    .trim();
  return (
    text === value.trim() && trigger.scrollWidth <= trigger.clientWidth + 1
  );
}

/**
 * Focus alone opens a hint only when the keyboard moved it there. A menu or
 * dialog hands focus back to its opener on close, and that restore is not a
 * request to read the opener's name.
 */
function focusedWithoutNavigation(trigger: HTMLElement | null): boolean {
  return (
    !!trigger &&
    document.activeElement === trigger &&
    !trigger.matches(":hover") &&
    document.documentElement.dataset.input === "pointer"
  );
}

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
  content,
  side = "bottom",
  children,
}: Props) {
  const inProvider = useContext(inProviderContext);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  if (!label && !value && !hint && !content) return <>{children}</>;

  const valueOnly = Boolean(value) && !label && !hint && !content;
  const tooltip = (
    <TooltipPrimitive.Root
      open={open}
      onOpenChange={(next) => {
        if (
          next &&
          valueOnly &&
          showsWholeValue(triggerRef.current, value ?? "")
        ) {
          return;
        }
        if (next && focusedWithoutNavigation(triggerRef.current)) return;
        setOpen(next);
      }}
    >
      <TooltipPrimitive.Trigger asChild ref={triggerRef}>
        {children}
      </TooltipPrimitive.Trigger>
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
          {content ?? null}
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
