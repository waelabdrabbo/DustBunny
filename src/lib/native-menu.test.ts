import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { e2eState } from "./e2e";

type FakeEntry = FakeMenuItem | FakePredefined | FakeSubmenu;

class FakeMenuItem {
  readonly kind = "item" as const;
  readonly id: string;
  readonly text: string;
  readonly accelerator?: string;
  readonly action?: () => void;
  enabled = true;

  constructor(opts: {
    id?: string;
    text: string;
    accelerator?: string;
    action?: () => void;
  }) {
    this.id = opts.id ?? opts.text;
    this.text = opts.text;
    this.accelerator = opts.accelerator;
    this.action = opts.action;
  }

  async setEnabled(enabled: boolean): Promise<void> {
    this.enabled = enabled;
  }

  static async new(opts: {
    id?: string;
    text: string;
    accelerator?: string;
    action?: () => void;
  }): Promise<FakeMenuItem> {
    return new FakeMenuItem(opts);
  }
}

let nextSeparator = 0;

class FakePredefined {
  readonly kind = "predefined" as const;
  readonly id: string;
  readonly item: unknown;
  readonly text?: string;

  constructor(opts: { item: unknown; text?: string }) {
    this.item = opts.item;
    this.text = opts.text;
    this.id =
      opts.item === "Separator"
        ? `separator:${++nextSeparator}`
        : `predefined:${String(opts.text ?? opts.item)}`;
  }

  static async new(opts: {
    item: unknown;
    text?: string;
  }): Promise<FakePredefined> {
    return new FakePredefined(opts);
  }
}

class FakeSubmenu {
  readonly kind = "submenu" as const;
  readonly text: string;
  readonly items: FakeEntry[];

  constructor(opts: { text: string; items?: FakeEntry[] }) {
    this.text = opts.text;
    this.items = [...(opts.items ?? [])];
  }

  async insert(
    items: FakeEntry | FakeEntry[],
    position: number,
  ): Promise<void> {
    const list = Array.isArray(items) ? items : [items];
    this.items.splice(position, 0, ...list);
  }

  async remove(item: FakeEntry): Promise<void> {
    const index = this.items.indexOf(item);
    if (index >= 0) this.items.splice(index, 1);
  }

  static async new(opts: {
    text: string;
    items?: FakeEntry[];
  }): Promise<FakeSubmenu> {
    return new FakeSubmenu(opts);
  }
}

let activeAppMenu: FakeMenu | null = null;

function setActiveAppMenu(menu: FakeMenu): void {
  activeAppMenu = menu;
}

class FakeMenu {
  readonly items: FakeSubmenu[];
  closed = false;

  constructor(opts: { items?: FakeSubmenu[] }) {
    this.items = [...(opts.items ?? [])];
  }

  async setAsAppMenu(): Promise<void> {
    setActiveAppMenu(this);
  }

  async close(): Promise<void> {
    this.closed = true;
  }

  static async new(opts: { items?: FakeSubmenu[] }): Promise<FakeMenu> {
    return new FakeMenu(opts);
  }
}

vi.mock("@tauri-apps/api/menu", () => ({
  Menu: FakeMenu,
  MenuItem: FakeMenuItem,
  PredefinedMenuItem: FakePredefined,
  Submenu: FakeSubmenu,
}));

vi.mock("./api", () => ({
  isTauri: () => true,
}));

const { installApplicationMenu } = await import("./native-menu");

const t = (key: string) => key;

function viewSubmenu(): FakeSubmenu {
  const submenu = activeAppMenu?.items.find((sub) => sub.text === "menu.view");
  if (!submenu) throw new Error("View submenu not installed");
  return submenu;
}

function viewItemIds(): string[] {
  return viewSubmenu().items.map((entry) =>
    entry.kind === "predefined" && entry.item === "Separator"
      ? "---"
      : entry.kind === "submenu"
        ? entry.text
        : entry.id,
  );
}

function e2eViewIds(): string[] {
  const viewSection = e2eState()?.menu?.sections.find(
    (section) => section.title === "menu.view",
  );
  return (viewSection?.items ?? []).map((item) => item.id);
}

