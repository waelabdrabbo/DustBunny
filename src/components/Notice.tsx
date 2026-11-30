import { useId, type HTMLAttributes, type ReactNode } from "react";
import type { Icon as PhosphorIcon } from "@phosphor-icons/react";
import { cn } from "@/lib/format";
import Tooltip from "./Tooltip";

export type NoticeTone = "warning" | "positive" | "neutral" | "danger";

interface Props {
  /** `banner` heads a page, `inline` sits in a section, `note` is a quiet line. */
  variant?: "banner" | "inline" | "note";
  tone?: NoticeTone;
  icon?: PhosphorIcon;
  title?: string;
  /** Detail shown in a tooltip on the title instead of a line of its own. */
  hint?: string;
  children?: ReactNode;
  /** Trailing controls, right-aligned on banner and inline. */
  actions?: ReactNode;
  role?: "status" | "alert";
  className?: string;
  onPointerEnter?: HTMLAttributes<HTMLElement>["onPointerEnter"];
  onPointerLeave?: HTMLAttributes<HTMLElement>["onPointerLeave"];
  onFocus?: HTMLAttributes<HTMLElement>["onFocus"];
  onBlur?: HTMLAttributes<HTMLElement>["onBlur"];
}

/**
 * The one notice surface: a mark, optional title, one line of context (or a
 * title hint) and its actions. Tone carries meaning; the variant carries the
 * chrome.
 */
export default function Notice({
  variant = "inline",
  tone = "neutral",
  icon: Icon,
  title,
  hint,
  children,
  actions,
  role,
  className,
  ...handlers
}: Props) {
  const generatedId = useId();
  const titleId = title ? `${generatedId}-title` : undefined;
  const markSize = variant === "banner" ? 18 : 14;

  return (
    <section
      className={cn("notice", `notice-${variant}`, `is-${tone}`, className)}
      aria-labelledby={titleId}
      role={role}
      {...handlers}
    >
      {Icon ? (
        <span className="notice-icon" aria-hidden="true">
          <Icon size={markSize} />
        </span>
      ) : null}
      <div className="notice-copy">
        {title ? (
          <Tooltip hint={hint}>
            <h2
              id={titleId}
              className={cn("notice-title", hint && "has-hint")}
              tabIndex={hint ? 0 : undefined}
            >
              {title}
            </h2>
          </Tooltip>
        ) : null}
        {children ? <p className="notice-body">{children}</p> : null}
      </div>
      {actions ? <div className="notice-actions">{actions}</div> : null}
    </section>
  );
}
