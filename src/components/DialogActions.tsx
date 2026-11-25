import type { ReactNode } from "react";
import { cn } from "@/lib/format";

interface Props {
  className?: string;
  children: ReactNode;
}

/** The closing button row of a dialog: secondary first, the commit last. */
export default function DialogActions({ className, children }: Props) {
  return <div className={cn("dialog-actions", className)}>{children}</div>;
}
