import { isEditableTarget, matchesModifier, type Os } from "./platform";

export type CommandId =
  | "search"
  | "new-scan"
  | "open-folder"
  | "settings"
  | "help"
  | "shortcuts"
  | "scan"
  | "status"
  | "cleanup"
  | "apps"
  | "runtimes"
  | "debloat"
  | "quick-look"
  | "reveal"
  | "copy-path"
  | "move-to-trash"
  | "sunburst"
  | "treemap"
  | "live";

type Handlers = Partial<Record<CommandId, () => void>>;

let handlers: Handlers = {};

/** Commands a mounted surface provides while it is on screen. */
const transient = new Map<CommandId, () => void>();

export function installCommands(next: Handlers): void {
  handlers = next;
}

/**
 * A page registers the commands that only make sense while it is mounted. The
 * menu reads the same bus, so an item and its shortcut cannot drift apart.
 */
export function registerCommand(id: CommandId, run: () => void): () => void {
  transient.set(id, run);
  return () => {
    if (transient.get(id) === run) transient.delete(id);
  };
}

export function runCommand(id: CommandId): void {
  const own = handlers[id];
  if (own) {
    own();
    return;
  }
  transient.get(id)?.();
}

interface ShortcutEvent {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  target: EventTarget | null;
  defaultPrevented: boolean;
}

interface ShortcutContext {
  platform: Os;
  modalOpen: boolean;
}

/**
 * Maps a key event to an app command. Pure so the modal/select/OS-modifier
 * rules can be unit tested without a browser.
 */
export function resolveShortcut(
  event: ShortcutEvent,
  { platform, modalOpen }: ShortcutContext,
): CommandId | null {
  if (modalOpen || event.defaultPrevented) return null;

  const key = event.key.toLowerCase();
  const typing = isEditableTarget(event.target);
  const mod = matchesModifier(event, platform);

  if (mod && !event.altKey) {
    if (key === "k") return typing ? null : "search";
    if (key === "n") return typing ? null : "new-scan";
    if (key === "o") return typing ? null : "open-folder";
    if (event.key === ",") return "settings";
    if (event.key === "/") return "shortcuts";
  }

  if (!typing && !event.altKey && !mod) {
    if (event.key === "F1") return "help";
    if (event.key === "?") return "shortcuts";
  }

  return null;
}
