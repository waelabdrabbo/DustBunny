import { create } from "zustand";

/**
 * What the menu bar can offer right now. The scan surfaces publish this while
 * they are mounted; the app menu reads it to show scan-only view items and
 * enable row actions instead of offering commands that quietly do nothing.
 */
interface ScanActions {
  /** A row list is on screen, so row actions can act on the focused row. */
  rows: boolean;
  readOnly: boolean;
  /** The chart toggles belong to an open scan. */
  chart: boolean;
  live: boolean;
  setRows: (rows: boolean, readOnly: boolean) => void;
  setChart: (chart: boolean, live: boolean) => void;
}

export const useScanActions = create<ScanActions>((set) => ({
  rows: false,
  readOnly: false,
  chart: false,
  live: false,
  setRows: (rows, readOnly) => set({ rows, readOnly }),
  setChart: (chart, live) => set({ chart, live }),
}));
