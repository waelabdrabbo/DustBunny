import { useEffect, useState } from "react";
import { onCleanupProgress, type CleanupProgressEvent } from "./api";

export function useCleanupProgress(
  token: string | null | undefined,
): CleanupProgressEvent | null {
  const [progress, setProgress] = useState<CleanupProgressEvent | null>(null);
  useEffect(() => {
    setProgress(null);
    if (!token) return;
    let active = true;
    let stop: (() => void) | undefined;
    void onCleanupProgress((event) => {
      if (event.token === token) setProgress(event);
    })
      .then((unlisten) => {
        if (active) stop = unlisten;
        else unlisten();
      })
      .catch(() => {});
    return () => {
      active = false;
      stop?.();
    };
  }, [token]);
  return token ? progress : null;
}
