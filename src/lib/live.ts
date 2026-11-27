import type { LiveStateMeta } from "./types";

/**
 * How the record surfaces name a run's live state. `record_only` is not a
 * watcher state: the run is not loaded in memory, so nothing is watching it.
 */
export type LiveStateKey =
  "watching" | "degraded" | "paused" | "out_of_sync" | "off" | "record_only";

/**
 * The live state of a run as its record surfaces should name it. A run that is
 * not available has no watcher whatever its saved state says; an available run
 * reports the state of the watcher it holds.
 */
export function liveState(
  live: Pick<LiveStateMeta, "enabled" | "state">,
  available: boolean,
): LiveStateKey {
  if (!available) return "record_only";
  switch (live.state) {
    // A pending monitor is on; it starts watching when the scan finishes.
    case "watching":
    case "pending":
      return live.enabled ? "watching" : "off";
    case "degraded":
      return live.enabled ? "degraded" : "off";
    case "paused":
      return live.enabled ? "paused" : "off";
    case "out_of_sync":
      return live.enabled ? "out_of_sync" : "off";
    default:
      return "off";
  }
}

/** The label each state carries, shared so the screens cannot drift apart. */
export function liveLabelKey(state: LiveStateKey): string {
  switch (state) {
    case "watching":
      return "history.live";
    case "degraded":
      return "scan.liveDegraded";
    case "paused":
      return "common.paused";
    case "out_of_sync":
      return "scan.outOfSync";
    case "off":
      return "common.off";
    case "record_only":
      return "history.recordOnly";
  }
}
