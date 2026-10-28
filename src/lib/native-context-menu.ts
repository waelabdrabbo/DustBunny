import { LogicalPosition } from "@tauri-apps/api/dpi";
import { Menu, MenuItem, PredefinedMenuItem } from "@tauri-apps/api/menu";
import { isTauri } from "./api";
import { e2eState } from "./e2e";

export interface ContextMenuItem {
  id?: string;
  label?: string;
  action?: () => void;
  enabled?: boolean;
  separator?: boolean;
}

interface OpenOptions {
  target: string;
  x: number;
  y: number;
  items: ContextMenuItem[];
}

/**
 * Opens a real OS menu (NSMenu on macOS). The dev harness records the model
 * and can suppress the native popup so assertions do not block on an open menu.
 */
export async function openNativeContextMenu({
  target,
  x,
  y,
  items,
}: OpenOptions): Promise<void> {
  const state = e2eState();
  if (state) {
    state.lastContextMenu = {
      target,
      items: items
        .filter((item) => !item.separator)
        .map((item, index) => ({
          id: item.id ?? `item-${index}`,
          label: item.label ?? "",
        })),
    };
    if (state.suppressNativeMenu) return;
  }

  if (!isTauri()) return;

  const nativeItems = await Promise.all(
    items.map((item) => {
      if (item.separator) return PredefinedMenuItem.new({ item: "Separator" });
      return MenuItem.new({
        id: item.id,
        text: item.label ?? "",
        enabled: item.enabled ?? true,
        action: item.action,
      });
    }),
  );

  const menu = await Menu.new({ items: nativeItems });
  try {
    await menu.popup(new LogicalPosition(x, y));
  } finally {
    await menu.close();
  }
}

/** Builds a React context-menu handler for one row/card target. */
export function createContextMenuHandler(target: string, items: ContextMenuItem[]) {
  return (event: React.MouseEvent) => {
    event.preventDefault();
    event.stopPropagation();
    void openNativeContextMenu({
      target,
      x: event.clientX,
      y: event.clientY,
      items,
    }).catch((error) => console.warn("context menu unavailable", error));
  };
}

export function copyPath(path: string): Promise<void> {
  return navigator.clipboard.writeText(path);
}
