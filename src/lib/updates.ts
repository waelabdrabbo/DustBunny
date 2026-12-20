import { create } from "zustand";
import { api, onUpdateProgress, type UpdateProgressEvent } from "./api";
import { errorMessage } from "./errors";
import { useAppStore } from "./store";

export type UpdateStatus =
  | "idle"
  | "checking"
  | "upToDate"
  | "available"
  | "downloading"
  | "installed"
  | "error";

export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

interface UpdateState {
  status: UpdateStatus;
  version: string | null;
  notes: string | null;
  progress: UpdateProgress;
  error: string | null;
  check: (options?: { quiet?: boolean }) => Promise<void>;
  install: () => Promise<void>;
  applyProgress: (event: UpdateProgressEvent) => void;
  reset: () => void;
}

const busy = (status: UpdateStatus) =>
  status === "checking" || status === "downloading" || status === "installed";

function initialState() {
  const known = useAppStore.getState().availableUpdate;
  return {
    status: (known ? "available" : "idle") as UpdateStatus,
    version: known,
    notes: null,
    progress: { downloaded: 0, total: null },
    error: null,
  };
}

export const useUpdateStore = create<UpdateState>((set, get) => ({
  ...initialState(),
  check: async ({ quiet = false } = {}) => {
    if (busy(get().status)) return;
    if (!quiet) set({ status: "checking", error: null });
    try {
      const info = await api.updateCheck();
      const now = get().status;
      if (now === "downloading" || now === "installed") return;
      useAppStore.getState().setAvailableUpdate(info?.version ?? null);
      set(
        info
          ? {
              status: "available",
              version: info.version,
              notes: info.body,
              error: null,
            }
          : {
              status: quiet ? "idle" : "upToDate",
              version: null,
              notes: null,
              error: null,
            },
      );
    } catch (error) {
      if (!quiet) set({ status: "error", error: errorMessage(error) });
    }
  },
  install: async () => {
    const { status } = get();
    if (status === "downloading" || status === "installed") return;
    set({
      status: "downloading",
      error: null,
      progress: { downloaded: 0, total: null },
    });
    try {
      await api.updateInstall();
      set({ status: "installed" });
    } catch (error) {
      set({ status: "error", error: errorMessage(error) });
    }
  },
  applyProgress: (event) => {
    if (event.version) set({ version: event.version });
    if (event.state === "starting") {
      set({
        status: "downloading",
        progress: { downloaded: 0, total: event.total ?? null },
      });
    } else if (event.state === "downloading") {
      set({
        status: "downloading",
        progress: {
          downloaded: event.downloaded ?? 0,
          total: event.total ?? null,
        },
      });
    } else if (event.state === "installed") {
      set({ status: "installed" });
    }
  },
  reset: () => set(initialState()),
}));

export function listenForUpdateProgress(): () => void {
  let disposed = false;
  let dispose: (() => void) | undefined;
  void onUpdateProgress((event) => {
    if (!disposed) useUpdateStore.getState().applyProgress(event);
  })
    .then((cleanup) => {
      if (disposed) cleanup();
      else dispose = cleanup;
    })
    .catch((error) => console.warn("event listener unavailable", error));
  return () => {
    disposed = true;
    dispose?.();
  };
}

export function updateShare(progress: UpdateProgress): number | null {
  if (!progress.total) return null;
  return Math.min(1, progress.downloaded / progress.total);
}
