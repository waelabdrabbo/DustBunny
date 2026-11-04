import { useCallback, useRef } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useAppStore } from "@/lib/store";
import type { ScanOptions } from "@/lib/types";

export interface RescanRequest {
  roots: string[];
  options?: Partial<ScanOptions>;
  /** Land on a specific scan tab once the new run starts. */
  tab?: "results" | "cleanup";
}

/**
 * Starts a fresh run of a recorded location.
 *
 * History keeps numbers only, so opening a saved scan means measuring it
 * again: the recorded roots and options seed the new run, and the app
 * navigates to its live results.
 */
export function useRescan() {
  const navigate = useNavigate();
  const { t } = useTranslation();
  const toast = useAppStore((state) => state.toast);
  const pending = useRef(false);

  return useCallback(
    ({ roots, options, tab = "results" }: RescanRequest) => {
      if (pending.current) return;
      const paths = roots.filter(Boolean);
      if (paths.length === 0) {
        toast({ title: t("errors.scanStart"), message: t("history.noPath"), tone: "danger" });
        return;
      }
      pending.current = true;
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
          navigate(`/scan/${summary.id}${tab === "cleanup" ? "?tab=cleanup" : ""}`);
        })
        .catch((error) => {
          toast({
            title: t("errors.scanStart"),
            message: errorMessage(error),
            tone: "danger",
          });
        })
        .finally(() => {
          pending.current = false;
        });
    },
    [navigate, t, toast],
  );
}
