import type { ReactNode } from "react";
import { cn } from "@/lib/format";

export interface SegmentedOption<T extends string> {
  value: T;
  label: ReactNode;
  icon?: ReactNode;
  /** Colours the chosen segment when picking it is destructive. */
  tone?: "danger";
  disabled?: boolean;
}

interface Props<T extends string> {
  /** The group's accessible name. */
  label: string;
  value: T;
  options: readonly SegmentedOption<T>[];
  onChange: (value: T) => void;
  /** Stretches the group and its segments across the row. */
  wide?: boolean;
  className?: string;
}

/**
 * The one exclusive choice between a few short options: a group of pressed
 * buttons, each reporting its `data-value`.
 */
export default function SegmentedControl<T extends string>({
  label,
  value,
  options,
  onChange,
  wide = false,
  className,
}: Props<T>) {
  return (
    <div
      className={cn("segmented", wide && "wide", className)}
      role="group"
      aria-label={label}
    >
      {options.map((option) => {
        const active = option.value === value;
        return (
          <button
            key={option.value}
            type="button"
            data-value={option.value}
            className={cn(active && "is-active", active && option.tone)}
            aria-pressed={active}
            disabled={option.disabled}
            onClick={() => onChange(option.value)}
          >
            {option.icon}
            {option.icon ? " " : null}
            {option.label}
          </button>
        );
      })}
    </div>
  );
}
