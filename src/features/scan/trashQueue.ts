import { create } from "zustand";
import type { NodeRow } from "@/lib/types";

export const EMPTY_QUEUE: NodeRow[] = [];

/** The rows collected in the cleanup tray, kept per scan across list views. */
interface TrashQueue {
  scanId: string;
  rows: NodeRow[];
  add: (scanId: string, rows: readonly NodeRow[]) => void;
  remove: (scanId: string, ids: readonly number[]) => void;
  clear: (scanId: string) => void;
}

export const useTrashQueue = create<TrashQueue>((set) => ({
  scanId: "",
  rows: EMPTY_QUEUE,
  add: (scanId, rows) =>
    set((state) => {
      const existing = state.scanId === scanId ? state.rows : EMPTY_QUEUE;
      const additions = rows.filter(
        (row, index) =>
          !existing.some((item) => item.id === row.id) &&
          rows.findIndex((other) => other.id === row.id) === index,
      );
      if (additions.length === 0 && state.scanId === scanId) return state;
      return { scanId, rows: [...existing, ...additions] };
    }),
  remove: (scanId, ids) =>
    set((state) =>
      state.scanId === scanId
        ? { rows: state.rows.filter((row) => !ids.includes(row.id)) }
        : state,
    ),
  clear: (scanId) =>
    set((state) => (state.scanId === scanId ? { rows: EMPTY_QUEUE } : state)),
}));

export function useQueuedRows(scanId: string): NodeRow[] {
  return useTrashQueue((state) =>
    state.scanId === scanId ? state.rows : EMPTY_QUEUE,
  );
}
