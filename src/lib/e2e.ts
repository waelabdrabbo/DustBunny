export interface MenuModel {
  sections: {
    title: string;
    items: { id: string; label: string; accelerator?: string }[];
  }[];
}

export interface E2EState {
  menu?: MenuModel;
  simulateDrop?: (paths: string[]) => void;
  simulateDrag?: (active: boolean) => void;
  /** Attach the Cleanup page to an existing in-memory scan. */
  setCleanupScanId?: (scanId: string | null) => void;
}

/**
 * Dev-only observation hooks. Production builds have no global, so every
 * consumer is inert outside `pnpm tauri dev`.
 */
export function e2eState(): E2EState | null {
  if (!import.meta.env.DEV || typeof window === "undefined") return null;
  const host = window as unknown as { __DUSTBUNNY_E2E__?: E2EState };
  host.__DUSTBUNNY_E2E__ ??= {};
  return host.__DUSTBUNNY_E2E__;
}
