import { useCallback, useMemo } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { api, isTauri } from "@/lib/api";
import { confirmDestructive } from "@/lib/confirm";
import { errorMessage } from "@/lib/errors";
import type { FeedbackNotice } from "@/lib/feedback";
import { formatCount } from "@/lib/format";
import { locationKey, type LocatedScan } from "@/lib/history";

type LocationRun = LocatedScan & { pinned: boolean };

/**
 * Forgets every recorded run of one location at once: a location row stands
 * for all of its runs, so removing only the newest would leave the row in
 * place with the run before it.
 */
export function useDeleteLocation(
  onError: (scanId: string, notice: FeedbackNotice) => void,
) {
  const { t, i18n } = useTranslation();
  const queryClient = useQueryClient();
  const running = useQuery({
    queryKey: ["runningScans"],
    queryFn: api.scansRunning,
    enabled: isTauri(),
  });
  const scanningKeys = useMemo(
    () => new Set((running.data ?? []).map((scan) => locationKey(scan))),
    [running.data],
  );

  const remove = useMutation({
    mutationFn: ({ roots }: { roots: string[]; scanId: string }) =>
      api.historyDeleteLocation(roots),
    onSettled: () => {
      void queryClient.invalidateQueries({ queryKey: ["history"] });
      void queryClient.invalidateQueries({ queryKey: ["growth"] });
    },
    onError: (error, { scanId }) =>
      onError(scanId, {
        tone: "error",
        title: t("errors.history"),
        message: errorMessage(error),
      }),
  });

  const isScanning = useCallback(
    (scan: LocatedScan) => scanningKeys.has(locationKey(scan)),
    [scanningKeys],
  );

  const deleteLocation = useCallback(
    (runs: readonly LocationRun[], returnFocus?: HTMLElement | null) => {
      const latest = runs[0];
      if (!latest || latest.roots.length === 0) return;
      const roots = latest.roots.map((root) => root.display_path);
      const path = roots.join(", ");
      const pinned = runs.filter((run) => run.pinned).length;
      const locale = i18n.language;
      const message = [
        t("history.deleteLocationConfirm", {
          count: runs.length,
          formatted: formatCount(runs.length, locale),
          path,
        }),
        pinned > 0
          ? t("history.deleteLocationPinned", {
              count: pinned,
              formatted: formatCount(pinned, locale),
            })
          : null,
        t("history.deleteLocationSafe"),
      ]
        .filter(Boolean)
        .join(" ");
      void confirmDestructive({
        title: t("history.deleteLocationTitle"),
        message,
        okLabel: t("common.delete"),
        cancelLabel: t("common.cancel"),
        returnFocus,
      }).then((confirmed) => {
        if (confirmed) remove.mutate({ roots, scanId: latest.id });
      });
    },
    [i18n.language, remove, t],
  );

  return { deleteLocation, isScanning, pending: remove.isPending };
}
