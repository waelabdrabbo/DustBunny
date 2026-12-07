import { useCallback, useRef } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import { preloadScanPage } from "@/lib/routeChunks";
import { errorMessage } from "@/lib/errors";
import { useSurfaceFeedback, type FeedbackNotice } from "@/lib/feedback";
import type { ScanOptions } from "@/lib/types";

export interface RescanRequest {
  roots: string[];
  options?: Partial<ScanOptions>;
}

export interface RescanOptions {
  /** Receives failures when the caller owns the surface slot itself. */
  onError?: (notice: FeedbackNotice) => void;
}

/**
 * Starts a fresh run of a recorded location.
 *
 * History keeps numbers only, so opening a saved scan means measuring it
 * again: the recorded roots and options seed the new run, and the app
 * navigates to its live results.
 */
export function useRescan(options: RescanOptions = {}) {
  const navigate = useNavigate();
  const { t } = useTranslation();
  const surface = useSurfaceFeedback();
  const notify = options.onError ?? surface.notify;
  const pending = useRef(false);

  return useCallback(
    ({ roots, options }: RescanRequest) => {
      if (pending.current) return;
      const paths = roots.filter(Boolean);
      if (paths.length === 0) {
        notify({
          tone: "error",
          title: t("errors.scanStart"),
          message: t("history.noPath"),
        });
        return;
      }
      pending.current = true;
      preloadScanPage();
      api
        .startScan({
          roots: paths,
          save: true,
          include_hidden: options?.include_hidden,
          cross_filesystems: options?.cross_filesystems,
          exclude_patterns: options?.exclude_patterns,
          live_updates: options?.live_updates,
        })
        .then((summary) => {
          navigate(`/scan/${summary.id}`);
        })
        .catch((error) => {
          notify({
            tone: "error",
            title: t("errors.scanStart"),
            message: errorMessage(error),
          });
        })
        .finally(() => {
          pending.current = false;
        });
    },
    [navigate, t, notify],
  );
}
