import { percentOf } from "@/lib/format";

/** How a scan's bytes sit against the used space of the volumes it covered. */
export interface Accounting {
  scanned: number;
  used: number;
  /** Used bytes that no scanned file accounts for. */
  hidden: number;
  /** Scanned share of used space; null when no whole volume was scanned. */
  share: number | null;
}

export function accounting(scanned: number, used: number): Accounting {
  const safeScanned = Math.max(0, scanned);
  const safeUsed = Math.max(0, used);
  return {
    scanned: safeScanned,
    used: safeUsed,
    hidden: Math.max(0, safeUsed - safeScanned),
    share: safeUsed > 0 ? percentOf(safeScanned, safeUsed) : null,
  };
}
