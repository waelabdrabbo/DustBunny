import type { LucideIcon } from "lucide-react";
import { cn } from "@/lib/format";

interface Action {
  label: string;
  onClick: () => void;
  icon?: LucideIcon;
}

interface Props {
  icon?: LucideIcon;
  title: string;
  body?: string;
  action?: Action;
  className?: string;
}

/**
 * A quiet placeholder for a list or pane with nothing to show: one mark, one
 * line of context, one way forward.
 */
export default function EmptyState({
  icon: Icon,
  title,
  body,
  action,
  className,
}: Props) {
  const ActionIcon = action?.icon;
  return (
    <div className={cn("empty-state", className)}>
      {Icon ? (
        <span className="empty-state-mark" aria-hidden="true">
          <Icon size={19} strokeWidth={1.7} />
        </span>
      ) : null}
      <h3 className="empty-state-title">{title}</h3>
      {body ? <p className="empty-state-body">{body}</p> : null}
      {action ? (
        <button type="button" className="button small" onClick={action.onClick}>
          {ActionIcon ? <ActionIcon size={14} aria-hidden="true" /> : null}
          {action.label}
        </button>
      ) : null}
    </div>
  );
}
