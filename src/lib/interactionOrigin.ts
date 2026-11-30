const CONTROL =
  'button, a[href], [role="button"], [role="menuitem"], [role="tab"], input, select, summary';

let last: Element | null = null;
let installed = false;

function remember(target: EventTarget | null) {
  if (!(target instanceof Element)) return;
  last = target.closest(CONTROL) ?? target;
}

/**
 * Keeps the control the reader last pressed, so a confirmation can point at
 * the thing that caused it rather than at its slot.
 */
export function installInteractionOrigin(): void {
  if (installed || typeof window === "undefined") return;
  installed = true;
  window.addEventListener("pointerdown", (event) => remember(event.target), {
    capture: true,
  });
  window.addEventListener(
    "keydown",
    (event) => {
      if (event.key === "Enter" || event.key === " ") {
        remember(document.activeElement);
      }
    },
    { capture: true },
  );
}

/** The last pressed control while it is still on screen. */
export function interactionOrigin(): Element | null {
  if (!last || !last.isConnected) return null;
  if (last === document.body || last === document.documentElement) return null;
  return last;
}

export function resetInteractionOrigin(): void {
  last = null;
}
