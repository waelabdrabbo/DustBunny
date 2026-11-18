import {
  Menu,
  MenuItem,
  PredefinedMenuItem,
  Submenu,
} from "@tauri-apps/api/menu";
import type { CommandId } from "./commands";
import { isTauri } from "./api";
import { e2eState, type MenuModel } from "./e2e";
import type { Os } from "./platform";

export interface RecentScan {
  id: string;
  label: string;
}

interface InstallOptions {
  platform: Os;
  t: (key: string) => string;
  run: (id: CommandId) => void;
  /** Recorded locations the File menu can reopen. */
  recent?: RecentScan[];
  openRecent?: (id: string) => void;
}

export interface NativeMenuController {
  /** Greys out commands the current surface cannot run. */
  setEnabled(entries: Partial<Record<CommandId, boolean>>): Promise<void>;
  close(): Promise<void>;
}

type PredefinedKind =
  | "Services"
  | "Hide"
  | "HideOthers"
  | "ShowAll"
  | "Quit"
  | "Undo"
  | "Redo"
  | "Cut"
  | "Copy"
  | "Paste"
  | "SelectAll"
  | "Minimize"
  | "Maximize"
  | "CloseWindow"
  | "BringAllToFront";

let currentMenu: Menu | null = null;

/**
 * Predefined items keep their native behavior (hide, quit, standard clipboard)
 * while taking a localized label, because macOS otherwise renders English.
 */
function predefined(
  item: PredefinedKind,
  text: string,
): Promise<PredefinedMenuItem> {
  return PredefinedMenuItem.new({ item, text });
}

function separator(): Promise<PredefinedMenuItem> {
  return PredefinedMenuItem.new({ item: "Separator" });
}

/**
 * Builds the macOS application menu. Windows/Linux keep their native frame and
 * no menu bar in this phase; the command-bus wiring is shared when that lands.
 */
