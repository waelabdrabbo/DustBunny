import { useCallback, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { useAppStore } from "@/lib/store";

/**
 * Starts a scan from a folder the user picks, or from paths already in hand
 * (a dropped folder, a row in the explorer). The saved scanning options apply.
 */
export function useStartScan() {
  const navigate = useNavigate();
  const { t } = useTranslation();
  const toast = useAppStore((state) => state.toast);
  const pending = useRef(false);
  const [choosing, setChoosing] = useState(false);

  const scan = useCallback(
    (roots: string[]) => {
      const paths = roots.filter(Boolean);
      if (pending.current || paths.length === 0) return;
      pending.current = true;
      api
        .startScan({ roots: paths, save: true })
        .then((summary) => {
          navigate(`/scan/${summary.id}`);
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

  const choose = useCallback(
    async (title?: string) => {
      if (pending.current || choosing) return;
      setChoosing(true);
      try {
        const folder = await api.pickFolder(title ?? t("common.chooseFolder"));
        if (folder) scan([folder]);
      } catch (error) {
        toast({
          title: t("errors.generic"),
          message: errorMessage(error),
          tone: "danger",
        });
      } finally {
        setChoosing(false);
      }
    },
    [choosing, scan, t, toast],
  );

  return { scan, choose, choosing };
}
