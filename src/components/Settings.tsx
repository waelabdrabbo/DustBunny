import type { ReactNode } from "react";
import { cn } from "@/lib/format";

interface GroupProps {
  title: string;
  id?: string;
  footer?: ReactNode;
  children: ReactNode;
  className?: string;
  cardClassName?: string;
}

/** One titled card of preferences, as Settings and its panels draw them. */
export function SettingsGroup({
  title,
  id,
  footer,
  children,
  className,
  cardClassName,
}: GroupProps) {
  return (
    <section className={cn("settings-section", className)} id={id}>
      <div className="settings-section-head">
        <h4>{title}</h4>
      </div>
      <div className={cn("settings-group-card", cardClassName)}>{children}</div>
      {footer}
    </section>
  );
}

interface RowProps {
  title?: ReactNode;
  hint?: ReactNode;
  /** Extra notes or alerts stacked below the hint in the copy column. */
  note?: ReactNode;
  /** Leading copy block when a row uses custom read-only identity markup. */
  copy?: ReactNode;
  /** The row's control, aligned to the end. */
  children?: ReactNode;
  className?: string;
}

/** One preference: its name and hint, then the control that sets it. */
export function SettingsRow({
  title,
  hint,
  note,
  copy,
  children,
  className,
}: RowProps) {
  return (
    <div className={cn("settings-row", className)}>
      <div className="settings-row-copy">
        {copy}
        {title !== undefined ? (
          <span className="settings-row-title">{title}</span>
        ) : null}
        {hint ? <p className="field-hint">{hint}</p> : null}
        {note}
      </div>
      {children}
    </div>
  );
}
