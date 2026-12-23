import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, isTauri } from "@/lib/api";
import type { LiveStatus } from "@/lib/types";

const LIVE_MS = 2_000;
/** Rates need two samples, so the second one follows the first closely. */
const SECOND_SAMPLE_MS = 500;
const STORAGE_MS = 30_000;

export function liveInterval(status: LiveStatus | null | undefined): number {
  return status?.processor.state === "measuring" ? SECOND_SAMPLE_MS : LIVE_MS;
}

/**
 * Samples only while the page is mounted and the window is on screen. The
 * backend answers null for a hidden window, which keeps the last reading.
 * Every reading is local, so being offline must not pause them.
 */
export function useSystemStatus() {
  const queryClient = useQueryClient();
  const [session] = useState(() => crypto.randomUUID());
  const enabled = isTauri();

  useEffect(() => {
    if (!enabled) return;
    const release = () => {
      void api.systemStatusRelease(session).catch(() => {});
    };
    const releaseWhenHidden = () => {
      if (document.visibilityState === "hidden") release();
    };
    document.addEventListener("visibilitychange", releaseWhenHidden);
    return () => {
      document.removeEventListener("visibilitychange", releaseWhenHidden);
      release();
    };
  }, [enabled, session]);

  const liveKey = ["systemStatus", "live", session];
  const live = useQuery({
    queryKey: liveKey,
    queryFn: async () =>
      (await api.systemStatusLive(session)) ??
      queryClient.getQueryData<LiveStatus | null>(liveKey) ??
      null,
    refetchInterval: (query) => liveInterval(query.state.data),
    enabled,
    networkMode: "always",
    staleTime: 0,
    gcTime: 0,
    retry: false,
  });

  const storageKey = ["systemStatus", "storage", session];
  const storage = useQuery({
    queryKey: storageKey,
    queryFn: async () =>
      (await api.systemStatusStorage(session)) ??
      queryClient.getQueryData<Awaited<
        ReturnType<typeof api.systemStatusStorage>
      > | null>(storageKey) ??
      null,
    refetchInterval: (query) => (query.state.data ? STORAGE_MS : LIVE_MS),
    enabled,
    networkMode: "always",
    staleTime: 0,
    gcTime: 0,
    retry: false,
  });

  return { live, storage };
}