describe("native-menu", () => {
  beforeEach(() => {
    activeAppMenu = null;
    nextSeparator = 0;
  });

  afterEach(async () => {
    await activeAppMenu?.close();
    activeAppMenu = null;
  });

  it("omits chart switches and live updates when no scan is open", async () => {
    const controller = await installApplicationMenu({
      platform: "macos",
      t,
      run: vi.fn(),
    });
    expect(controller).not.toBeNull();
    expect(viewItemIds()).toEqual([
      "scan",
      "status",
      "cleanup",
      "apps",
      "runtimes",
      "debloat",
      "---",
      "search",
      "shortcuts",
    ]);
    expect(e2eViewIds()).toEqual([
      "scan",
      "status",
      "cleanup",
      "apps",
      "runtimes",
      "debloat",
      "search",
      "shortcuts",
    ]);
  });

  it("shows and hides scan-only View items as a scan opens and closes", async () => {
    const controller = await installApplicationMenu({
      platform: "macos",
      t,
      run: vi.fn(),
    });
    expect(controller).not.toBeNull();

    await controller!.setScanView({ chart: true, live: true });
    expect(viewItemIds()).toEqual([
      "sunburst",
      "treemap",
      "live",
      "---",
      "scan",
      "status",
      "cleanup",
      "apps",
      "runtimes",
      "debloat",
      "---",
      "search",
      "shortcuts",
    ]);
    expect(e2eViewIds()).toEqual([
      "sunburst",
      "treemap",
      "live",
      "scan",
      "status",
      "cleanup",
      "apps",
      "runtimes",
      "debloat",
      "search",
      "shortcuts",
    ]);

    await controller!.setScanView({ chart: true, live: false });
    expect(viewItemIds()).toEqual([
      "sunburst",
      "treemap",
      "---",
      "scan",
      "status",
      "cleanup",
      "apps",
      "runtimes",
      "debloat",
      "---",
      "search",
      "shortcuts",
    ]);
    expect(e2eViewIds()).toEqual([
      "sunburst",
      "treemap",
      "scan",
      "status",
      "cleanup",
      "apps",
      "runtimes",
      "debloat",
      "search",
      "shortcuts",
    ]);

    await controller!.setScanView({ chart: false, live: false });
    expect(viewItemIds()).toEqual([
      "scan",
      "status",
      "cleanup",
      "apps",
      "runtimes",
      "debloat",
      "---",
      "search",
      "shortcuts",
    ]);
    expect(e2eViewIds()).toEqual([
      "scan",
      "status",
      "cleanup",
      "apps",
      "runtimes",
      "debloat",
      "search",
      "shortcuts",
    ]);
  });

  it("respects initial scanView when reinstalling while a scan is open", async () => {
    const controller = await installApplicationMenu({
      platform: "macos",
      t,
      run: vi.fn(),
      scanView: { chart: true, live: true },
    });
    expect(controller).not.toBeNull();
    expect(viewItemIds().slice(0, 4)).toEqual([
      "sunburst",
      "treemap",
      "live",
      "---",
    ]);
  });

  it("serializes rapid setScanView transitions without duplicating items", async () => {
    const controller = await installApplicationMenu({
      platform: "macos",
      t,
      run: vi.fn(),
    });
    expect(controller).not.toBeNull();

    const p1 = controller!.setScanView({ chart: true, live: true });
    const p2 = controller!.setScanView({ chart: false, live: false });
    const p3 = controller!.setScanView({ chart: true, live: false });
    await Promise.all([p1, p2, p3]);

    expect(viewItemIds()).toEqual([
      "sunburst",
      "treemap",
      "---",
      "scan",
      "status",
      "cleanup",
      "apps",
      "runtimes",
      "debloat",
      "---",
      "search",
      "shortcuts",
    ]);
  });

  it("toggles enabled state on File menu row commands", async () => {
    const controller = await installApplicationMenu({
      platform: "macos",
      t,
      run: vi.fn(),
    });
    expect(controller).not.toBeNull();

    await controller!.setEnabled({
      "quick-look": false,
      reveal: false,
      "copy-path": true,
      "move-to-trash": false,
    });

    const fileMenu = activeAppMenu!.items.find(
      (sub) => sub.text === "menu.file",
    )!;
    const byId = new Map(
      fileMenu.items
        .filter((entry): entry is FakeMenuItem => entry.kind === "item")
        .map((entry) => [entry.id, entry]),
    );
    expect(byId.get("quick-look")?.enabled).toBe(false);
    expect(byId.get("reveal")?.enabled).toBe(false);
    expect(byId.get("copy-path")?.enabled).toBe(true);
    expect(byId.get("move-to-trash")?.enabled).toBe(false);
  });
});
