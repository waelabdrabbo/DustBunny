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

export interface ScanViewMenuState {
  chart: boolean;
  live: boolean;
}

interface InstallOptions {
  platform: Os;
  t: (key: string) => string;
  run: (id: CommandId) => void;
  /** Recorded locations the File menu can reopen. */
  recent?: RecentScan[];
  openRecent?: (id: string) => void;
  /** Initial visibility of scan-only items in the View menu. */
  scanView?: ScanViewMenuState;
}

export interface NativeMenuController {
  /** Greys out commands the current surface cannot run. */
  setEnabled(entries: Partial<Record<CommandId, boolean>>): Promise<void>;
  /** Shows or hides scan-only items at the top of the View menu. */
  setScanView(state: ScanViewMenuState): Promise<void>;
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
  scanView = { chart: false, live: false },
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
    sepApp1,
    sepApp2,
    sepApp3,
    sepApp4,
    sepFile1,
    sepFile2,
    sepEdit1,
    sepView1,
    sepView2,
    sepWindow1,
    itemSettings,
    itemNewScan,
    itemOpenFolder,
    itemQuickLook,
    itemReveal,
    itemCopyPath,
    itemMoveToTrash,
    itemSunburst,
    itemTreemap,
    itemLive,
    itemScan,
    itemStatus,
    itemCleanup,
    itemApps,
    itemRuntimes,
    itemDebloat,
    itemSearch,
    itemShortcuts,
    itemHelp,
    recentEntries,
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
    separator(),
    separator(),
    separator(),
    separator(),
    separator(),
    separator(),
    separator(),
    separator(),
    separator(),
    separator(),
    commandItem("settings", t("menu.settings"), "CmdOrCtrl+,"),
    commandItem("new-scan", t("menu.newScan"), "CmdOrCtrl+N"),
    commandItem("open-folder", t("menu.openFolder"), "CmdOrCtrl+O"),
    commandItem("quick-look", t("menu.quickLook")),
    commandItem("reveal", t("menu.reveal"), "Shift+CmdOrCtrl+R"),
    commandItem("copy-path", t("menu.copyPath")),
    commandItem("move-to-trash", t("menu.moveToTrash"), "CmdOrCtrl+Backspace"),
    commandItem("sunburst", t("chart.sunburst")),
    commandItem("treemap", t("chart.treemap")),
    commandItem("live", t("scan.liveUpdates")),
    commandItem("scan", t("nav.scan")),
    commandItem("status", t("nav.status")),
    commandItem("cleanup", t("nav.cleanup")),
    commandItem("apps", t("nav.apps")),
    commandItem("runtimes", t("nav.runtimes")),
    commandItem("debloat", t("nav.debloat")),
    commandItem("search", t("common.search"), "CmdOrCtrl+K"),
    commandItem("shortcuts", t("menu.keyboardShortcuts"), "CmdOrCtrl+/"),
    commandItem("help", t("menu.appHelp"), "F1"),
    Promise.all(
      recent.map((scan) =>
        MenuItem.new({
          id: `open-recent:${scan.id}`,
          text: scan.label,
          action: () => openRecent?.(scan.id),
        }).catch(() => null),
      ),
    ),
  ]);

  const recentItems: (MenuItem | PredefinedMenuItem)[] = recentEntries.filter(
    (entry): entry is MenuItem => entry !== null,
  );

  const recentMenu =
    recentItems.length > 0
      ? await Submenu.new({
          text: t("menu.openRecent"),
          items: recentItems,
        })
      : null;

  const scanViewItemsFor = ({
    chart,
    live,
  }: ScanViewMenuState): (MenuItem | PredefinedMenuItem)[] => {
    const next: (MenuItem | PredefinedMenuItem)[] = [];
    if (chart) next.push(itemSunburst, itemTreemap);
    if (live) next.push(itemLive);
    if (next.length > 0) next.push(sepView1);
    return next;
  };

  const viewModelItemsFor = ({ chart, live }: ScanViewMenuState) => [
    ...(chart
      ? [
          { id: "sunburst", label: t("chart.sunburst") },
          { id: "treemap", label: t("chart.treemap") },
        ]
      : []),
    ...(live ? [{ id: "live", label: t("scan.liveUpdates") }] : []),
    { id: "scan", label: t("nav.scan") },
    { id: "status", label: t("nav.status") },
    { id: "cleanup", label: t("nav.cleanup") },
    { id: "apps", label: t("nav.apps") },
    { id: "runtimes", label: t("nav.runtimes") },
    { id: "debloat", label: t("nav.debloat") },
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
  ];

  let attachedScanView = scanViewItemsFor(scanView);

  const [appMenu, fileMenu, editMenu, viewMenu, windowMenu, helpMenu] =
    await Promise.all([
      Submenu.new({
        text: t("app.name"),
        items: [
          about,
          sepApp1,
          itemSettings,
          sepApp2,
          services,
          sepApp3,
          hide,
          hideOthers,
          showAll,
          sepApp4,
          quit,
        ],
      }),
      Submenu.new({
        text: t("menu.file"),
        items: [
          itemNewScan,
          itemOpenFolder,
          ...(recentMenu ? [recentMenu] : []),
          sepFile1,
          itemQuickLook,
          itemReveal,
          itemCopyPath,
          itemMoveToTrash,
          sepFile2,
          closeFile,
        ],
      }),
      Submenu.new({
        text: t("menu.edit"),
        items: [undo, redo, sepEdit1, cut, copy, paste, selectAll],
      }),
      Submenu.new({
        text: t("menu.view"),
        items: [
          ...attachedScanView,
          itemScan,
          itemStatus,
          itemCleanup,
          itemApps,
          itemRuntimes,
          itemDebloat,
          sepView2,
          itemSearch,
          itemShortcuts,
        ],
      }),
      Submenu.new({
        text: t("menu.window"),
        items: [minimize, zoom, sepWindow1, bringAllToFront],
      }),
      Submenu.new({
        text: t("menu.help"),
        items: [itemHelp],
      }),
    ]);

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
  let model: MenuModel | null = null;
  if (state) {
    model = {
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
          items: viewModelItemsFor(scanView),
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

  let closed = false;
  let viewQueue: Promise<void> = Promise.resolve();

  return {
    async setEnabled(entries) {
      if (closed) return;
      await Promise.all(
        Object.entries(entries).map(([id, enabled]) => {
          const item = items.get(id);
          if (!item || enabled === undefined) return Promise.resolve();
          return item.setEnabled(enabled).catch(() => {});
        }),
      );
    },
    setScanView(next) {
      const update = async () => {
        if (closed) return;
        const desired = scanViewItemsFor(next);
        const unchanged =
          desired.length === attachedScanView.length &&
          desired.every((item, index) => item === attachedScanView[index]);
        if (unchanged) return;
        for (const item of attachedScanView) {
          await viewMenu.remove(item).catch(() => {});
        }
        if (desired.length > 0) {
          await viewMenu.insert(desired, 0).catch(() => {});
        }
        attachedScanView = desired;
        if (model && state?.menu === model) {
          const viewSection = model.sections[3];
          if (viewSection) viewSection.items = viewModelItemsFor(next);
        }
      };
      viewQueue = viewQueue.then(update, update);
      return viewQueue;
    },
    async close() {
      closed = true;
      try {
        await menu.close();
      } catch {
        // the menu may already be gone
      }
    },
  };
}
