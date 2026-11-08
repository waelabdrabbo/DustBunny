import { useCallback, useRef } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useAppStore } from "@/lib/store";
import type { ScanOrigin, ScanSummary, StartSource } from "@/lib/types";

export function useRemoteScan() {
  const navigate = useNavigate();
  const { t } = useTranslation();
  const toast = useAppStore((state) => state.toast);
  const pending = useRef(false);

  const start = useCallback(
    async (source: StartSource): Promise<ScanSummary | null> => {
      if (pending.current) return null;
      pending.current = true;
      try {
        const summary = await api.startScan({ roots: [], source, save: true });
        navigate(`/scan/${summary.id}`);
        return summary;
      } catch (error) {
        toast({
          title: t("errors.scanStart"),
          message: errorMessage(error),
          tone: "danger",
        });
        return null;
      } finally {
        pending.current = false;
      }
    },
    [navigate, t, toast],
  );

  const openOrigin = useCallback(
    (origin: ScanOrigin) => {
      if (origin.kind === "cloud") {
        void start({
          kind: "cloud",
          remote: origin.remote,
          path: origin.path,
          provider: origin.provider,
        });
      } else if (origin.kind === "ssh") {
        useAppStore.getState().openReconnect(origin);
      }
    },
    [start],
  );

  return { start, openOrigin };
}
