import { useEffect, useRef, type InputHTMLAttributes } from "react";
import { cn } from "@/lib/format";

interface Props extends Omit<InputHTMLAttributes<HTMLInputElement>, "type"> {
  indeterminate?: boolean;
  tone?: "accent" | "warning";
}

export default function Checkbox({
  indeterminate = false,
  tone = "accent",
  className,
  ...rest
}: Props) {
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (input.current) input.current.indeterminate = indeterminate;
  }, [indeterminate]);
  return (
    <input
      {...rest}
      ref={input}
      type="checkbox"
      className={cn("checkbox", tone === "warning" && "is-warning", className)}
    />
  );
}
