import { api } from "@/lib/api";

/**
 * App & System Junk list. The backend answers from cached folder sizes and
 * finishes measuring in the background (`domain-cleaners-updated`), so the
 * list stays fresh for a minute instead of being rebuilt on every visit.
 */
export function domainCleanersQuery(includeSystemWide: boolean) {
  return {
    queryKey: ["domainCleaners", includeSystemWide] as const,
    queryFn: () => api.domainCleanersScan(includeSystemWide),
    staleTime: 60_000,
  };
}
