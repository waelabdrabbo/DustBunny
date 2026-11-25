import {
  useId,
  useRef,
  type ComponentPropsWithRef,
  type ReactNode,
  type RefObject,
} from "react";
import { MagnifyingGlassIcon, XIcon } from "@phosphor-icons/react";
import { cn } from "@/lib/format";
import IconButton from "./IconButton";

interface Props extends Omit<
  ComponentPropsWithRef<"input">,
  "value" | "onChange" | "size"
> {
  value: string;
  onChange: (value: string) => void;
  /** The accessible name; a placeholder is a hint, not a name. */
  label: string;
  /** The name of the clear control, shown while the field has a value. */
  clearLabel: string;
  /** `bar` is the borderless search band at the top of the search overlay. */
  variant?: "field" | "bar";
  /** Surface-specific controls after the input, e.g. a spinner or close button. */
  trailing?: ReactNode;
  containerClassName?: string;
  inputRef?: RefObject<HTMLInputElement | null>;
}

/**
 * The app's search input: one box, one icon slot, one clear affordance and one
 * focus treatment. Call sites supply the value, the placeholder and the labels;
 * they do not restyle the container.
 */
export default function SearchField({
  value,
  onChange,
  label,
  clearLabel,
  variant = "field",
  trailing,
  className,
  containerClassName,
  inputRef,
  id,
  type = "text",
  autoComplete = "off",
  spellCheck = false,
  ...rest
}: Props) {
  const generatedId = useId();
  const ownRef = useRef<HTMLInputElement>(null);
  const fieldRef = inputRef ?? ownRef;

  return (
    <div
      className={cn(
        "search-field",
        variant === "bar" && "is-bar",
        containerClassName,
      )}
      onMouseDown={(event) => {
        const target = event.target as HTMLElement;
        if (target.closest("button") || target === fieldRef.current) return;
        event.preventDefault();
        fieldRef.current?.focus();
      }}
    >
      <MagnifyingGlassIcon
        size={variant === "bar" ? 19 : 14}
        className="search-field-icon"
        aria-hidden="true"
      />
      <input
        {...rest}
        ref={fieldRef}
        id={id ?? generatedId}
        type={type}
        className={cn("search-field-input", className)}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        aria-label={label}
        autoComplete={autoComplete}
        spellCheck={spellCheck}
      />
      {value ? (
        <IconButton
          type="button"
          size="sm"
          className="search-field-clear"
          label={clearLabel}
          onClick={() => {
            onChange("");
            fieldRef.current?.focus();
          }}
        >
          <XIcon size={13} aria-hidden="true" />
        </IconButton>
      ) : null}
      {trailing}
    </div>
  );
}
