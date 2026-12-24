import type { CSSProperties, ReactNode, Ref } from "react";
import { useTranslation } from "react-i18next";
import { TrashIcon, WarningIcon, XIcon } from "@phosphor-icons/react";
import {
  cn,
  compactPath,
  formatBytes,
  formatCount,
  parentPath,
  shortName,
} from "@/lib/format";
import type { CleanupProgressEvent } from "@/lib/api";
import type { DeleteMode } from "@/lib/types";
import CleanupProgress, { isCleanupProgressActive } from "./CleanupProgress";
import IconButton from "./IconButton";
import RetryAction from "./RetryAction";
import SegmentedControl from "./SegmentedControl";
import Tooltip from "./Tooltip";

/** The plan's one-line promise: what goes, how much, and where it goes. */
export function ReviewLedger({ children }: { children: ReactNode }) {
  return (
    <p className="review-ledger">
      <span>{children}</span>
    </p>
  );
}

interface ReviewSummaryProps {
  visual?: ReactNode;
  title: ReactNode;
  subtitle?: ReactNode;
  trailingLabel?: ReactNode;
  trailingValue?: ReactNode;
  trailingMeta?: ReactNode;
  className?: string;
}

/** Leading identity and trailing total/location band above a review list. */
export function ReviewSummary({
  visual,
  title,
  subtitle,
  trailingLabel,
  trailingValue,
  trailingMeta,
  className,
}: ReviewSummaryProps) {
  const hasTrailing =
    trailingLabel !== undefined ||
    trailingValue !== undefined ||
    trailingMeta !== undefined;
  return (
    <div className={cn("review-summary", className)}>
      <div className="review-summary-lead">
        {visual}
        <div className="review-summary-copy">
          <strong className="review-summary-title">{title}</strong>
          {subtitle ? (
            <small className="review-summary-subtitle">{subtitle}</small>
          ) : null}
        </div>
      </div>
      {hasTrailing ? (
        <div className="review-summary-trail">
          {trailingLabel ? (
            <span className="field-label">{trailingLabel}</span>
          ) : null}
          {trailingValue ? (
            <strong className="review-summary-value">{trailingValue}</strong>
          ) : null}
          {trailingMeta ? (
            <small className="review-summary-meta">{trailingMeta}</small>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

/** Neutral trash or danger warning badge for a ReviewSummary's visual slot. */
export function ReviewSummaryIcon({ mode }: { mode: DeleteMode }) {
  const danger = mode === "permanent";
  return (
    <span
      className={cn("review-summary-icon", danger && "is-danger")}
      aria-hidden="true"
    >
      {danger ? <WarningIcon size={18} /> : <TrashIcon size={18} />}
    </span>
  );
}

export interface ReviewSummaryItem {
  path: string;
  display?: string;
  safety?: string;
  size?: string;
}

/** Shared summary card for file and cleanup review dialogs. */
export function ReviewItemsSummary({
  items,
  totalBytes,
  mode,
  destination: destinationLabel,
  locale,
}: {
  items: readonly ReviewSummaryItem[];
  totalBytes?: number;
  mode: DeleteMode;
  /** Replaces the Trash or permanent label for items that are not files. */
  destination?: string;
  locale: string;
}) {
  const { t } = useTranslation();
  if (items.length === 0) return null;

  const destination =
    destinationLabel ??
    (mode === "permanent"
      ? t("cleanup.deletePermanently")
      : t("cleanup.moveToTrash"));
  const hasSize =
    (totalBytes ?? 0) > 0 || items.some((item) => Boolean(item.size));
  const formattedTotal =
    totalBytes !== undefined && hasSize
      ? formatBytes(totalBytes, locale)
      : undefined;

  if (items.length === 1) {
    const single = items[0]!;
    const parent = parentPath(single.path);
    const singleName =
      !single.display && parent ? shortName(single.path) : null;
    return (
      <ReviewSummary
        visual={<ReviewSummaryIcon mode={mode} />}
        title={
          singleName ? (
            <span dir="auto">{singleName}</span>
          ) : (
            t("cleanup.reviewItemCount", {
              count: 1,
              formatted: formatCount(1, locale),
            })
          )
        }
        subtitle={
          parent ? <span dir="ltr">{compactPath(parent, 44)}</span> : undefined
        }
        trailingValue={single.size || formattedTotal}
        trailingMeta={destination}
      />
    );
  }

  const reviewCount = items.filter(
    (item) => item.safety && item.safety !== "safe",
  ).length;
  return (
    <ReviewSummary
      visual={<ReviewSummaryIcon mode={mode} />}
      title={t("cleanup.reviewItemCount", {
        count: items.length,
        formatted: formatCount(items.length, locale),
      })}
      subtitle={
        reviewCount > 0
          ? t("cleanup.reviewNeedsReview", {
              count: reviewCount,
              formatted: formatCount(reviewCount, locale),
            })
          : t("cleanup.reviewAllSafe")
      }
      trailingValue={formattedTotal}
      trailingMeta={destination}
    />
  );
}

interface ReviewListProps {
  children: ReactNode;
  className?: string;
  ref?: Ref<HTMLDivElement>;
}

/** The scrolling box of paths a plan will touch. */
export function ReviewList({ children, className, ref }: ReviewListProps) {
  return (
    <div className={cn("review-list", className)} ref={ref}>
      {children}
    </div>
  );
}

interface ReviewRowProps {
  /** The safety class drawn as the row's leading dot. */
  safety: string;
  path: ReactNode;
  /** A short tag between the path and the size, e.g. a kind or badge. */
  tag?: ReactNode;
  size: string;
  onRemove?: () => void;
  removeLabel?: string;
  removeDisabled?: boolean;
  style?: CSSProperties;
}

/** One planned path: safety dot, path, optional tag, size, optional remove action. */
export function ReviewRow({
  safety,
  path,
  tag,
  size,
  onRemove,
  removeLabel,
  removeDisabled = false,
  style,
}: ReviewRowProps) {
  const { t } = useTranslation();
  return (
    <div className="review-row" style={style}>
      <span className={cn("safety-dot", safety)} aria-hidden="true" />
      {path}
      {tag}
      <span className="review-row-size">{size}</span>
      {onRemove ? (
        <IconButton
          type="button"
          size="sm"
          className="review-row-remove"
          onClick={onRemove}
          label={removeLabel ?? t("cleanup.removeFromReview")}
          disabled={removeDisabled}
        >
          <XIcon size={13} />
        </IconButton>
      ) : null}
    </div>
  );
}

interface ReviewPathProps {
  path: string;
  /** Shown in place of the full path, e.g. a compacted form. */
  display?: string;
  /** A sentence about the path; without it the tooltip shows the full path. */
  hint?: string;
  /** Pass false inside a clickable row where a focusable tooltip trigger would clash. */
  tooltip?: boolean;
  className?: string;
}

/** A focusable left-to-right path whose tooltip carries the full value. */
export function ReviewPath({
  path,
  display,
  hint,
  tooltip = true,
  className,
}: ReviewPathProps) {
  if (!tooltip) {
    return (
      <span className={cn("review-path", className)} dir="ltr">
        {display ?? path}
      </span>
    );
  }
  return (
    <Tooltip {...(hint ? { hint } : { value: path })}>
      <span className={cn("review-path", className)} dir="ltr" tabIndex={0}>
        {display ?? path}
      </span>
    </Tooltip>
  );
}

/** One caution the plan raised. */
export function ReviewWarning({ children }: { children: ReactNode }) {
  return (
    <p className="review-warning">
      <WarningIcon size={14} aria-hidden="true" /> {children}
    </p>
  );
}

interface ReviewErrorProps {
  message: string;
  detail: string;
  onRetry: () => void;
}

/** A plan that could not be built, with its cause and a retry. */
export function ReviewError({ message, detail, onRetry }: ReviewErrorProps) {
  const { t } = useTranslation();
  return (
    <div className="review-error" role="alert">
      <p className="form-error">{message}</p>
      <small>{detail}</small>
      <RetryAction label={t("common.retry")} onClick={onRetry} />
    </div>
  );
}

interface DeleteModeFieldProps {
  value: DeleteMode;
  onChange: (value: DeleteMode) => void;
  progress?: CleanupProgressEvent | null;
  error?: string | null;
}

/**
 * Trash or permanent delete, above one status line that always holds its
 * place: what the chosen method means, the running progress, or the error
 * that stopped it. Switching methods or starting a delete never moves the
 * switch.
 */
export function DeleteModeField({
  value,
  onChange,
  progress = null,
  error = null,
}: DeleteModeFieldProps) {
  const { t } = useTranslation();
  const running = isCleanupProgressActive(progress);
  const danger = Boolean(error) || (!running && value === "permanent");
  return (
    <>
      <div className="delete-mode-field">
        <span className="field-label">{t("cleanup.mode")}</span>
        <SegmentedControl
          label={t("cleanup.mode")}
          value={value}
          onChange={onChange}
          wide
          options={[
            {
              value: "trash",
              icon: <TrashIcon size={13} aria-hidden="true" />,
              label: t("cleanup.moveToTrash"),
            },
            {
              value: "permanent",
              tone: "danger",
              label: t("cleanup.deletePermanently"),
            },
          ]}
        />
      </div>
      <div className={cn("delete-mode-note", danger && "is-danger")}>
        {error ? (
          <p className="delete-mode-note-text" role="alert">
            <WarningIcon size={16} aria-hidden="true" />
            <span>{error}</span>
          </p>
        ) : running ? (
          <CleanupProgress progress={progress} />
        ) : (
          <p className="delete-mode-note-text">
            {value === "permanent" ? (
              <WarningIcon size={16} aria-hidden="true" />
            ) : (
              <TrashIcon size={16} aria-hidden="true" />
            )}
            <span>
              {value === "permanent"
                ? t("cleanup.permanentWarning")
                : t("cleanup.trashNote")}
            </span>
          </p>
        )}
      </div>
    </>
  );
}
