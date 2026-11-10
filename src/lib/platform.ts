export type Os = "macos" | "windows" | "linux" | "other";

export function normalizeOs(value: string | null | undefined): Os {
  const os = (value ?? "").toLowerCase();
  if (os === "macos" || os === "darwin" || os.includes("mac")) return "macos";
  if (os === "windows" || os === "win32" || os.includes("win"))
    return "windows";
  if (os === "linux" || os.includes("linux")) return "linux";
  return "other";
}

/** Synchronous best-effort detection used before app_info resolves. */
export function detectOs(): Os {
  if (typeof document !== "undefined") {
    const fromBoot = document.documentElement.dataset.platform;
    if (fromBoot) return normalizeOs(fromBoot);
  }
  if (typeof navigator === "undefined") return "other";
  return normalizeOs(`${navigator.userAgent} ${navigator.platform ?? ""}`);
}

export function modifierLabel(os: Os): string {
  return os === "macos" ? "⌘" : "Ctrl";
}

export function matchesModifier(
  event: Pick<KeyboardEvent, "metaKey" | "ctrlKey">,
  os: Os,
): boolean {
  return os === "macos"
    ? event.metaKey && !event.ctrlKey
    : event.ctrlKey && !event.metaKey;
}

export function isEditableTarget(target: EventTarget | null): boolean {
  return (
    target instanceof Element &&
    Boolean(
      target.closest(
        'input, textarea, select, [contenteditable="true"], [role="textbox"], [role="combobox"], .selectable',
      ),
    )
  );
}

/** True while a Radix dialog or alert dialog owns the keyboard. */
export function isModalOpen(): boolean {
  return (
    typeof document !== "undefined" &&
    document.querySelector(
      '[role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"]',
    ) !== null
  );
}
