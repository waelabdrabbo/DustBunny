import type { ReactNode } from "react";
import { cn } from "@/lib/format";

interface Props {
  /** The icon or swatch. */
  children: ReactNode;
  /** Sets the mark on a sunken tile, as file and folder rows do. */
  tile?: boolean;
  /** A larger tile for a row with two lines of copy. */
  size?: "sm" | "md";
  className?: string;
}

/** The decorative mark a list row starts with. */
export default function RowMark({
  children,
  tile = false,
  size = "sm",
  className,
}: Props) {
  return (
    <span
      className={cn(
        "row-mark",
        tile && "is-tile",
        size === "md" && "is-md",
        className,
      )}
      aria-hidden="true"
    >
      {children}
    </span>
  );
}
