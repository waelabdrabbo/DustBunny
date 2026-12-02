import type { ReactNode } from "react";
import { cn } from "@/lib/format";
import Skeleton from "./Skeleton";

interface Props {
  children: ReactNode;
  /** `band` heads a list with its own padding and rule; `inline` sits in a header. */
  variant?: "band" | "inline";
  className?: string;
}

export interface ToolbarSkeletonItem {
  width?: number | string;
  height?: number;
  flex?: boolean;
  round?: boolean;
}

interface SkeletonProps {
  start?: ToolbarSkeletonItem[];
  end?: ToolbarSkeletonItem[];
  className?: string;
}

/** The row of search, filters and actions that narrows a list. */
export default function Toolbar({
  children,
  variant = "band",
  className,
}: Props) {
  return (
    <div className={cn("toolbar", variant === "band" && "is-band", className)}>
      {children}
    </div>
  );
}

export function ToolbarSkeleton({
  start = [],
  end = [],
  className,
}: SkeletonProps) {
  return (
    <header
      className={cn("toolbar is-band toolbar-skeleton", className)}
      aria-hidden="true"
    >
      {start.map((item, index) => (
        <Skeleton
          key={`start-${index}`}
          width={item.width}
          height={item.height}
          className={cn(
            item.flex && "toolbar-skeleton-search",
            item.round && "toolbar-skeleton-icon",
          )}
        />
      ))}
      {end.length > 0 ? (
        <span className="toolbar-skeleton-end">
          {end.map((item, index) => (
            <Skeleton
              key={`end-${index}`}
              width={item.width}
              height={item.height}
              className={cn(item.round && "toolbar-skeleton-icon")}
            />
          ))}
        </span>
      ) : null}
    </header>
  );
}
