import { useCallback, useRef } from "react";

interface CloseFocusEvent {
  preventDefault(): void;
}

/**
 * Hands focus back to the control that opened a dialog. Radix restores it only
 * for a `Dialog.Trigger`; dialogs opened from a toolbar or a shortcut pass
 * these handlers to `Dialog.Content` so closing never strands focus on `<body>`.
 */
export function useReturnFocus() {
  const opener = useRef<HTMLElement | null>(null);

  const onOpenAutoFocus = useCallback(() => {
    const active = document.activeElement;
    opener.current =
      active instanceof HTMLElement && active !== document.body ? active : null;
  }, []);

  const onCloseAutoFocus = useCallback((event: CloseFocusEvent) => {
    const target = opener.current;
    opener.current = null;
    if (!target?.isConnected) return;
    event.preventDefault();
    target.focus();
  }, []);

  return { onOpenAutoFocus, onCloseAutoFocus };
}
