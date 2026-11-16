import { useQuery } from "@tanstack/react-query";
import { api, isTauri } from "@/lib/api";
import { useAppStore } from "@/lib/store";

/**
 * Full Disk Access is a macOS privacy setting. The query is no-op elsewhere,
 * and a window focus re-check is what lets a user grant access in System
 * Settings and come back to an updated answer without a reload.
 */
export function useAccessStatus() {
  const platform = useAppStore((state) => state.platform);
  return useQuery({
    queryKey: ["accessStatus"],
    queryFn: api.accessStatus,
    enabled: isTauri() && platform === "macos",
    staleTime: 0,
    refetchOnWindowFocus: true,
  });
}
