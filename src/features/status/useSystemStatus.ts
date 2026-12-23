import { useCallback, useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, isTauri } from "@/lib/api";
import type { LiveStatus, Reading, StorageStatus } from "@/lib/types";

const LIVE_MS = 2_000;
/** Rates need two samples, so the second one follows the first closely. */
const SECOND_SAMPLE_MS = 500;
const STORAGE_MS = 30_000;

export function liveInterval(status: LiveStatus | null | undefined): number {
  return hasMeasuring(status) ? SECOND_SAMPLE_MS : LIVE_MS;
}

function hasMeasuring(status: LiveStatus | null | undefined): boolean {
  if (!status) return false;
  return (
    status.processor.state === "measuring" ||
    status.network.state === "measuring" ||
    status.processes.state === "measuring" ||
    status.graphics?.state === "measuring" ||
    status.fans?.state === "measuring" ||
    status.temperature?.processor?.state === "measuring" ||
    status.temperature?.graphics?.state === "measuring"
  );
}

function keepLastReady<T>(
  previous: Reading<T> | null | undefined,
  next: Reading<T>,
): Reading<T> {
  if (next.state === "measuring" && previous?.state === "ready") {
    return previous;
  }
  return next;
}

function keepLastReadyOptional<T>(
  previous: Reading<T> | null | undefined,
  next: Reading<T> | null,
): Reading<T> | null {
  if (!next) return null;
  return keepLastReady(previous, next);
}

/**
 * Keeps the last ready reading on screen whenever a background sample resets
 * its rate baseline, so cards and the app list refresh silently without
 * flashing "Measuring…" again.
 */
export function mergeLiveStatus(
  previous: LiveStatus | null | undefined,
  next: LiveStatus,
): LiveStatus {
  if (!previous) return next;
  return {
    ...next,
    processor: keepLastReady(previous.processor, next.processor),
    memory: keepLastReady(previous.memory, next.memory),
    network: keepLastReady(previous.network, next.network),
    graphics: keepLastReadyOptional(previous.graphics, next.graphics),
    temperature: next.temperature
      ? {
          processor: keepLastReadyOptional(
            previous.temperature?.processor,
            next.temperature.processor,
          ),
          graphics: keepLastReadyOptional(
            previous.temperature?.graphics,
            next.temperature.graphics,
          ),
        }
      : null,
    fans: keepLastReadyOptional(previous.fans, next.fans),
    processes: keepLastReady(previous.processes, next.processes),
  };
}

function mergeStorageStatus(
  previous: StorageStatus | null | undefined,
  next: StorageStatus,
): StorageStatus {
  if (!previous) return next;
  return {
    ...next,
    disk: keepLastReady(previous.disk, next.disk),
    battery: keepLastReadyOptional(previous.battery, next.battery),
  };
}

/**
 * Samples only while the page is mounted, unpaused, and the window is on
 * screen. The backend answers null for a hidden window, which keeps the last
 * reading. Every reading is local, so being offline must not pause them.
 */
export function useSystemStatus() {
  const queryClient = useQueryClient();
  const [session] = useState(() => crypto.randomUUID());
  const [paused, setPaused] = useState(false);
  const fastFollowupRef = useRef(false);
  const enabled = isTauri();

  const release = useCallback(() => {
    void api.systemStatusRelease(session).catch(() => {});
  }, [session]);

  useEffect(() => {
    if (!enabled) return;
    const releaseWhenHidden = () => {
      if (document.visibilityState === "hidden") release();
    };
    document.addEventListener("visibilitychange", releaseWhenHidden);
    return () => {
      document.removeEventListener("visibilitychange", releaseWhenHidden);
      release();
    };
  }, [enabled, release]);

  useEffect(() => {
    if (enabled && paused) release();
  }, [enabled, paused, release]);

  const liveKey = ["systemStatus", "live", session];
  const live = useQuery({
    queryKey: liveKey,
    queryFn: async () => {
      const previous =
        queryClient.getQueryData<LiveStatus | null>(liveKey) ?? null;
      const next = await api.systemStatusLive(session);
      if (!next) return previous;
      fastFollowupRef.current = hasMeasuring(next);
      return mergeLiveStatus(previous, next);
    },
    refetchInterval: (query) =>
      paused
        ? false
        : fastFollowupRef.current
          ? SECOND_SAMPLE_MS
          : liveInterval(query.state.data),
    enabled,
    networkMode: "always",
    staleTime: 0,
    gcTime: 0,
    retry: false,
  });

  const storageKey = ["systemStatus", "storage", session];
  const storage = useQuery({
    queryKey: storageKey,
    queryFn: async () => {
      const previous =
        queryClient.getQueryData<StorageStatus | null>(storageKey) ?? null;
      const next = await api.systemStatusStorage(session);
      if (!next) return previous;
      return mergeStorageStatus(previous, next);
    },
    refetchInterval: (query) =>
      paused ? false : query.state.data ? STORAGE_MS : LIVE_MS,
    enabled,
    networkMode: "always",
    staleTime: 0,
    gcTime: 0,
    retry: false,
  });

  const togglePaused = useCallback(() => {
    setPaused((wasPaused) => {
      if (wasPaused) {
        void live.refetch();
        void storage.refetch();
      }
      return !wasPaused;
    });
  }, [live, storage]);

  return { live, storage, paused, togglePaused };
}
