import LoadingState from "@/components/LoadingState";
import Skeleton from "@/components/Skeleton";

const CATEGORY_WIDTHS = ["58%", "44%", "66%", "50%", "62%", "40%"];

/**
 * The overview's rail and ledger drawn as placeholders while the system is
 * read, in the same grid the loaded page uses so nothing moves when it lands.
 */
export default function DebloatSkeleton({ label }: { label: string }) {
  return (
    <div className="debloat-workspace debloat-skeleton">
      <div className="debloat-layout">
        <div className="rail-panel debloat-rail" aria-hidden="true">
          <div className="debloat-skeleton-head">
            <Skeleton width="42%" height={8} />
            <Skeleton width="28%" height={20} />
            <Skeleton height={6} />
          </div>
          <div className="debloat-rail-list">
            {CATEGORY_WIDTHS.map((width, index) => (
              <div className="debloat-skeleton-category" key={index}>
                <Skeleton width={width} />
                <Skeleton height={4} />
              </div>
            ))}
          </div>
        </div>
        <section className="debloat-ledger">
          <div className="debloat-ledger-head" aria-hidden="true">
            <Skeleton className="debloat-skeleton-toolbar" height={32} />
          </div>
          <LoadingState label={label} rows={7} />
        </section>
      </div>
    </div>
  );
}
