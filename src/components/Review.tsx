import type { CSSProperties, ReactNode, Ref } from "react";
import { useTranslation } from "react-i18next";
import { TrashIcon, WarningIcon } from "@phosphor-icons/react";
import { cn } from "@/lib/format";
import type { DeleteMode } from "@/lib/types";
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
  style?: CSSProperties;
}

/** One planned path: safety dot, path, optional tag, size. */
export function ReviewRow({ safety, path, tag, size, style }: ReviewRowProps) {
  return (
    <div className="review-row" style={style}>
      <span className={cn("safety-dot", safety)} aria-hidden="true" />
      {path}
      {tag}
      <span>{size}</span>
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
}

/** Trash or permanent delete, with the warning a permanent delete owes. */
export function DeleteModeField({ value, onChange }: DeleteModeFieldProps) {
  const { t } = useTranslation();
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
      {value === "permanent" ? (
        <div className="permanent-warning">
          <WarningIcon size={16} aria-hidden="true" />
          <div>
            <strong>{t("cleanup.permanentWarning")}</strong>
          </div>
        </div>
      ) : null}
    </>
  );
}
