import type { ReactNode } from "react";
import { cn } from "@/lib/format";
import Spinner from "./Spinner";

interface Props {
  label: ReactNode;
  size?: number;
  className?: string;
}

/** A pending pane or list row: one spinner and the line that names the wait. */
export default function LoadingState({ label, size = 16, className }: Props) {
  return (
    <div className={cn("inline-loading", className)} role="status">
      <Spinner size={size} />
      {label}
    </div>
  );
}
