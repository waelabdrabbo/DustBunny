import { useQuery } from "@tanstack/react-query";
import { api, isTauri } from "@/lib/api";
import { cn } from "@/lib/format";

interface Props {
  path: string | null;
  name: string;
  size?: "sm" | "lg";
}

export default function ProcessIcon({ path, name, size = "sm" }: Props) {
  const px = size === "lg" ? 64 : 44;
  const { data: src } = useQuery({
    queryKey: ["statusAppIcon", path, px],
    queryFn: () => api.systemStatusAppIcon(path!, px),
    enabled: isTauri() && Boolean(path),
    staleTime: Infinity,
    gcTime: 30 * 60_000,
    retry: false,
  });

  if (src) {
    return (
      <img
        src={src}
        alt=""
        aria-hidden="true"
        draggable={false}
        className={cn("status-process-icon", `is-${size}`)}
      />
    );
  }

  const initial = name.trim().charAt(0).toUpperCase() || "?";
  return (
    <span
      className={cn("status-process-icon", "is-fallback", `is-${size}`)}
      aria-hidden="true"
    >
      {initial}
    </span>
  );
}
