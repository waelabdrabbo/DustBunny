import LoadingState from "@/components/LoadingState";
import Skeleton from "@/components/Skeleton";

const CARD_TITLE_WIDTHS = [
  "44%",
  "38%",
  "34%",
  "42%",
  "48%",
  "36%",
  "40%",
  "30%",
];

const CARD_CAPTION_WIDTHS = [
  "72%",
  "64%",
  "76%",
  "68%",
  "58%",
  "70%",
  "62%",
  "54%",
];

export function StatusProcessesSkeleton({ label }: { label: string }) {
  return (
    <>
      <div
        className="toolbar status-process-toolbar status-process-toolbar-skeleton"
        aria-hidden="true"
      >
        <Skeleton className="status-process-search" height={32} />
        <Skeleton width={196} height={30} />
      </div>
      <div className="status-process-scroll">
        <LoadingState
          className="status-process-skeleton"
          rows={8}
          density="compact"
          label={label}
        />
      </div>
    </>
  );
}

/**
 * The status grid and busiest apps panel drawn as placeholders while the
 * initial sample is collected, in the same layout so nothing shifts on arrival.
 */
export default function StatusSkeleton({ label }: { label: string }) {
  return (
    <div className="status-content status-skeleton" aria-busy="true">
      <div className="status-grid" aria-hidden="true">
        {CARD_TITLE_WIDTHS.map((titleWidth, index) => (
          <div className="status-card" key={index}>
            <div className="status-card-head">
              <Skeleton width={titleWidth} height={12} />
              <Skeleton width={56} height={22} />
            </div>
            <div className="status-card-metric">
              <Skeleton width={96} height={24} />
            </div>
            <div className="status-viz">
              <Skeleton width="100%" height={10} />
            </div>
            <Skeleton
              className="status-card-caption-skeleton"
              width={CARD_CAPTION_WIDTHS[index]}
              height={10}
            />
          </div>
        ))}
      </div>
      <section className="status-processes">
        <div className="section-heading compact" aria-hidden="true">
          <Skeleton width={112} height={16} />
          <Skeleton width={28} height={10} />
        </div>
        <div className="status-process-panel">
          <StatusProcessesSkeleton label={label} />
        </div>
      </section>
    </div>
  );
}
