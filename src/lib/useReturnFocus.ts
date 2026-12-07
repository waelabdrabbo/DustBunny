import { useCallback, useRef } from "react";

interface CloseFocusEvent {
  preventDefault(): void;
}

interface OpenFocusEvent {
  preventDefault(): void;
  currentTarget: EventTarget | null;
}

const FIRST_FIELD =
  'input:not([type="hidden"]):not([type="checkbox"]):not([type="radio"]):not([disabled]), textarea:not([disabled]), select:not([disabled])';

/**
 * Hands focus back to the control that opened a dialog. Radix restores it only
 * for a `Dialog.Trigger`; dialogs opened from a toolbar or a shortcut pass
 * these handlers to `Dialog.Content` so closing never strands focus on `<body>`.
 */
export function useReturnFocus({ focusField = true } = {}) {
  const opener = useRef<HTMLElement | null>(null);

  const onOpenAutoFocus = useCallback(
    (event: OpenFocusEvent) => {
      const active = document.activeElement;
      opener.current =
        active instanceof HTMLElement && active !== document.body
          ? active
          : null;
      const content = event.currentTarget;
      if (!(content instanceof HTMLElement)) return;
      if (!focusField) {
        event.preventDefault();
        content.focus();
        return;
      }
      const field = content.querySelector<HTMLElement>(FIRST_FIELD);
      if (!field) return;
      event.preventDefault();
      field.focus();
    },
    [focusField],
  );

  const onCloseAutoFocus = useCallback((event: CloseFocusEvent) => {
    const target = opener.current;
    opener.current = null;
    if (!target?.isConnected) return;
    event.preventDefault();
    target.focus();
  }, []);

  return { onOpenAutoFocus, onCloseAutoFocus };
}
