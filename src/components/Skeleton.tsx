import { cn } from "@/lib/format";

interface Props {
  width?: number | string;
  height?: number;
  className?: string;
}

/** One placeholder bar, sized by its caller to stand in for the text it replaces. */
export default function Skeleton({ width, height, className }: Props) {
  return (
    <span
      className={cn("skeleton", className)}
      style={{ inlineSize: width, blockSize: height }}
      aria-hidden="true"
    />
  );
}
