import type { ReactNode } from "react";
import { cn } from "@/lib/format";

interface Props {
  label: string;
  hint?: ReactNode;
  error?: string | null;
  /** A labelled group of controls uses a div; a single control uses a label. */
  as?: "label" | "div";
  className?: string;
  children: ReactNode;
}

/**
 * The one form row: label, control, then its hint or error. The wrapping
 * label keeps the control's accessible name in every browser.
 */
export default function FormField({
  label,
  hint,
  error,
  as = "label",
  className,
  children,
}: Props) {
  const Wrapper = as;
  return (
    <Wrapper className={cn("field-group", className)}>
      <span className="field-label">{label}</span>
      {children}
      {hint ? <span className="field-hint">{hint}</span> : null}
      {error ? (
        <span className="form-error" role="alert">
          {error}
        </span>
      ) : null}
    </Wrapper>
  );
}