export async function installApplicationMenu({
  platform,
  t,
  run,
  recent = [],
  openRecent,
}: InstallOptions): Promise<NativeMenuController | null> {
  if (platform !== "macos" || !isTauri()) return null;

  const items = new Map<string, MenuItem>();

  const commandItem = async (
    id: CommandId,
    label: string,
    accelerator?: string,
  ): Promise<MenuItem> => {
    let item: MenuItem;
    try {
      item = await MenuItem.new({
        id,
        text: label,
        accelerator,
        action: () => run(id),
      });
    } catch {
      // An unsupported accelerator should not remove the command.
      item = await MenuItem.new({ id, text: label, action: () => run(id) });
    }
    items.set(id, item);
    return item;
  };

  const [
    about,
    services,
    hide,
    hideOthers,
    showAll,
    quit,
    undo,
    redo,
    cut,
    copy,
    paste,
    selectAll,
    minimize,
    zoom,
    closeFile,
    bringAllToFront,
  ] = await Promise.all([
    PredefinedMenuItem.new({
      item: { About: { name: t("app.name"), version: "0.1.0" } },
      text: t("menu.about"),
    }),
    predefined("Services", t("menu.services")),
    predefined("Hide", t("menu.hide")),
    predefined("HideOthers", t("menu.hideOthers")),
    predefined("ShowAll", t("menu.showAll")),
    predefined("Quit", t("menu.quit")),
    predefined("Undo", t("menu.undo")),
    predefined("Redo", t("menu.redo")),
    predefined("Cut", t("menu.cut")),
    predefined("Copy", t("menu.copy")),
    predefined("Paste", t("menu.paste")),
    predefined("SelectAll", t("menu.selectAll")),
    predefined("Minimize", t("menu.minimize")),
    predefined("Maximize", t("menu.zoom")),
    predefined("CloseWindow", t("menu.close")),
    predefined("BringAllToFront", t("menu.bringAllToFront")),
  ]);

  const appMenu = await Submenu.new({
    text: t("app.name"),
    items: [
      about,
      await separator(),
      await commandItem("settings", t("menu.settings"), "CmdOrCtrl+,"),
      await separator(),
      services,
      await separator(),
      hide,
      hideOthers,
      showAll,
      await separator(),
      quit,
    ],
  });

  const recentItems: (MenuItem | PredefinedMenuItem)[] = [];
  for (const scan of recent) {
    try {
      recentItems.push(
        await MenuItem.new({
          id: `open-recent:${scan.id}`,
          text: scan.label,
          action: () => openRecent?.(scan.id),
        }),
      );
    } catch {
      // A stale record should not block the menu.
    }
  }

  const recentMenu =
    recentItems.length > 0
      ? await Submenu.new({
          text: t("menu.openRecent"),
          items: recentItems,
        })
      : null;

  const fileMenu = await Submenu.new({
    text: t("menu.file"),
    items: [
      await commandItem("new-scan", t("menu.newScan"), "CmdOrCtrl+N"),
      await commandItem("open-folder", t("menu.openFolder"), "CmdOrCtrl+O"),
      ...(recentMenu ? [recentMenu] : []),
      await separator(),
      await commandItem("quick-look", t("menu.quickLook")),
      await commandItem("reveal", t("menu.reveal"), "Shift+CmdOrCtrl+R"),
      await commandItem("copy-path", t("menu.copyPath")),
      await commandItem(
        "move-to-trash",
        t("menu.moveToTrash"),
        "CmdOrCtrl+Backspace",
      ),
      await separator(),
      closeFile,
    ],
  });

  const editMenu = await Submenu.new({
    text: t("menu.edit"),
    items: [undo, redo, await separator(), cut, copy, paste, selectAll],
  });

  const viewMenu = await Submenu.new({
    text: t("menu.view"),
    items: [
      await commandItem("sunburst", t("chart.sunburst")),
      await commandItem("treemap", t("chart.treemap")),
      await commandItem("live", t("scan.liveUpdates")),
      await separator(),
      await commandItem("scan", t("nav.scan")),
      await commandItem("cleanup", t("nav.cleanup")),
      await commandItem("debloat", t("nav.debloat")),
      await commandItem("history", t("nav.history")),
      await separator(),
      await commandItem("search", t("common.search"), "CmdOrCtrl+K"),
      await commandItem(
        "shortcuts",
        t("menu.keyboardShortcuts"),
        "CmdOrCtrl+/",
      ),
    ],
  });

  const windowMenu = await Submenu.new({
    text: t("menu.window"),
    items: [minimize, zoom, await separator(), bringAllToFront],
  });

  const helpMenu = await Submenu.new({
    text: t("menu.help"),
    items: [await commandItem("help", t("menu.appHelp"), "F1")],
  });

  const menu = await Menu.new({
    items: [appMenu, fileMenu, editMenu, viewMenu, windowMenu, helpMenu],
  });

  await menu.setAsAppMenu();

  if (currentMenu) {
    try {
      await currentMenu.close();
    } catch {
      // the previous menu may already be gone
    }
  }
  currentMenu = menu;

  const state = e2eState();
  if (state) {
    const model: MenuModel = {
      sections: [
        {
          title: t("app.name"),
          items: [
            { id: "about", label: t("menu.about") },
            {
              id: "settings",
              label: t("menu.settings"),
              accelerator: "CmdOrCtrl+,",
            },
            { id: "services", label: t("menu.services") },
            { id: "hide", label: t("menu.hide") },
            { id: "hide-others", label: t("menu.hideOthers") },
            { id: "show-all", label: t("menu.showAll") },
            { id: "quit", label: t("menu.quit") },
          ],
        },
        {
          title: t("menu.file"),
          items: [
            {
              id: "new-scan",
              label: t("menu.newScan"),
              accelerator: "CmdOrCtrl+N",
            },
            {
              id: "open-folder",
              label: t("menu.openFolder"),
              accelerator: "CmdOrCtrl+O",
            },
            ...recent.map((scan) => ({
              id: `open-recent:${scan.id}`,
              label: scan.label,
            })),
            { id: "quick-look", label: t("menu.quickLook") },
            {
              id: "reveal",
              label: t("menu.reveal"),
              accelerator: "Shift+CmdOrCtrl+R",
            },
            { id: "copy-path", label: t("menu.copyPath") },
            { id: "move-to-trash", label: t("menu.moveToTrash") },
            { id: "close-window", label: t("menu.close") },
          ],
        },
        {
          title: t("menu.edit"),
          items: [
            { id: "undo", label: t("menu.undo") },
            { id: "redo", label: t("menu.redo") },
            { id: "cut", label: t("menu.cut") },
            { id: "copy", label: t("menu.copy") },
            { id: "paste", label: t("menu.paste") },
            { id: "select-all", label: t("menu.selectAll") },
          ],
        },
        {
          title: t("menu.view"),
          items: [
            { id: "sunburst", label: t("chart.sunburst") },
            { id: "treemap", label: t("chart.treemap") },
            { id: "live", label: t("scan.liveUpdates") },
            { id: "scan", label: t("nav.scan") },
            { id: "cleanup", label: t("nav.cleanup") },
            { id: "debloat", label: t("nav.debloat") },
            { id: "history", label: t("nav.history") },
            {
              id: "search",
              label: t("common.search"),
              accelerator: "CmdOrCtrl+K",
            },
            {
              id: "shortcuts",
              label: t("menu.keyboardShortcuts"),
              accelerator: "CmdOrCtrl+/",
            },
          ],
        },
        {
          title: t("menu.window"),
          items: [
            { id: "minimize", label: t("menu.minimize") },
            { id: "zoom", label: t("menu.zoom") },
            { id: "bring-all-to-front", label: t("menu.bringAllToFront") },
          ],
        },
        {
          title: t("menu.help"),
          items: [{ id: "help", label: t("menu.appHelp"), accelerator: "F1" }],
        },
      ],
    };
    state.menu = model;
  }

  return {
    async setEnabled(entries) {
      await Promise.all(
        Object.entries(entries).map(([id, enabled]) => {
          const item = items.get(id);
          if (!item || enabled === undefined) return Promise.resolve();
          return item.setEnabled(enabled).catch(() => {});
        }),
      );
    },
    async close() {
      try {
        await menu.close();
      } catch {
        // the menu may already be gone
      }
    },
  };
}
