import { useCallback, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import { preloadScanPage } from "@/lib/routeChunks";
import { errorMessage } from "@/lib/errors";
import { useSurfaceFeedback, type FeedbackNotice } from "@/lib/feedback";

/**
 * Starts a scan from a folder the user picks, or from paths already in hand
 * (a dropped folder, a row in the explorer). The saved scanning options apply.
 */
export function useStartScan(
  options: { onError?: (notice: FeedbackNotice) => void } = {},
) {
  const navigate = useNavigate();
  const { t } = useTranslation();
  const surface = useSurfaceFeedback();
  const notify = options.onError ?? surface.notify;
  const pending = useRef(false);
  const [choosing, setChoosing] = useState(false);

  const scan = useCallback(
    (roots: string[]) => {
      const paths = roots.filter(Boolean);
      if (pending.current || paths.length === 0) return;
      pending.current = true;
      preloadScanPage();
      api
        .startScan({ roots: paths, save: true })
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
    [navigate, notify, t],
  );

  const choose = useCallback(
    async (title?: string) => {
      if (pending.current || choosing) return;
      setChoosing(true);
      try {
        const folder = await api.pickFolder(title ?? t("common.chooseFolder"));
        if (folder) scan([folder]);
      } catch (error) {
        notify({
          tone: "error",
          title: t("errors.generic"),
          message: errorMessage(error),
        });
      } finally {
        setChoosing(false);
      }
    },
    [choosing, notify, scan, t],
  );

  return { scan, choose, choosing };
}
