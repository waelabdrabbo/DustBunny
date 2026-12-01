import { api } from "@/lib/api";

/**
 * Leftovers of removed apps. The backend matches them against the shared
 * installed-apps inventory the Apps list already built, so this stays cheap
 * once that list is loaded.
 */
export function orphanedLeftoversQuery() {
  return {
    queryKey: ["appsOrphanedLeftovers"] as const,
    queryFn: api.appsOrphanedLeftovers,
    staleTime: 60_000,
  };
}
