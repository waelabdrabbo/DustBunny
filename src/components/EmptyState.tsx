import type { ReactNode } from "react";
import type { Icon as PhosphorIcon } from "@phosphor-icons/react";
import { cn } from "@/lib/format";
import Button from "./Button";
import TextButton from "./TextButton";

interface Action {
  label: string;
  onClick: () => void;
  icon?: PhosphorIcon;
  /** A page-level empty state carries the page's main action. */
  primary?: boolean;
  disabled?: boolean;
}

interface Props {
  icon?: PhosphorIcon;
  illustration?: ReactNode;
  title: string;
  body?: string;
  /** The technical message under a human body, e.g. a command error. */
  detail?: string;
  action?: Action;
  /** A quieter way out beside the main action. */
  secondaryAction?: { label: string; onClick: () => void };
  /** Heading level for the document outline; pages sit under their own h1. */
  level?: 2 | 3;
  size?: "default" | "large";
  className?: string;
}

/**
 * A quiet placeholder for a list or pane with nothing to show: one mark, one
 * line of context, one way forward.
 */
export default function EmptyState({
  icon: Icon,
  illustration,
  title,
  body,
  detail,
  action,
  secondaryAction,
  level,
  size = "default",
  className,
}: Props) {
  const ActionIcon = action?.icon;
  const resolvedLevel = level ?? (size === "large" ? 2 : 3);
  const Heading = resolvedLevel === 2 ? "h2" : "h3";
  return (
    <div
      className={cn("empty-state", size === "large" && "is-large", className)}
    >
      {illustration ? (
        <span className="empty-state-illustration" aria-hidden="true">
          {illustration}
        </span>
      ) : Icon ? (
        <span className="empty-state-mark" aria-hidden="true">
          <Icon size={19} />
        </span>
      ) : null}
      <Heading className="empty-state-title">{title}</Heading>
      {body ? <p className="empty-state-body">{body}</p> : null}
      {detail ? <p className="empty-state-detail">{detail}</p> : null}
      {action || secondaryAction ? (
        <div className="empty-state-actions">
          {action ? (
            <Button
              variant={action.primary ? "primary" : "default"}
              size={action.primary ? "md" : "sm"}
              disabled={action.disabled}
              icon={
                ActionIcon ? (
                  <ActionIcon size={14} aria-hidden="true" />
                ) : undefined
              }
              onClick={action.onClick}
            >
              {action.label}
            </Button>
          ) : null}
          {secondaryAction ? (
            <TextButton type="button" onClick={secondaryAction.onClick}>
              {secondaryAction.label}
            </TextButton>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
