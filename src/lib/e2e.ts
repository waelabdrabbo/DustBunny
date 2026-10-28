export interface ConfirmRequest {
  title: string;
  message: string;
  okLabel: string;
  cancelLabel: string;
}

export interface ContextMenuModel {
  target: string;
  items: { id: string; label: string }[];
}

export interface MenuModel {
  sections: {
    title: string;
    items: { id: string; label: string; accelerator?: string }[];
  }[];
}

export interface E2EState {
  menu?: MenuModel;
  lastContextMenu?: ContextMenuModel | null;
  suppressNativeMenu?: boolean;
  lastConfirm?: ConfirmRequest | null;
  suppressNativeDialog?: boolean;
  simulateDrop?: (paths: string[]) => void;
  simulateDrag?: (active: boolean) => void;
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
