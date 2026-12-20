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

/** The app draws its own title row here: macOS overlays it, Windows and Linux have no native frame. */
export function drawsTitleRow(os: Os): boolean {
  return os === "macos" || os === "windows" || os === "linux";
}

/** No native frame, so the window draws its own minimize, maximize and close. */
export function drawsCaptionButtons(os: Os): boolean {
  return os === "windows" || os === "linux";
}

export function pathSeparator(os: Os): string {
  return os === "windows" ? "\\" : "/";
}

export function modifierLabel(os: Os): string {
  return os === "macos" ? "⌘" : "Ctrl";
}

/**
 * Renders a normalized global-shortcut chord such as `CommandOrControl+Shift+K`
 * the way the platform writes shortcuts: `⇧⌘K` on macOS, `Ctrl+Shift+K` on
 * Windows and Linux.
 */
export function formatShortcutChord(
  chord: string | null | undefined,
  os: Os,
): string {
  if (!chord) return "";
  let command = false;
  let control = false;
  let alt = false;
  let shift = false;
  let key = "";
  for (const raw of chord.split("+")) {
    const part = raw.trim();
    if (!part) continue;
    switch (part.toLowerCase()) {
      case "commandorcontrol":
      case "cmdorctrl":
      case "cmd":
      case "command":
      case "meta":
      case "super":
        command = true;
        break;
      case "control":
      case "ctrl":
        control = true;
        break;
      case "alt":
      case "option":
      case "opt":
        alt = true;
        break;
      case "shift":
        shift = true;
        break;
      default:
        key = part;
    }
  }

  if (os === "macos") {
    return `${control ? "⌃" : ""}${alt ? "⌥" : ""}${shift ? "⇧" : ""}${
      command ? "⌘" : ""
    }${key}`;
  }
  const modifiers = new Set<string>();
  if (command) modifiers.add("Ctrl");
  if (control) modifiers.add("Ctrl");
  if (alt) modifiers.add("Alt");
  if (shift) modifiers.add("Shift");
  return [...modifiers, key].filter(Boolean).join("+");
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
