import { useEffect, useRef, useState, type ReactNode } from "react";
import { useLocation } from "react-router-dom";
import { cn } from "@/lib/format";

/** Each route keeps where it was scrolled to, like its own window would. */
const scrollPositions = new Map<string, number>();

interface Props {
  className?: string;
  header?: ReactNode;
  /**
   * `scroll` gives the page one body scroller under a fixed header. `fill`
   * removes the body scroller so the page's own panes own the scrollbars.
   */
  mode?: "scroll" | "fill";
  children: ReactNode;
}

/**
 * Desktop page frame: a header that stays on screen and a body that scrolls
 * below it. Every route shares this so the header never leaves the window.
 */
export default function Page({
  className,
  header,
  mode = "scroll",
  children,
}: Props) {
  const location = useLocation();
  const scrollRef = useRef<HTMLDivElement>(null);
  const [scrolled, setScrolled] = useState(false);

  useEffect(() => {
    const scroller = scrollRef.current;
    if (!scroller) return;
    const saved = scrollPositions.get(location.pathname) ?? 0;
    scroller.scrollTop = saved;
    scroller.scrollLeft = 0;
    setScrolled(saved > 0);
  }, [location.pathname, mode]);

  useEffect(() => {
    if (!location.hash) return;
    const id = decodeURIComponent(location.hash.slice(1));
    document.getElementById(id)?.scrollIntoView({ block: "start" });
  }, [location.hash, location.pathname]);

  return (
    <div
      className={cn("page", `page-mode-${mode}`, className)}
      data-scrolled={scrolled}
    >
      {header}
      <div
        className="page-scroll"
        ref={scrollRef}
        onScroll={(event) => {
          if (mode !== "scroll") return;
          const { scrollTop } = event.currentTarget;
          scrollPositions.set(location.pathname, scrollTop);
          const next = scrollTop > 0;
          setScrolled((current) => (current === next ? current : next));
        }}
      >
        <div className="page-body">{children}</div>
      </div>
    </div>
  );
}
