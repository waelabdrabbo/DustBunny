import type { ComponentPropsWithRef, ReactNode } from "react";
import { cn } from "@/lib/format";
import FormField from "./FormField";

interface Props extends Omit<ComponentPropsWithRef<"input">, "size"> {
  label: string;
  hint?: ReactNode;
  error?: string | null;
  /** Keeps the value LTR and asks for a numeric keypad. */
  numeric?: boolean;
  /** Trailing control beside the input inside the same form row. */
  action?: ReactNode;
  /** Uses the label only as `aria-label`, for inline fields without a stack. */
  hideLabel?: boolean;
  /** Extra class on the input, for a one-off width or tone. */
  className?: string;
  /** Extra class on the form row, e.g. a narrow column. */
  fieldClassName?: string;
}

/**
 * The app's one-line form input: the shared field skin inside the shared form
 * row, so every label, hint and error stacks the same way.
 */
export default function TextField({
  label,
  hint,
  error,
  numeric = false,
  action,
  hideLabel = false,
  className,
  fieldClassName,
  type = "text",
  dir,
  inputMode,
  ...rest
}: Props) {
  const input = (
    <input
      {...rest}
      type={type}
      dir={numeric ? "ltr" : dir}
      inputMode={numeric ? "numeric" : inputMode}
      aria-label={hideLabel ? label : rest["aria-label"]}
      className={cn("field", className)}
    />
  );

  const control = action ? (
    <div className="field-with-action">
      {input}
      {action}
    </div>
  ) : (
    input
  );

  if (hideLabel) return control;

  return (
    <FormField
      label={label}
      hint={hint}
      error={error}
      className={fieldClassName}
    >
      {control}
    </FormField>
  );
}
