import { create } from "zustand";

export interface ScanViewState {
  focusId: number | null;
  tab: string;
}

interface ScanViews {
  views: Record<string, ScanViewState>;
  remember: (scanId: string, view: ScanViewState) => void;
}

/** What each open scan was last showing, so returning to it resumes. */
export const useScanViews = create<ScanViews>((set) => ({
  views: {},
  remember: (scanId, view) =>
    set((state) => ({ views: { ...state.views, [scanId]: view } })),
}));
