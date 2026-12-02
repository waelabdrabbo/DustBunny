import { useTranslation } from "react-i18next";
import {
  CheckCircleIcon,
  WarningCircleIcon,
  WarningIcon,
  XIcon,
} from "@phosphor-icons/react";
import { holdHandlers, type FeedbackItem } from "@/lib/feedback";
import { cn } from "@/lib/format";
import FloatingCallout from "./FloatingCallout";
import IconButton from "./IconButton";
import TextButton from "./TextButton";

interface Props {
  feedback: FeedbackItem | null;
  onDismiss?: () => void;
  className?: string;
}

/**
 * The result of an action on one row, drawn as the row's own second line so
 * the outcome stays with the item it concerns.
 */
export default function RowFeedback({ feedback, onDismiss, className }: Props) {
  const { t } = useTranslation();
  const success = feedback?.tone === "success" ? feedback : null;
  if (!feedback || success) {
    return (
      <FloatingCallout
        feedback={success}
        anchor="previous"
        scope="anchor"
        onDismiss={onDismiss}
      />
    );
  }
  const { tone } = feedback;
  const isError = tone === "error";
  const Mark = isError
    ? WarningCircleIcon
    : tone === "warning"
      ? WarningIcon
      : CheckCircleIcon;
  return (
    <div
      className={cn("row-feedback", `is-${tone}`, className)}
      role={isError ? "alert" : "status"}
      {...holdHandlers(feedback)}
    >
      <Mark size={13} aria-hidden="true" className="row-feedback-mark" />
      <span className="row-feedback-text">
        {feedback.title ? (
          <>
            <strong>{feedback.title}</strong>{" "}
          </>
        ) : null}
        {feedback.message}
      </span>
      {feedback.action ? (
        <TextButton
          type="button"
          className="row-feedback-action"
          onClick={feedback.action.onClick}
        >
          {feedback.action.label}
        </TextButton>
      ) : null}
      {onDismiss ? (
        <IconButton
          type="button"
          size="sm"
          label={t("common.dismiss")}
          onClick={onDismiss}
        >
          <XIcon />
        </IconButton>
      ) : null}
    </div>
  );
}
