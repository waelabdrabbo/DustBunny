import { useTranslation } from "react-i18next";
import type { CleanupProgressEvent } from "@/lib/api";
import { formatCount } from "@/lib/format";
import InlineLoading from "./InlineLoading";

/**
 * Progress stays on screen until the delete returns, not until the count is
 * reached: the scan and history updates that follow the last entry are still
 * part of the same wait.
 */
export function isCleanupProgressActive(
  progress: CleanupProgressEvent | null | undefined,
): progress is CleanupProgressEvent {
  return Boolean(progress && progress.total > 0);
}

export default function CleanupProgress({
  progress,
}: {
  progress: CleanupProgressEvent | null;
}) {
  const { t, i18n } = useTranslation();
  if (!isCleanupProgressActive(progress)) return null;
  const values = {
    done: formatCount(progress.done, i18n.language),
    total: formatCount(progress.total, i18n.language),
  };
  return (
    <InlineLoading
      layout="row"
      label={
        progress.unit === "entries"
          ? t("cleanup.deleteProgress", values)
          : t("cleanup.trashProgress", values)
      }
    />
  );
}
