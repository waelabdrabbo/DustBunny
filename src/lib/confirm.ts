import { create } from "zustand";

export interface ConfirmRequest {
  title: string;
  message: string;
  okLabel: string;
  cancelLabel: string;
  /** The control focus returns to once the dialog closes. */
  returnFocus?: HTMLElement | null;
  /** `primary` for a reversible action, e.g. restoring a captured baseline. */
  tone?: "danger" | "primary";
}

interface ConfirmState {
  request: ConfirmRequest | null;
  resolve: ((confirmed: boolean) => void) | null;
  open: (request: ConfirmRequest) => Promise<boolean>;
  settle: (confirmed: boolean) => void;
}

export const useConfirmStore = create<ConfirmState>((set, get) => ({
  request: null,
  resolve: null,
  open: (request) =>
    new Promise<boolean>((resolve) => {
      // A second request replaces the pending dialog instead of stacking one.
      get().resolve?.(false);
      set({ request, resolve });
    }),
  settle: (confirmed) => {
    const resolve = get().resolve;
    if (!resolve) return;
    set({ request: null, resolve: null });
    resolve(confirmed);
  },
}));

/** Asks in the app before a destructive action; resolves false when dismissed. */
export function confirmDestructive(request: ConfirmRequest): Promise<boolean> {
  return useConfirmStore.getState().open(request);
}
