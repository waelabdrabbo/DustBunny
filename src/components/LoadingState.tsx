import type { ReactNode } from "react";
import { cn } from "@/lib/format";
import Skeleton from "./Skeleton";

type Shape = "rows" | "form";

interface Props {
  label: ReactNode;
  shape?: Shape;
  rows?: number;
  density?: "comfortable" | "compact";
  className?: string;
}

const LINE_WIDTHS = ["62%", "48%", "74%", "55%"];
const SUB_WIDTHS = ["38%", "31%", "45%", "35%"];

/**
 * A pending pane drawn as the rows it is about to hold, so the layout settles
 * once instead of jumping when the content lands. The label stays in the DOM
 * for screen readers, which announce the wait the placeholders cannot show.
 */
export default function LoadingState({
  label,
  shape = "rows",
  rows = 4,
  density = "comfortable",
  className,
}: Props) {
  return (
    <div
      className={cn(
        "skeleton-block",
        density === "compact" && "is-compact",
        className,
      )}
      role="status"
    >
      <span className="sr-only">{label}</span>
      {Array.from({ length: rows }, (_, index) =>
        shape === "form" ? (
          <div className="skeleton-field" key={index}>
            <Skeleton width="32%" height={8} />
            <Skeleton className="skeleton-control" height={34} />
          </div>
        ) : (
          <div className="skeleton-row" key={index}>
            <Skeleton className="skeleton-lead" />
            <span className="skeleton-lines">
              <Skeleton width={LINE_WIDTHS[index % LINE_WIDTHS.length]} />
              <Skeleton
                width={SUB_WIDTHS[index % SUB_WIDTHS.length]}
                height={7}
              />
            </span>
          </div>
        ),
      )}
    </div>
  );
}
