import { useId, type ReactNode } from "react";
import type { Icon as PhosphorIcon } from "@phosphor-icons/react";
import { cn } from "@/lib/format";

export type NoticeTone = "warning" | "positive" | "neutral";

interface Props {
  /** `banner` heads a page, `inline` sits in a section, `note` is a quiet line. */
  variant?: "banner" | "inline" | "note";
  tone?: NoticeTone;
  icon?: PhosphorIcon;
  title?: string;
  children: ReactNode;
  /** Trailing controls, right-aligned on banner and inline. */
  actions?: ReactNode;
  className?: string;
}

/**
 * The one notice surface: a mark, optional title, one line of context and its
 * actions. Tone carries meaning; the variant carries the chrome.
 */
export default function Notice({
  variant = "inline",
  tone = "neutral",
  icon: Icon,
  title,
  children,
  actions,
  className,
}: Props) {
  const generatedId = useId();
  const titleId = title ? `${generatedId}-title` : undefined;
  const markSize = variant === "banner" ? 18 : 14;

  return (
    <section
      className={cn("notice", `notice-${variant}`, `is-${tone}`, className)}
      aria-labelledby={titleId}
    >
      {Icon ? (
        <span className="notice-icon" aria-hidden="true">
          <Icon size={markSize} />
        </span>
      ) : null}
      <div className="notice-copy">
        {title ? (
          <h2 id={titleId} className="notice-title">
            {title}
          </h2>
        ) : null}
        <p className="notice-body">{children}</p>
      </div>
      {actions ? <div className="notice-actions">{actions}</div> : null}
    </section>
  );
}
