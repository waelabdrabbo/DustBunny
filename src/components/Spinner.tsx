import { CircleNotchIcon } from "@phosphor-icons/react";
import { cn } from "@/lib/format";

interface Props {
  size?: number;
  className?: string;
}

/** The one busy mark; it is decorative so the surrounding live text is read. */
export default function Spinner({ size = 16, className }: Props) {
  return (
    <CircleNotchIcon
      size={size}
      className={cn("spin", className)}
      aria-hidden="true"
    />
  );
}
