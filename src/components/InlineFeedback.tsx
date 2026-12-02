import { WarningCircleIcon, WarningIcon, XIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { holdHandlers, type FeedbackItem } from "@/lib/feedback";
import { cn } from "@/lib/format";
import FloatingCallout, {
  type CalloutAnchor,
  type CalloutPlacement,
} from "./FloatingCallout";
import IconButton from "./IconButton";
import Notice from "./Notice";
import TextButton from "./TextButton";

interface Props {
  feedback: FeedbackItem | null;
  /** Where a success floats: beside the control before the slot, or its container. */
  anchor?: CalloutAnchor;
  placement?: CalloutPlacement;
  /** The chrome the message sits in: a page head, a section, or a dialog body. */
  variant?: "page" | "section" | "dialog";
  onDismiss?: () => void;
  className?: string;
}

/**
 * The result of an action where it was taken: a success floats beside its
 * control without moving anything, a warning or an error stays in the flow
 * until it is dismissed.
 */
export default function InlineFeedback({
  feedback,
  variant = "section",
  anchor,
  placement,
  onDismiss,
  className,
}: Props) {
  const { t } = useTranslation();
  const success = feedback?.tone === "success" ? feedback : null;
  if (!feedback || success) {
    return (
      <FloatingCallout
        feedback={success}
        anchor={anchor}
        placement={placement}
        onDismiss={onDismiss}
      />
    );
  }
  const { tone } = feedback;
  const isError = tone === "error";
  return (
    <Notice
      variant="inline"
      tone={isError ? "danger" : "warning"}
      icon={isError ? WarningCircleIcon : WarningIcon}
      title={feedback.title}
      role={isError ? "alert" : "status"}
      {...holdHandlers(feedback)}
      className={cn(
        "inline-feedback",
        `is-${tone}`,
        `inline-feedback-${variant}`,
        className,
      )}
      actions={
        feedback.action || onDismiss ? (
          <>
            {feedback.action ? (
              <TextButton
                type="button"
                className="inline-feedback-action"
                onClick={feedback.action.onClick}
              >
                {feedback.action.label}
              </TextButton>
            ) : null}
            {onDismiss ? (
              <IconButton
                type="button"
                size="sm"
                className="inline-feedback-dismiss"
                label={t("common.dismiss")}
                onClick={onDismiss}
              >
                <XIcon />
              </IconButton>
            ) : null}
          </>
        ) : undefined
      }
    >
      {feedback.message ?? null}
    </Notice>
  );
}
