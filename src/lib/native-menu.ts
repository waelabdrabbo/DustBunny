import { Menu, MenuItem, PredefinedMenuItem, Submenu } from "@tauri-apps/api/menu";
import type { CommandId } from "./commands";
import { isTauri } from "./api";
import { e2eState, type MenuModel } from "./e2e";
import type { Os } from "./platform";

interface InstallOptions {
  platform: Os;
  t: (key: string) => string;
  run: (id: CommandId) => void;
}

let currentMenu: Menu | null = null;

async function commandItem(
  id: CommandId,
  label: string,
  run: (id: CommandId) => void,
  accelerator?: string,
): Promise<MenuItem> {
  try {
    return await MenuItem.new({
      id,
      text: label,
      accelerator,
      action: () => run(id),
    });
  } catch {
    // An unsupported accelerator should not remove the command.
    return MenuItem.new({ id, text: label, action: () => run(id) });
  }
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
}: InstallOptions): Promise<void> {
  if (platform !== "macos" || !isTauri()) return;

  const [about, services, hide, hideOthers, showAll, quit, undo, redo, cut, copy, paste, selectAll, minimize, maximize] =
    await Promise.all([
      PredefinedMenuItem.new({ item: { About: { name: t("app.name"), version: "0.1.0" } } }),
      PredefinedMenuItem.new({ item: "Services" }),
      PredefinedMenuItem.new({ item: "Hide" }),
      PredefinedMenuItem.new({ item: "HideOthers" }),
      PredefinedMenuItem.new({ item: "ShowAll" }),
      PredefinedMenuItem.new({ item: "Quit" }),
      PredefinedMenuItem.new({ item: "Undo" }),
      PredefinedMenuItem.new({ item: "Redo" }),
      PredefinedMenuItem.new({ item: "Cut" }),
      PredefinedMenuItem.new({ item: "Copy" }),
      PredefinedMenuItem.new({ item: "Paste" }),
      PredefinedMenuItem.new({ item: "SelectAll" }),
      PredefinedMenuItem.new({ item: "Minimize" }),
      PredefinedMenuItem.new({ item: "Maximize" }),
    ]);

  const appMenu = await Submenu.new({
    text: t("app.name"),
    items: [
      about,
      await separator(),
      await commandItem("settings", t("menu.settings"), run, "CmdOrCtrl+,"),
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

  const fileMenu = await Submenu.new({
    text: t("menu.file"),
    items: [
      await commandItem("new-scan", t("menu.newScan"), run, "CmdOrCtrl+O"),
      await separator(),
      await PredefinedMenuItem.new({ item: "CloseWindow" }),
    ],
  });

  const editMenu = await Submenu.new({
    text: t("menu.edit"),
    items: [
      undo,
      redo,
      await separator(),
      cut,
      copy,
      paste,
      selectAll,
    ],
  });

  const viewMenu = await Submenu.new({
    text: t("menu.view"),
    items: [
      await commandItem("scan", t("nav.scan"), run),
      await commandItem("cleanup", t("nav.cleanup"), run),
      await commandItem("history", t("nav.history"), run),
      await separator(),
      await commandItem("search", t("common.search"), run, "CmdOrCtrl+K"),
      await commandItem("shortcuts", t("menu.keyboardShortcuts"), run, "CmdOrCtrl+/"),
    ],
  });

  const windowMenu = await Submenu.new({
    text: t("menu.window"),
    items: [
      minimize,
      maximize,
      await separator(),
      await PredefinedMenuItem.new({ item: "CloseWindow" }),
    ],
  });

  const helpMenu = await Submenu.new({
    text: t("menu.help"),
    items: [await commandItem("help", t("menu.appHelp"), run, "F1")],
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
            { id: "settings", label: t("menu.settings"), accelerator: "CmdOrCtrl+," },
          ],
        },
        {
          title: t("menu.file"),
          items: [
            { id: "new-scan", label: t("menu.newScan"), accelerator: "CmdOrCtrl+O" },
            { id: "close-window", label: t("menu.closeWindow") },
          ],
        },
        {
          title: t("menu.view"),
          items: [
            { id: "scan", label: t("nav.scan") },
            { id: "cleanup", label: t("nav.cleanup") },
            { id: "history", label: t("nav.history") },
            { id: "search", label: t("common.search"), accelerator: "CmdOrCtrl+K" },
            { id: "shortcuts", label: t("menu.keyboardShortcuts"), accelerator: "CmdOrCtrl+/" },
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
}
