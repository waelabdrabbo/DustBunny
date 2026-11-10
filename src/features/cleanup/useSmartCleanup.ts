import { useCallback, useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { api, isTauri } from "@/lib/api";
import { e2eState } from "@/lib/e2e";
import { errorMessage } from "@/lib/errors";
import { useAppStore } from "@/lib/store";
import { isReadOnlyVolumeSummary } from "@/lib/remote";
import type { ScanSummary } from "@/lib/types";

export type CleanupPhase =
  | "unavailable"
  | "idle"
  | "scanning"
  | "failed"
  | "canceled"
  | "missing"
  | "read-only"
  | "analyzing"
  | "error"
  | "results";

export function useSmartCleanup() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const scanId = useAppStore((state) => state.cleanupScanId);
  const setScanId = useAppStore((state) => state.setCleanupScanId);
  const toast = useAppStore((state) => state.toast);
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);

  const info = useQuery({
    queryKey: ["appInfo"],
    queryFn: api.appInfo,
    enabled: isTauri(),
  });
  const homeDir = info.data?.home_dir ?? null;

  const scan = useQuery({
    queryKey: ["scan", scanId],
    queryFn: () => api.scanGet(scanId!),
    enabled: isTauri() && Boolean(scanId),
    staleTime: 0,
    refetchInterval: (query) =>
      query.state.data?.status === "scanning" ? 900 : false,
  });

  const lastSummary = useQuery({
    queryKey: ["cleanupSummary"],
    queryFn: api.cleanupLastSummary,
    enabled: isTauri(),
  });

  const readOnlyVolume = isReadOnlyVolumeSummary(scan.data);

  const cleanup = useQuery({
    queryKey: ["cleanupScan", scanId],
    queryFn: () => api.cleanupScan(scanId!),
    enabled:
      isTauri() &&
      Boolean(scanId) &&
      scan.data?.status === "complete" &&
      !readOnlyVolume,
    staleTime: 60_000,
  });

  const stop = useMutation({
    mutationFn: () => api.scanCancel(scanId!),
    onSuccess: () => {
      void scan.refetch();
    },
    onError: (error) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      }),
  });

  const runStart = useCallback(
    async (paths: string[]) => {
      const previous = useAppStore.getState().cleanupScanId;
      try {
        const summary = await api.startScan({
          roots: paths,
          save: false,
          include_hidden: true,
          live_updates: false,
        });
        queryClient.setQueryData<ScanSummary>(
          ["scan", summary.id],
          (current) => current ?? summary,
        );
        setScanId(summary.id);
        if (previous && previous !== summary.id) {
          void api.releaseScan(previous).catch(() => {});
        }
      } catch (error) {
        toast({
          title: t("errors.scanStart"),
          message: errorMessage(error),
          tone: "danger",
        });
      }
    },
    [queryClient, setScanId, t, toast],
  );

  const begin = useCallback(async (work: () => Promise<void>) => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    try {
      await work();
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  }, []);

  const start = useCallback(
    (roots: string[]) => {
      const paths = roots.filter(Boolean);
      if (paths.length === 0) return;
      void begin(() => runStart(paths));
    },
    [begin, runStart],
  );

  const pickAndStart = useCallback(() => {
    void begin(async () => {
      try {
        const folder = await api.pickFolder(t("cleanup.chooseFolderTitle"));
        if (folder) await runStart([folder]);
      } catch (error) {
        toast({
          title: t("errors.generic"),
          message: errorMessage(error),
          tone: "danger",
        });
      }
    });
  }, [begin, runStart, t, toast]);

  const startHome = useCallback(() => {
    if (homeDir) start([homeDir]);
    else pickAndStart();
  }, [homeDir, pickAndStart, start]);

  const rescan = useCallback(() => {
    const roots =
      scan.data?.roots.map((root) => root.display_path).filter(Boolean) ?? [];
    if (roots.length > 0) start(roots);
    else startHome();
  }, [scan.data, start, startHome]);

  const refetchCleanup = cleanup.refetch;
  const retryCleanup = useCallback(() => {
    void refetchCleanup();
  }, [refetchCleanup]);

  useEffect(() => {
    const state = e2eState();
    if (!state) return;
    state.setCleanupScanId = (id) =>
      useAppStore.getState().setCleanupScanId(id);
    return () => {
      delete state.setCleanupScanId;
    };
  }, []);

  const phase: CleanupPhase = !isTauri()
    ? "unavailable"
    : !scanId
      ? "idle"
      : scan.isError
        ? "missing"
        : !scan.data || scan.data.status === "scanning"
          ? "scanning"
          : scan.data.status === "failed"
            ? "failed"
            : scan.data.status === "canceled"
              ? "canceled"
              : readOnlyVolume
                ? "read-only"
                : cleanup.data
                  ? "results"
                  : cleanup.isError
                    ? "error"
                    : "analyzing";

  return {
    phase,
    scanId,
    scan,
    cleanup,
    lastSummary: lastSummary.data ?? null,
    homeDir,
    infoLoading: info.isPending,
    busy,
    stopping: stop.isPending,
    startHome,
    pickAndStart,
    rescan,
    stop: () => stop.mutate(),
    retryCleanup,
  };
}
