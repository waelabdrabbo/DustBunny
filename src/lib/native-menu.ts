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

interface InstallOptions {
  platform: Os;
  t: (key: string) => string;
  run: (id: CommandId) => void;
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
  | "CloseWindow";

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
}: InstallOptions): Promise<void> {
  if (platform !== "macos" || !isTauri()) return;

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
    closeWindow,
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
    predefined("CloseWindow", t("menu.close")),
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
      await commandItem("new-scan", t("menu.newScan"), run, "CmdOrCtrl+N"),
      await commandItem(
        "open-folder",
        t("menu.openFolder"),
        run,
        "CmdOrCtrl+O",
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
      await commandItem("scan", t("nav.scan"), run),
      await commandItem("cleanup", t("nav.cleanup"), run),
      await commandItem("debloat", t("nav.debloat"), run),
      await commandItem("history", t("nav.history"), run),
      await separator(),
      await commandItem("search", t("common.search"), run, "CmdOrCtrl+K"),
      await commandItem(
        "shortcuts",
        t("menu.keyboardShortcuts"),
        run,
        "CmdOrCtrl+/",
      ),
    ],
  });

  const windowMenu = await Submenu.new({
    text: t("menu.window"),
    items: [minimize, zoom, await separator(), closeWindow],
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
            { id: "close-window", label: t("menu.close") },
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
