import type { ReactNode } from "react";
import { cn } from "@/lib/format";

interface Props {
  /** The figure, usually a formatted size. */
  value: ReactNode;
  /** A quiet line under it, e.g. a share or a kind. */
  caption?: ReactNode;
  /** `md` for a row whose figure is its main fact. */
  size?: "sm" | "md";
  className?: string;
  /** Set when a row's own accessible name already reads the figure. */
  "aria-hidden"?: boolean;
}

/** The end-aligned figure a list row closes with: value over caption. */
export default function SizeFigure({
  value,
  caption,
  size = "sm",
  className,
  "aria-hidden": ariaHidden,
}: Props) {
  return (
    <span
      className={cn("size-figure", size === "md" && "is-md", className)}
      aria-hidden={ariaHidden}
    >
      <strong>{value}</strong>
      {caption !== undefined && caption !== null ? (
        <small>{caption}</small>
      ) : null}
    </span>
  );
}
