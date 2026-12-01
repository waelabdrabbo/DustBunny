import type { ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { PackageIcon } from "@phosphor-icons/react";
import { api, isTauri } from "@/lib/api";
import { cn } from "@/lib/format";

export default function AppIcon({
  appId,
  size = "md",
  fallback,
}: {
  appId: string | null;
  size?: "sm" | "md" | "lg";
  fallback?: ReactNode;
}) {
  const iconQuery = useQuery({
    queryKey: ["appIcon", appId],
    queryFn: () => api.appsIcon(appId!, 64),
    enabled: isTauri() && Boolean(appId),
    staleTime: Number.POSITIVE_INFINITY,
    gcTime: 30 * 60_000,
    retry: false,
  });
  const src = iconQuery.data ?? null;
  return (
    <span
      className={cn(
        "apps-row-icon",
        size === "sm" && "is-sm",
        size === "lg" && "is-lg",
        src && "has-image",
      )}
      aria-hidden="true"
    >
      {src ? (
        <img
          src={src}
          alt=""
          className="apps-row-icon-img"
          decoding="async"
          draggable={false}
        />
      ) : (
        (fallback ?? (
          <PackageIcon size={size === "lg" ? 20 : size === "sm" ? 14 : 16} />
        ))
      )}
    </span>
  );
}
