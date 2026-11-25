import type { ReactNode } from "react";
import { cn } from "@/lib/format";

interface GroupProps {
  title: string;
  id?: string;
  children: ReactNode;
  className?: string;
  cardClassName?: string;
}

/** One titled card of preferences, as Settings and its panels draw them. */
export function SettingsGroup({
  title,
  id,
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
    </section>
  );
}

interface RowProps {
  title: ReactNode;
  hint?: ReactNode;
  /** The row's control, aligned to the end. */
  children?: ReactNode;
  className?: string;
}

/** One preference: its name and hint, then the control that sets it. */
export function SettingsRow({ title, hint, children, className }: RowProps) {
  return (
    <div className={cn("settings-row", className)}>
      <div className="settings-row-copy">
        <span className="settings-row-title">{title}</span>
        {hint ? <p className="field-hint">{hint}</p> : null}
      </div>
      {children}
    </div>
  );
}
