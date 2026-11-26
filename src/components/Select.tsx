import * as SelectPrimitive from "@radix-ui/react-select";
import {
  CaretDownIcon,
  CheckIcon,
  type Icon as PhosphorIcon,
} from "@phosphor-icons/react";
import { cn } from "@/lib/format";

export interface SelectOption {
  value: string;
  label: string;
}

interface Props {
  value: string;
  onValueChange: (value: string) => void;
  options: SelectOption[];
  id?: string;
  className?: string;
  disabled?: boolean;
  placeholder?: string;
  /** A glyph before the value that stands in for a visible field label. */
  icon?: PhosphorIcon;
  "aria-label"?: string;
  "aria-labelledby"?: string;
}

/** The app's listbox: Radix Select under the same field skin as the text inputs. */
export default function Select({
  value,
  onValueChange,
  options,
  id,
  className,
  disabled,
  placeholder,
  icon: Icon,
  "aria-label": ariaLabel,
  "aria-labelledby": ariaLabelledBy,
}: Props) {
  return (
    <SelectPrimitive.Root
      value={value}
      onValueChange={onValueChange}
      disabled={disabled}
    >
      <SelectPrimitive.Trigger
        id={id}
        className={cn("select select-trigger", className)}
        aria-label={ariaLabel}
        aria-labelledby={ariaLabelledBy}
      >
        {Icon ? (
          <Icon size={14} className="select-trigger-lead" aria-hidden="true" />
        ) : null}
        <SelectPrimitive.Value
          className="select-trigger-value"
          placeholder={placeholder}
        />
        <SelectPrimitive.Icon asChild>
          <CaretDownIcon size={14} className="select-trigger-icon" />
        </SelectPrimitive.Icon>
      </SelectPrimitive.Trigger>
      <SelectPrimitive.Portal>
        <SelectPrimitive.Content
          className="select-content"
          position="popper"
          sideOffset={6}
          align="start"
        >
          <SelectPrimitive.Viewport className="select-viewport">
            {options.map((option) => (
              <SelectPrimitive.Item
                key={option.value}
                value={option.value}
                className="select-item"
              >
                <SelectPrimitive.ItemText>
                  {option.label}
                </SelectPrimitive.ItemText>
                <SelectPrimitive.ItemIndicator className="select-item-indicator">
                  <CheckIcon size={13} aria-hidden="true" />
                </SelectPrimitive.ItemIndicator>
              </SelectPrimitive.Item>
            ))}
          </SelectPrimitive.Viewport>
        </SelectPrimitive.Content>
      </SelectPrimitive.Portal>
    </SelectPrimitive.Root>
  );
}
