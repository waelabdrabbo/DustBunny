import { PauseIcon } from "@phosphor-icons/react";
import type { LiveStateKey } from "@/lib/live";

/** The mark a live state carries; the label beside it names the state. */
export function LiveMark({ state }: { state: LiveStateKey }) {
  if (state === "watching") {
    return <span className="live-dot" aria-hidden="true" />;
  }
  if (state === "paused") {
    return <PauseIcon size={11} className="live-pause" aria-hidden="true" />;
  }
  if (state === "out_of_sync") {
    return <span className="live-warn" aria-hidden="true" />;
  }
  return null;
}
