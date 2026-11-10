import { useEffect, useState, type ReactNode } from "react";
import { cn } from "@/lib/format";

interface Props {
  open: boolean;
  className?: string;
  children: ReactNode;
}

/**
 * Disclosure region that keeps its content mounted once first opened. The
 * first opening mounts it collapsed for a frame, so it animates like every
 * later one instead of appearing at full height.
 */
export default function Collapse({ open, className, children }: Props) {
  const [mounted, setMounted] = useState(open);
  const [revealed, setRevealed] = useState(false);

  useEffect(() => {
    if (!open) {
      setRevealed(false);
      return;
    }
    if (!mounted) {
      setMounted(true);
      return;
    }
    const frame = requestAnimationFrame(() => setRevealed(true));
    return () => cancelAnimationFrame(frame);
  }, [open, mounted]);

  if (!mounted) return null;

  return (
    <div
      className={cn("motion-collapse", className)}
      data-state={open && revealed ? "open" : "closed"}
      inert={!open}
    >
      <div className="motion-collapse-inner">{children}</div>
    </div>
  );
}
