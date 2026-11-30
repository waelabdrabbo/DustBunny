import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useLocation } from "react-router-dom";
import { cn } from "@/lib/format";
import {
  FeedbackProvider,
  useAppFeedback,
  useFeedback,
  type FeedbackApi,
} from "@/lib/feedback";
import InlineFeedback from "@/components/InlineFeedback";

/** Each route keeps where it was scrolled to, like its own window would. */
const scrollPositions = new Map<string, number>();

interface Props {
  className?: string;
  header?: ReactNode;
  footer?: ReactNode;
  /**
   * `scroll` gives the page one body scroller under a fixed header. `fill`
   * removes the body scroller so the page's own panes own the scrollbars.
   */
  mode?: "scroll" | "fill";
  /**
   * The page's own slot, for a page component that defines its mutations
   * beside this frame.
   */
  feedback?: FeedbackApi;
  children: ReactNode;
}

/**
 * Desktop page frame: a fixed header over a body that ends in the optional
 * footer, which sits at the bottom of the window when the content is short.
 */
export default function Page({ feedback, ...props }: Props) {
  return (
    <FeedbackProvider value={feedback}>
      <PageFrame {...props} />
    </FeedbackProvider>
  );
}

function PageFrame({
  className,
  header,
  footer,
  mode = "scroll",
  children,
}: Props) {
  const appFeedback = useAppFeedback();
  const pageFeedback = useFeedback();
  const location = useLocation();
  const scrollRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const [scrolled, setScrolled] = useState(false);
  const [hasMore, setHasMore] = useState(false);

  const syncScrollEdges = useCallback(() => {
    const scroller = scrollRef.current;
    if (!scroller || mode !== "scroll") {
      setScrolled(false);
      setHasMore(false);
      return;
    }
    const { scrollTop, clientHeight, scrollHeight } = scroller;
    const nextScrolled = scrollTop > 0;
    const nextHasMore = scrollTop + clientHeight < scrollHeight - 1;
    setScrolled((current) =>
      current === nextScrolled ? current : nextScrolled,
    );
    setHasMore((current) => (current === nextHasMore ? current : nextHasMore));
  }, [mode]);

  useEffect(() => {
    const scroller = scrollRef.current;
    if (!scroller) return;
    const saved = scrollPositions.get(location.pathname) ?? 0;
    scroller.scrollTop = saved;
    scroller.scrollLeft = 0;
    syncScrollEdges();
  }, [location.pathname, mode, syncScrollEdges]);

  useEffect(() => {
    if (mode !== "scroll" || typeof ResizeObserver === "undefined") return;
    const scroller = scrollRef.current;
    const body = bodyRef.current;
    if (!scroller) return;
    const observer = new ResizeObserver(syncScrollEdges);
    observer.observe(scroller);
    if (body) observer.observe(body);
    return () => observer.disconnect();
  }, [mode, syncScrollEdges]);

  useEffect(() => {
    if (!location.hash) return;
    const id = decodeURIComponent(location.hash.slice(1));
    document.getElementById(id)?.scrollIntoView({ block: "start" });
  }, [location.hash, location.pathname]);

  return (
    <div
      className={cn(
        "page",
        `page-mode-${mode}`,
        footer ? "page-has-footer" : null,
        className,
      )}
      data-scrolled={scrolled}
      data-has-more={hasMore}
    >
      {header}
      <div className="page-main">
        <div className="page-feedback-layer">
          <InlineFeedback
            variant="page"
            className="page-feedback"
            feedback={appFeedback.feedback}
            onDismiss={appFeedback.dismiss}
          />
          <InlineFeedback
            variant="page"
            className="page-feedback"
            feedback={pageFeedback.feedback}
            onDismiss={pageFeedback.dismiss}
          />
        </div>
        <div
          className="page-scroll"
          ref={scrollRef}
          onScroll={(event) => {
            if (mode !== "scroll") return;
            scrollPositions.set(
              location.pathname,
              event.currentTarget.scrollTop,
            );
            syncScrollEdges();
          }}
        >
          <div className="page-body" ref={bodyRef}>
            {children}
            {footer}
          </div>
        </div>
      </div>
    </div>
  );
}
