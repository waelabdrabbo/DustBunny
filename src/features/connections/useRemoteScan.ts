import { useCallback, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useSurfaceFeedback, type FeedbackApi } from "@/lib/feedback";
import { useAppStore } from "@/lib/store";
import type { ScanOrigin, ScanSummary, StartSource } from "@/lib/types";

/**
 * Starts a remote scan and reports a failure in the surface that asked for it.
 * A caller that renders its own dialog shell sits above that shell's provider,
 * so it passes the slot it owns instead of relying on the nearest one.
 */
export function useRemoteScan(scope?: FeedbackApi) {
  const navigate = useNavigate();
  const { t } = useTranslation();
  const surface = useSurfaceFeedback();
  const feedback = scope ?? surface;
  const pending = useRef(false);
  const [starting, setStarting] = useState(false);

  const start = useCallback(
    async (source: StartSource): Promise<ScanSummary | null> => {
      if (pending.current) return null;
      pending.current = true;
      setStarting(true);
      try {
        const summary = await api.startScan({ roots: [], source, save: true });
        navigate(`/scan/${summary.id}`);
        return summary;
      } catch (error) {
        feedback.notify({
          tone: "error",
          title: t("errors.scanStart"),
          message: errorMessage(error),
        });
        return null;
      } finally {
        pending.current = false;
        setStarting(false);
      }
    },
    [feedback, navigate, t],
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

  return { start, openOrigin, starting };
}
