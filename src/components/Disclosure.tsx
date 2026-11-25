import type { ReactNode } from "react";
import { CaretDownIcon, CaretRightIcon } from "@phosphor-icons/react";
import { cn } from "@/lib/format";
import Collapse from "./Collapse";

interface ChevronProps {
  open: boolean;
  /** `leading` points at the row and turns down; `trailing` flips over. */
  placement?: "leading" | "trailing";
  /** Keeps the slot but hides the mark when there is nothing to open. */
  idle?: boolean;
  size?: number;
  className?: string;
}

/** The one open/closed mark beside an expandable row. */
export function DisclosureChevron({
  open,
  placement = "trailing",
  idle = false,
  size = 15,
  className,
}: ChevronProps) {
  const Icon = placement === "leading" ? CaretRightIcon : CaretDownIcon;
  return (
    <Icon
      size={size}
      aria-hidden="true"
      className={cn(
        "disclosure-chevron",
        placement === "leading" && "is-leading",
        open && "is-open",
        idle && "is-idle",
        className,
      )}
    />
  );
}

interface ItemProps {
  open: boolean;
  onToggle: () => void;
  /** The always-visible line inside the toggle, after the chevron. */
  summary: ReactNode;
  /** The detail revealed under the summary; omit for a row that cannot open. */
  children?: ReactNode;
  className?: string;
}

/** One entry of a disclosure list: a toggle row over its animated detail. */
export default function DisclosureItem({
  open,
  onToggle,
  summary,
  children,
  className,
}: ItemProps) {
  const expandable = children !== undefined && children !== null;
  return (
    <li className={cn("disclosure-item", open && "is-open", className)}>
      <button
        type="button"
        className="disclosure-summary"
        aria-expanded={expandable ? open : undefined}
        disabled={!expandable}
        onClick={onToggle}
      >
        <DisclosureChevron
          open={open}
          placement="leading"
          idle={!expandable}
          size={14}
        />
        {summary}
      </button>
      {expandable ? <Collapse open={open}>{children}</Collapse> : null}
    </li>
  );
}
