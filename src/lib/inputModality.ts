/**
 * Focus rings follow intent. `:focus-visible` also matches the focus a dialog
 * hands back on close, because the closing was itself a key press, so the root
 * carries the last *navigation* instead: a pointer press or a Tab. A restored
 * opener stays quiet until the keyboard moves focus again.
 */
let installed = false;

export default function installInputModality(): void {
  if (installed) return;
  installed = true;

  const root = document.documentElement;
  const set = (navigating: boolean) => {
    root.dataset.input = navigating ? "keyboard" : "pointer";
  };

  set(false);
  document.addEventListener("pointerdown", () => set(false), true);
  document.addEventListener(
    "keydown",
    (event) => {
      if (event.key === "Tab") set(true);
    },
    true,
  );
}
