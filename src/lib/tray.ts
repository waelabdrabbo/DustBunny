export type TrayAction =
  | { kind: "scan-home" }
  | { kind: "open-cleanup" }
  | { kind: "open-search" }
  | { kind: "scan-volume"; mount: string };

const SCAN_VOLUME_PREFIX = "scan-volume:";

/**
 * Decodes the payload of a `tray-action` event. Anything the native menu did
 * not emit reads as `null`, so a stray or malformed payload starts nothing.
 */
export function trayActionTarget(payload: unknown): TrayAction | null {
  if (typeof payload !== "string") return null;
  const action = payload.trim();
  if (action === "scan-home") return { kind: "scan-home" };
  if (action === "open-cleanup") return { kind: "open-cleanup" };
  if (action === "open-search") return { kind: "open-search" };
  if (!action.startsWith(SCAN_VOLUME_PREFIX)) return null;
  const mount = action.slice(SCAN_VOLUME_PREFIX.length).trim();
  if (!mount) return null;
  return { kind: "scan-volume", mount };
}
