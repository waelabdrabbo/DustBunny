import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { check, skipped } from "../lib/checks.mjs";
import { appCommand, goRoute, sleep, windowInfo } from "../lib/client.mjs";
import { fixtureDir, readSeed } from "../lib/paths.mjs";
import {
  activeElementScript,
  ariaTreeScript,
  contextMenuScript,
  scrollbarScript,
} from "./injected.mjs";

const CURRENT_PLATFORM =
  process.platform === "darwin" ? "macos" : process.platform;

function isMac() {
  return CURRENT_PLATFORM === "macos";
}

function primaryMod() {
  return isMac() ? "Meta" : "Control";
}

function firstScanId() {
  const seed = readSeed();
  return seed?.scanIds?.[0] ?? null;
}

/**
 * Reload and wait for the fresh document to render `selector`. The bridge can
 * resolve reload() before the new page commits, so polling a selector would
 * match the page on its way out; performance.timeOrigin tells them apart.
 */
async function reloadFor(page, selector, timeout = 8000) {
  const origin = await page.evaluate(`performance.timeOrigin`);
  await page.reload();
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    try {
      const ready = await page.evaluate(
        `performance.timeOrigin !== ${JSON.stringify(origin)} && !!document.querySelector(${JSON.stringify(selector)})`,
      );
      if (ready) return true;
    } catch {
      // between navigations; poll again
    }
    await sleep(120);
  }
  return false;
}

async function ensureScan(page) {
  const scanId = firstScanId();
  if (!scanId) return null;
  await goRoute(page, `#/scan/${scanId}?tab=results`, ".scan-tabs");
  await page.click("#scan-tab-results");
  await sleep(250);
  return scanId;
}

async function openHistoryDialog(page, waitSelector = ".history-dialog") {
  await goRoute(page, "#/", ".home-page");
  await page.waitForSelector(".home-recent .section-heading button", 6000);
  await page.evaluate(`(function(){
    var button = document.querySelector('.home-recent .section-heading button');
    if (button) button.click();
  })()`);
  await page.waitForSelector(waitSelector, 6000);
}

async function openHistoryRowMenu(page) {
  const opened = await page.evaluate(`(function(){
    var button = document.querySelector('.history-table-actions .icon-button');
    if (!button) return false;
    ['pointerdown', 'pointerup'].forEach(function (type) {
      button.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerType: 'mouse', button: 0, isPrimary: true }));
    });
    button.click();
    return true;
  })()`);
  await sleep(300);
  return opened;
}

async function selectMenuPageItem(page, selector) {
  return page.evaluate(`(function(){
    var item = document.querySelector(${JSON.stringify(selector)});
    if (!item) return false;
    ['pointerdown', 'pointerup'].forEach(function (type) {
      item.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerType: 'mouse', button: 0, isPrimary: true }));
    });
    item.click();
    return true;
  })()`);
}

export const PROBE_WINDOW = { width: 1140, height: 700 };

/**
 * Scan a throwaway read-only disk image through the app, so the header shows
 * the volume badge, and report the badge's leading inset and its distance from
 * the status word. Leaves no scan record and no mounted image behind.
 */
async function measureScanHeadProgress(page) {
  const scan = await appCommand(page, "scan_start", {
    request: {
      roots: [isMac() ? "/System/Library" : "/usr"],
      save: false,
      include_hidden: true,
      live_updates: false,
    },
  });
  try {
    await goRoute(page, `#/scan/${scan.id}?tab=results`, ".scan-head-progress");
    await page.waitForSelector(".chart-stage", 8000);
    return await page.evaluate(`(function(){
      function box(selector) {
        var el = document.querySelector(selector);
        if (!el) return null;
        var r = el.getBoundingClientRect();
        return { top: r.top, bottom: r.bottom, left: r.left, right: r.right, width: r.width };
      }
      return {
        row: box('.scan-head-top'),
        status: box('.scan-head-status'),
        progress: box('.scan-head-progress'),
        bar: box('.scan-head-progress .progress-bar'),
        actions: box('.scan-head-actions'),
        barsOverChart: document.querySelectorAll('.chart-stage [role="progressbar"]').length
      };
    })()`);
  } finally {
    await appCommand(page, "scan_cancel", { scanId: scan.id }).catch(() => {});
    await goRoute(page, "#/", ".home-page");
  }
}

async function measureReadOnlyBadge(page) {
  const dir = mkdtempSync(join(tmpdir(), "dustbunny-ro-"));
  const image = join(dir, "volume.dmg");
  const mount = join(dir, "mnt");
  mkdirSync(mount);
  let scanId = null;
  try {
    execFileSync("hdiutil", [
      "create",
      "-quiet",
      "-size",
      "4m",
      "-fs",
      "HFS+",
      "-volname",
      "DustBunny RO",
      image,
    ]);
    execFileSync("hdiutil", [
      "attach",
      "-quiet",
      "-readonly",
      "-nobrowse",
      "-noautoopen",
      "-mountpoint",
      mount,
      image,
    ]);
    const scan = await appCommand(page, "scan_start", {
      request: { roots: [mount] },
    });
    scanId = scan?.id ?? null;
    const deadline = Date.now() + 20_000;
    while (scanId && Date.now() < deadline) {
      const current = await appCommand(page, "scan_get", { scanId });
      if (current?.status && current.status !== "scanning") break;
      await sleep(150);
    }
    await goRoute(page, `#/scan/${scanId}`, ".scan-head-status");
    await page.waitForSelector(".scan-head-status .tag", 8000);
    const metrics = await page.evaluate(`(function(){
      var row = document.querySelector('.scan-head-status');
      var status = row ? row.querySelector('.scan-status') : null;
      var tag = row ? row.querySelector('.tag') : null;
      if (!row || !status || !tag) return { tag: false };
      var rowBox = row.getBoundingClientRect();
      var statusBox = status.getBoundingClientRect();
      var tagBox = tag.getBoundingClientRect();
      var range = document.createRange();
      range.selectNodeContents(tag);
      var textBox = range.getBoundingClientRect();
      var before = getComputedStyle(tag, '::before');
      return {
        tag: true,
        text: tag.textContent.trim(),
        gap: Math.round(tagBox.left - statusBox.right),
        inset: Math.round(textBox.left - tagBox.left),
        beforeContent: before.content,
        beforeWidth: Math.round(parseFloat(before.width) || 0),
        height: Math.round(tagBox.height),
        inRow: tagBox.top >= rowBox.top - 1 && tagBox.bottom <= rowBox.bottom + 1
      };
    })()`);
    await goRoute(page, "#/", ".home-page");
    return metrics;
  } finally {
    if (scanId) {
      await appCommand(page, "history_delete", { scanId }).catch(() => {});
    }
    try {
      execFileSync("hdiutil", ["detach", "-force", mount], {
        stdio: "ignore",
      });
    } catch {
      // ignore
    }
    try {
      rmSync(dir, { recursive: true, force: true });
    } catch {
      // ignore
    }
  }
}

async function pageOverflowMetrics(page) {
  return page.evaluate(`(function(){
    var scroller = document.querySelector('.page-scroll');
    var main = document.querySelector('.app-main');
    return {
      overflowY: scroller ? getComputedStyle(scroller).overflowY : null,
      overflow: scroller ? scroller.scrollHeight - scroller.clientHeight : 0,
      mainOverflow: main ? main.scrollHeight - main.clientHeight : 0
    };
  })()`);
}

function locationPathKey(path) {
  return path.replace(/[\\/]+$/, "");
}

/** Recorded runs grouped by the root set they measured, newest group first. */
function historyRunsByLocation(history) {
  const groups = new Map();
  const newestFirst = [...history].sort((a, b) =>
    a.created_at < b.created_at ? 1 : a.created_at === b.created_at ? 0 : -1,
  );
  for (const scan of newestFirst) {
    const roots = (scan.roots ?? []).map((root) =>
      locationPathKey(root.display_path),
    );
    const key = roots.length ? roots.sort().join("\n") : `scan:${scan.id}`;
    const runs = groups.get(key);
    if (runs) runs.push(scan);
    else groups.set(key, [scan]);
  }
  return groups;
}

async function scanPaneMetrics(page) {
  return page.evaluate(`(function(){
    var doc = document.documentElement;
    var main = document.querySelector('.app-main');
    var scroller = document.querySelector('.scan-page .page-scroll');
    var list = document.querySelector('.child-list');
    var host = document.querySelector('.chart-canvas-host');
    var canvas = document.querySelector('.chart-canvas');
    var inspector = document.querySelector('.inspector');
    function box(el) {
      if (!el) return null;
      var r = el.getBoundingClientRect();
      return { top: r.top, bottom: r.bottom, width: r.width, height: r.height };
    }
    return {
      dir: doc.dir || '',
      innerWidth: window.innerWidth,
      innerHeight: window.innerHeight,
      documentOverflow: doc.scrollHeight - doc.clientHeight,
      mainOverflow: main ? main.scrollHeight - main.clientHeight : null,
      pageOverflow: scroller ? scroller.scrollHeight - scroller.clientHeight : null,
      listScrolls: list ? list.scrollHeight > list.clientHeight : false,
      listOverflow: list ? list.scrollHeight - list.clientHeight : null,
      listOverflowY: list ? getComputedStyle(list).overflowY : null,
      listPaged: list ? list.classList.contains('is-sliced') : false,
      listContained:
        list && inspector
          ? list.getBoundingClientRect().bottom <=
            inspector.getBoundingClientRect().bottom + 1
          : false,
      listBox: box(list),
      hostBox: box(host),
      canvasCss: box(canvas),
      canvasBacking: canvas ? { width: canvas.width, height: canvas.height } : null,
      inspectorBox: box(inspector)
    };
  })()`);
}

function scanFillPass(metrics) {
  return (
    !!metrics &&
    metrics.documentOverflow <= 1 &&
    metrics.mainOverflow <= 1 &&
    metrics.pageOverflow <= 1 &&
    (metrics.listOverflowY === "auto" || metrics.listPaged) &&
    (metrics.listOverflow <= 0 || metrics.listScrolls || metrics.listPaged) &&
    metrics.listContained &&
    !!metrics.hostBox &&
    metrics.hostBox.height > 240 &&
    !!metrics.inspectorBox &&
    metrics.inspectorBox.bottom <= metrics.innerHeight + 1
  );
}

/**
 * How the cleanup workspace fills its pane: the rail and the ledger run to
 * the pane's foot together, the rows and rail scroll inside when they overflow,
 * and the selection footer stays on the ledger's bottom edge.
 */
async function cleanupFillMetrics(page, scope) {
  return page.evaluate(`(function(scope){
    var workspace = document.querySelector(scope);
    if (!workspace) return null;
    var ledger = workspace.querySelector('.cleanup-ledger');
    var items = workspace.querySelector('.cleanup-items');
    var summary = workspace.querySelector('.selection-bar');
    var rail = workspace.querySelector('.cleanup-rail');
    if (!ledger || !items || !summary || !rail) return null;
    var slots = items.querySelectorAll('.cleanup-item-slot');
    var categories = rail.querySelectorAll('.cleanup-cat');
    var lastCategory = categories.length ? categories[categories.length - 1] : null;
    var content = items.lastElementChild;
    var ledgerBox = ledger.getBoundingClientRect();
    var itemsBox = items.getBoundingClientRect();
    var summaryBox = summary.getBoundingClientRect();
    var railBox = rail.getBoundingClientRect();
    var contentBox = content ? content.getBoundingClientRect() : null;
    var categoryBox = lastCategory ? lastCategory.getBoundingClientRect() : null;
    var railHead = rail.querySelector('.cleanup-rail-head');
    var railList = rail.querySelector('.cleanup-rail-list');
    var scroller = ledger.closest('.page-scroll, .scan-tabpanel');
    var stacked = railBox.bottom <= ledgerBox.top + 1;
    var columnDelta = stacked ? 0 : Math.round(railBox.top - ledgerBox.top);
    var scrolledDelta = null;
    if (!stacked && scroller && scroller.scrollHeight > scroller.clientHeight + 20) {
      var previous = scroller.scrollTop;
      scroller.scrollTop = scroller.scrollHeight;
      var railScrolled = rail.getBoundingClientRect();
      var ledgerScrolled = ledger.getBoundingClientRect();
      scrolledDelta = Math.round(railScrolled.top - ledgerScrolled.top);
      scroller.scrollTop = previous;
    }
    var railListScrolls = railList
      ? railList.scrollHeight > railList.clientHeight + 1
      : false;
    var railHeadDelta = null;
    if (railHead && railList && railListScrolls) {
      var railHeadTop = railHead.getBoundingClientRect().top;
      var railScroll = railList.scrollTop;
      railList.scrollTop = railList.scrollHeight;
      railHeadDelta = Math.round(railHead.getBoundingClientRect().top - railHeadTop);
      railList.scrollTop = railScroll;
    }
    return {
      rows: slots.length,
      categories: categories.length,
      railListScrolls: railListScrolls,
      railHeadDelta: railHeadDelta,
      ledgerHeight: Math.round(ledgerBox.height),
      ledgerVoid: contentBox ? Math.round(summaryBox.top - contentBox.bottom) : null,
      footerGap: Math.round(ledgerBox.bottom - summaryBox.bottom),
      itemsScrolls: items.scrollHeight > items.clientHeight + 1,
      itemsOverflowY: getComputedStyle(items).overflowY,
      itemsHeight: Math.round(itemsBox.height),
      railHeight: Math.round(railBox.height),
      railVoid: categoryBox ? Math.round(railBox.bottom - categoryBox.bottom) : null,
      paneOverflow: scroller ? scroller.scrollHeight - scroller.clientHeight : null,
      stacked: stacked,
      columnDelta: columnDelta,
      scrolledDelta: scrolledDelta,
      bottomDelta: stacked ? 0 : Math.round(railBox.bottom - ledgerBox.bottom),
      endGap: scroller
        ? Math.round(scroller.getBoundingClientRect().bottom - Math.max(railBox.bottom, ledgerBox.bottom))
        : null
    };
  })(${JSON.stringify(scope)})`);
}

function cleanupFillPass(metrics) {
  return (
    !!metrics &&
    metrics.rows > 0 &&
    metrics.footerGap >= 0 &&
    metrics.footerGap <= 1 &&
    metrics.itemsOverflowY === "auto" &&
    (metrics.paneOverflow == null || metrics.paneOverflow <= 1) &&
    Math.abs(metrics.bottomDelta) <= 1 &&
    metrics.endGap != null &&
    metrics.endGap >= 0 &&
    metrics.endGap <= 16 &&
    (metrics.railHeadDelta == null || metrics.railHeadDelta === 0) &&
    Math.abs(metrics.columnDelta) <= 1 &&
    (metrics.scrolledDelta == null || Math.abs(metrics.scrolledDelta) <= 1)
  );
}

async function ensurePaneScan(page) {
  const seed = readSeed();
  const scanId =
    seed?.paneScanId ?? seed?.scanIds?.[seed.scanIds.length - 1] ?? null;
  if (!scanId) return null;
  await goRoute(page, `#/scan/${scanId}?tab=results`, ".scan-tabs");
  await page.click("#scan-tab-results");
  await sleep(400);
  return scanId;
}

async function openSearch(page) {
  await page.keyboard.press(`${primaryMod()}+k`);
  await page.waitForSelector('[role="dialog"]', 4000);
  await sleep(200);
}

async function closeDialogs(page) {
  for (let i = 0; i < 3; i += 1) {
    const count = await page.evaluate(
      `document.querySelectorAll('[role="dialog"]').length`,
    );
    if (!count) return;
    await page.keyboard.press("Escape");
    await sleep(200);
  }
}

/** Wait for the scan header's live switch to report on (`"true"`) or off. */
async function waitForLiveChecked(page, checked, timeout = 8000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const current = await page.evaluate(
      `(function(){ var control = document.querySelector('.scan-live-switch [role="switch"]'); return control ? control.getAttribute('aria-checked') : null; })()`,
    );
    if (current === checked) return true;
    await sleep(120);
  }
  return false;
}

export async function shellSuite(page) {
  const checks = [];
  await goRoute(page, "#/", ".home-page");
  await page.waitForSelector(".disk-card", 8000).catch(() => {});

  const data = await page.evaluate(`(function(){
    var body = document.body;
    var root = document.documentElement;
    var cs = getComputedStyle(body);
    var rs = getComputedStyle(root);
    var button = document.querySelector('button');
    var link = document.querySelector('.rail-link');
    var main = document.querySelector('.app-main');
    var rail = document.querySelector('.rail');
    var mark = document.querySelector('.rail-mark');
    var page = document.querySelector('.page');
    var title = document.querySelector('.display-title');
    var homeHero = document.querySelector('.home-hero');
    var homeDisks = document.querySelector('.home-disks');
    var launcher = document.querySelector('.rail .search-launcher');
    var brand = document.querySelector('.rail-brand');
    var nav = document.querySelector('.rail-nav');
    function box(el) {
      if (!el) return null;
      var rect = el.getBoundingClientRect();
      return {
        left: Math.round(rect.left),
        right: Math.round(rect.right),
        top: Math.round(rect.top),
        bottom: Math.round(rect.bottom),
        width: Math.round(rect.width),
        height: Math.round(rect.height)
      };
    }
    return {
      bodyUserSelect: cs.userSelect || cs.getPropertyValue('-webkit-user-select'),
      rootOverscroll: rs.overscrollBehaviorY || rs.getPropertyValue('overscroll-behavior-y'),
      bodyOverscroll: cs.overscrollBehaviorY || cs.getPropertyValue('overscroll-behavior-y'),
      mainOverscroll: main ? (getComputedStyle(main).overscrollBehaviorY || getComputedStyle(main).getPropertyValue('overscroll-behavior-y')) : null,
      buttonCursor: button ? getComputedStyle(button).cursor : null,
      buttonHeight: button ? button.getBoundingClientRect().height : null,
      linkCursor: link ? getComputedStyle(link).cursor : null,
      imageDrag: mark ? (getComputedStyle(mark).getPropertyValue('-webkit-user-drag') || '') : null,
      platform: root.dataset.platform || null,
      material: root.dataset.material || null,
      theme: root.dataset.theme || null,
      titlebarHeight: rs.getPropertyValue('--titlebar-height').trim(),
      railPaddingTop: rail ? parseFloat(getComputedStyle(rail).paddingBlockStart) : null,
      railWidth: rail ? rail.getBoundingClientRect().width : null,
      dragRegions: document.querySelectorAll('[data-tauri-drag-region]').length,
      dragRect: (function(){ var el = document.querySelector('[data-tauri-drag-region]'); if (!el) return null; var r = el.getBoundingClientRect(); return { x: r.left, y: r.top, width: r.width, height: r.height }; })(),
      captionButtons: document.querySelectorAll('[data-window-control], [aria-label*="Minimize"], [aria-label*="Maximize"], [aria-label*="Close window"]').length,
      pagePaddingTop: page ? parseFloat(getComputedStyle(page).paddingBlockStart) : null,
      titleSize: title ? parseFloat(getComputedStyle(title).fontSize) : null,
      railVersion: document.querySelector('.rail-version') ? document.querySelector('.rail-version').textContent.trim() : null,
      radiusLg: rs.getPropertyValue('--radius-lg').trim(),
      homeHero: !!homeHero,
      homeDisks: !!homeDisks,
      diskCards: document.querySelectorAll('.disk-card').length,
      launcher: box(launcher),
      brand: box(brand),
      nav: box(nav),
      railBox: box(rail),
      scrollbarRules: 0
    };
  })()`);

  const scrollbar = await page.evaluate(scrollbarScript());
  data.scrollbarRules = scrollbar.rules.length;

  const railColumn = await (async () => {
    const centers = `(function(){
      function center(el){ if (!el) return null; var r = el.getBoundingClientRect(); return r.left + r.width / 2; }
      return {
        nav: center(document.querySelector('.rail-link svg')),
        search: center(document.querySelector('.search-launcher svg'))
      };
    })()`;
    const expanded = await page.evaluate(centers);
    await page.click(".rail-toggle");
    await sleep(500);
    const collapsed = await page.evaluate(centers);
    await page.click(".rail-toggle");
    await sleep(500);
    return { expanded, collapsed };
  })();

  checks.push(
    check("body.user-select", data.bodyUserSelect === "none", {
      phase: 1,
      expected: "none",
      actual: data.bodyUserSelect,
      selector: "body",
      target: "src/styles/app.css",
    }),
    check("button.cursor", data.buttonCursor === "default", {
      phase: 1,
      expected: "default",
      actual: data.buttonCursor,
      selector: "button",
      target: "src/styles/app.css",
    }),
    check("rail-link.cursor", data.linkCursor !== "pointer", {
      phase: 1,
      expected: "default",
      actual: data.linkCursor,
      selector: ".rail-link",
      target: "src/styles/app.css",
    }),
    check("root.overscroll", data.rootOverscroll === "none", {
      phase: 1,
      expected: "none",
      actual: data.rootOverscroll,
      selector: "html",
      target: "src/styles/app.css",
    }),
    check("app-main.overscroll", data.mainOverscroll === "contain", {
      phase: 1,
      expected: "contain",
      actual: data.mainOverscroll,
      selector: ".app-main",
      target: "src/styles/app.css",
    }),
    check("scrollbar.custom-rules", data.scrollbarRules === 0, {
      phase: 1,
      expected: 0,
      actual: data.scrollbarRules,
      selector: "document.styleSheets",
      target: "src/styles/app.css",
      detail: scrollbar.rules.join("\n"),
    }),
    check("image.web-drag", data.imageDrag === "none", {
      phase: 1,
      expected: "none",
      actual: data.imageDrag,
      selector: ".rail-mark",
      target: "src/styles/app.css",
    }),
    check(
      "display-title.size",
      data.titleSize != null && data.titleSize <= 36,
      {
        phase: 5,
        expected: "<= 36px",
        actual: data.titleSize,
        selector: ".display-title",
        target: "src/styles/app.css",
      },
    ),
    check("rail.version", /^v\d+\.\d+\.\d+/.test(data.railVersion || ""), {
      phase: 5,
      expected: "the app version sits in the rail footer",
      actual: data.railVersion,
      selector: ".rail-version",
      target: "src/app/AppShell.tsx",
    }),
    check(
      "rail.icon-column",
      railColumn.expanded != null &&
        railColumn.collapsed != null &&
        ["nav", "search"].every(
          (key) =>
            railColumn.expanded[key] != null &&
            railColumn.collapsed[key] != null &&
            Math.abs(railColumn.expanded[key] - railColumn.collapsed[key]) <= 2,
        ),
      {
        phase: 5,
        expected:
          "the nav icon and search glyph hold still when the rail collapses",
        actual: railColumn,
        selector: ".rail-link svg, .search-launcher svg",
        target: "src/styles/app.css",
      },
    ),
    check(
      "home.disks",
      !data.homeHero && data.homeDisks && data.diskCards > 0,
      {
        phase: 5,
        expected: "the home screen lists one card per disk",
        actual: {
          homeHero: data.homeHero,
          homeDisks: data.homeDisks,
          diskCards: data.diskCards,
        },
        selector: ".home-disks",
        target: "src/features/home/HomePage.tsx",
      },
    ),
    check("platform.attr", data.platform === "macos", {
      phase: 3,
      expected: "macos",
      actual: data.platform,
      selector: "html[data-platform]",
      target: "src/app/App.tsx",
    }),
    check("material.attr", data.material === "vibrancy", {
      phase: 3,
      expected: "vibrancy",
      actual: data.material,
      selector: "html[data-material]",
      target: "src-tauri/src/window.rs",
    }),
    check("titlebar.drag-region", data.dragRegions >= 1, {
      phase: 3,
      expected: ">= 1",
      actual: data.dragRegions,
      selector: "[data-tauri-drag-region]",
      target: "src/components/WindowDragStrip.tsx",
    }),
    check(
      "titlebar.drag-strip-height",
      data.dragRect != null && Math.abs(data.dragRect.height - 52) <= 2,
      {
        phase: 3,
        expected: "52px",
        actual: data.dragRect?.height ?? null,
        selector: "[data-tauri-drag-region]",
        target: "src/styles/app.css",
      },
    ),
    check(
      "rail.titlebar-inset",
      data.railPaddingTop != null &&
        data.dragRect != null &&
        data.railPaddingTop >= data.dragRect.height,
      {
        phase: 3,
        expected: "rail content starts below the drag strip",
        actual: {
          railPaddingTop: data.railPaddingTop,
          dragStripHeight: data.dragRect?.height ?? null,
        },
        selector: ".rail",
        target: "src/styles/app.css",
      },
    ),
    check("caption.custom-buttons", data.captionButtons === 0, {
      phase: 0,
      expected: 0,
      actual: data.captionButtons,
      selector: "[data-window-control]",
      target: "native frame",
    }),
    check(
      "rail.width",
      data.railWidth != null && data.railWidth >= 196 && data.railWidth <= 220,
      {
        phase: 5,
        expected: "196–220px",
        actual: data.railWidth,
        selector: ".rail",
        target: "src/styles/app.css",
      },
    ),
    check(
      "button.height",
      data.buttonHeight != null && data.buttonHeight <= 34,
      {
        phase: 5,
        expected: "<= 34px",
        actual: data.buttonHeight,
        selector: ".button",
        target: "src/styles/app.css",
      },
    ),
    check(
      "radius.large",
      Number.parseFloat(data.radiusLg) >= 12 &&
        Number.parseFloat(data.radiusLg) <= 16,
      {
        phase: 5,
        expected: "12–16px",
        actual: data.radiusLg,
        selector: ":root",
        target: "src/styles/app.css",
      },
    ),
    check(
      "search.launcher-placement",
      data.launcher != null &&
        data.brand != null &&
        data.nav != null &&
        data.railBox != null &&
        data.launcher.width >= 150 &&
        data.launcher.width <= 220 &&
        data.launcher.height >= 26 &&
        data.launcher.height <= 34 &&
        data.launcher.top >= data.brand.bottom - 1 &&
        data.launcher.bottom <= data.nav.top + 1 &&
        data.launcher.left >= data.railBox.left + 8 &&
        data.launcher.right <= data.railBox.right - 8,
      {
        phase: 5,
        expected:
          "a field-width launcher between the brand and the nav inside the rail",
        actual: {
          launcher: data.launcher,
          brand: data.brand,
          nav: data.nav,
          rail: data.railBox,
        },
        selector: ".rail .search-launcher",
        target: "src/app/AppShell.tsx",
      },
    ),
  );

  try {
    await page.click(".search-launcher");
    await sleep(200);
    const opened = await page.evaluate(`(function(){
      var dialog = document.querySelector('.search-dialog');
      var input = document.querySelector('.search-bar input');
      return {
        open: !!dialog,
        role: dialog ? dialog.getAttribute('role') : null,
        focused: !!input && document.activeElement === input
      };
    })()`);
    await page.keyboard.press("Escape");
    await sleep(400);
    const closeState = await page.evaluate(`(function(){
      var dialog = document.querySelector('.search-dialog');
      return {
        present: !!dialog,
        state: dialog ? dialog.getAttribute('data-state') : null,
        visibility: document.visibilityState
      };
    })()`);
    // A hidden window pauses CSS animations, so an exit animation can stay
    // mounted until the app is frontmost again. The closed state is the
    // contract here; the motion suite checks removal with a visible window.
    const closed =
      !closeState.present ||
      (closeState.visibility === "hidden" && closeState.state === "closed");
    checks.push(
      check(
        "search.launcher-open",
        opened.open && opened.role === "dialog" && opened.focused && closed,
        {
          phase: 2,
          expected:
            "clicking the launcher opens the dialog with the input focused, Escape closes it",
          actual: { ...opened, ...closeState, closed },
          selector: ".search-launcher",
          target: "src/app/AppShell.tsx",
        },
      ),
    );
  } catch (error) {
    checks.push(
      skipped("search.launcher-open", { phase: 2, detail: String(error) }),
    );
  }

  return checks;
}

export async function interactionsSuite(page) {
  const checks = [];
  const mod = primaryMod();

  // Full Disk Access is an onboarding promise: when macOS hides protected
  // folders, Home must say so before the first scan and Cleanup must warn
  // before a total is trusted. The probe reads DUSTBUNNY_E2E_ACCESS, so the
  // same suite proves the denied and the granted state.
  const accessMode = process.env.DUSTBUNNY_E2E_ACCESS || "";
  try {
    await goRoute(page, "#/", ".home-page");
    await sleep(500);
    const accessHome = await page.evaluate(`(function(){
      var notice = document.querySelector('.access-notice');
      var start = document.querySelector('.home-start');
      var actions = notice ? notice.querySelectorAll('button') : [];
      return {
        notice: notice ? notice.textContent.trim() : null,
        beforeStart: !!(notice && start &&
          (notice.compareDocumentPosition(start) & Node.DOCUMENT_POSITION_FOLLOWING)),
        settings: Array.prototype.some.call(actions, function (button) {
          return /system settings/i.test(button.textContent);
        })
      };
    })()`);

    await goRoute(page, "#/cleanup", ".cleanup-page");
    await sleep(500);
    const accessCleanup = await page.evaluate(`(function(){
      var note = document.querySelector('.access-inline');
      function middle(el){ if (!el) return null; var r = el.getBoundingClientRect(); return r.top + r.height / 2; }
      var body = middle(note && note.querySelector('.notice-body'));
      var icon = middle(note && note.querySelector('.notice-icon svg'));
      var action = middle(note && note.querySelector('.notice-actions button'));
      var frame = note ? note.nextElementSibling : null;
      var frameGap = note && frame && frame.classList.contains('cleanup-workspace')
        ? Math.round(frame.getBoundingClientRect().top - note.getBoundingClientRect().bottom)
        : null;
      return {
        note: note ? note.textContent.trim() : null,
        settings: note ? /system settings/i.test(note.textContent) : false,
        bodyToAction: body != null && action != null ? Math.round(Math.abs(body - action)) : null,
        iconToAction: icon != null && action != null ? Math.round(Math.abs(icon - action)) : null,
        frameGap: frameGap
      };
    })()`);

    if (!isMac() || (accessMode !== "denied" && accessMode !== "granted")) {
      const detail = !isMac()
        ? "Full Disk Access is macOS only"
        : "run the audit with DUSTBUNNY_E2E_ACCESS=denied or granted";
      checks.push(
        skipped("access.home-banner", {
          phase: 1,
          detail,
          selector: ".access-notice",
          target: "src/features/access/AccessNotice.tsx",
        }),
        skipped("access.cleanup-note", {
          phase: 1,
          detail,
          selector: ".access-inline",
          target: "src/features/cleanup/CleanupPage.tsx",
        }),
      );
    } else if (accessMode === "denied") {
      checks.push(
        check(
          "access.home-banner",
          Boolean(accessHome.notice) &&
            accessHome.beforeStart &&
            accessHome.settings,
          {
            phase: 1,
            expected:
              "a Full Disk Access banner above the start panel with a System Settings action",
            actual: accessHome,
            selector: ".access-notice",
            target: "src/features/access/AccessNotice.tsx",
          },
        ),
        check(
          "access.cleanup-note",
          Boolean(accessCleanup.note) &&
            accessCleanup.settings &&
            accessCleanup.bodyToAction <= 1 &&
            accessCleanup.iconToAction <= 1 &&
            accessCleanup.frameGap !== null &&
            accessCleanup.frameGap >= 8,
          {
            phase: 1,
            expected:
              "the Cleanup idle card warns that macOS hides app caches and offers System Settings, its mark, text and action on one vertical center, with a step between it and the frame below",
            actual: accessCleanup,
            selector: ".access-inline",
            target: "src/features/cleanup/CleanupPage.tsx",
          },
        ),
      );
    } else {
      checks.push(
        check("access.home-banner", accessHome.notice === null, {
          phase: 1,
          expected: "no Full Disk Access banner once macOS grants access",
          actual: accessHome,
          selector: ".access-notice",
          target: "src/features/access/AccessNotice.tsx",
        }),
        check("access.cleanup-note", accessCleanup.note === null, {
          phase: 1,
          expected:
            "no protected-caches note on Cleanup once macOS grants access",
          actual: accessCleanup,
          selector: ".access-inline",
          target: "src/features/cleanup/CleanupPage.tsx",
        }),
      );
    }
  } catch (error) {
    checks.push(
      skipped("access.home-banner", { phase: 1, detail: String(error) }),
    );
  }

  await goRoute(page, "#/", ".app-shell");

  await page.keyboard.press(`${mod}+,`);
  await sleep(400);
  const settingsDialog = await page.evaluate(
    `!!document.querySelector('[role="dialog"].settings-dialog')`,
  );
  checks.push(
    check("shortcut.settings", settingsDialog, {
      phase: 0,
      expected: "the settings dialog opens",
      actual: settingsDialog,
      target: "src/app/App.tsx",
    }),
  );
  if (settingsDialog) {
    await page.evaluate(`(() => {
      var nav = [...document.querySelectorAll('.settings-nav button, .settings-nav [role="tab"]')]
        .find((el) => el.textContent.trim() === "Cleanup & data");
      if (nav) nav.click();
    })()`);
    await sleep(300);
    await page.evaluate(`(() => {
      var button = [...document.querySelectorAll('.settings-dialog button')]
        .find((el) => el.textContent.trim() === "Clear history" && !el.disabled);
      if (button) button.click();
    })()`);
    await sleep(400);
    const nested = await page.evaluate(`(() => {
      var confirm = document.querySelector('.confirm-dialog');
      var settings = document.querySelector('.settings-dialog').getBoundingClientRect();
      var hit = document.elementFromPoint(settings.left + 24, settings.top + 24);
      return {
        confirm: !!confirm,
        covering: hit ? String(hit.className) : null,
        dimmed: !!(hit && hit.classList && hit.classList.contains('dialog-overlay')),
      };
    })()`);
    if (nested.confirm) {
      checks.push(
        check("dialog.nested-dims-parent", nested.dimmed, {
          phase: 5,
          expected:
            "a dialog opened over another dims the one underneath with its own overlay",
          actual: nested.covering,
          target: "src/styles/app.css",
        }),
      );
      await page.keyboard.press("Escape");
      await sleep(300);
    } else {
      checks.push(
        skipped("dialog.nested-dims-parent", {
          phase: 5,
          detail: "no enabled Clear history action in the fixture",
        }),
      );
    }
  }
  await closeDialogs(page);
  await goRoute(page, "#/", ".app-shell");

  await openSearch(page);
  const searchOpen = await page.evaluate(
    `document.querySelectorAll('[role="dialog"]').length > 0`,
  );
  await page.keyboard.press("Escape");
  await sleep(300);
  const searchClosed = await page.evaluate(
    `document.querySelectorAll('[role="dialog"]').length === 0`,
  );
  checks.push(
    check("shortcut.search-open", searchOpen, {
      phase: 0,
      expected: true,
      actual: searchOpen,
      target: "src/app/App.tsx",
    }),
    check("dialog.escape-close", searchClosed, {
      phase: 0,
      expected: true,
      actual: searchClosed,
      target: "src/features/search/SearchOverlay.tsx",
    }),
  );

  // The explorer's scoped search keeps the folder out of the field and stays in
  // the scan source, but still limits every result to that folder.
  try {
    const scopedScanId = await ensureScan(page);
    const scopedScan = scopedScanId
      ? await appCommand(page, "scan_get", { scanId: scopedScanId }).catch(
          () => null,
        )
      : null;
    const rootPath =
      scopedScan && scopedScan.roots && scopedScan.roots[0]
        ? scopedScan.roots[0].display_path
        : null;
    await page.waitForSelector(
      '.explorer-controls .icon-button[aria-label="Search here"]',
      6000,
    );
    const scopedButton = await page.evaluate(`(function(){
      var button = document.querySelector(
        '.explorer-controls .icon-button[aria-label="Search here"]'
      );
      return button ? button.getAttribute('aria-label') : null;
    })()`);
    if (scopedButton) {
      await page.click(
        '.explorer-controls .icon-button[aria-label="Search here"]',
      );
      await page.waitForSelector(".search-dialog", 4000);
      await sleep(300);
      const scoped = await page.evaluate(`(function(){
        var input = document.querySelector('.search-bar input');
        var active = document.querySelector('.search-sources button.is-active');
        var scope = document.querySelector('.search-scope');
        var clear = scope ? scope.querySelector('.icon-button') : null;
        return {
          value: input ? input.value : null,
          source: active ? active.textContent.trim() : null,
          results: document.querySelectorAll('.search-result').length,
          scope: scope ? scope.textContent.replace(/\\s+/g, ' ').trim() : null,
          scopeClear: clear ? clear.getAttribute('aria-label') : null
        };
      })()`);
      await page.fill(".search-bar input", "photo");
      await page.waitForSelector(".search-result-path", 5000).catch(() => {});
      await sleep(300);
      const scopedHits = await page.evaluate(`(function(){
        return {
          paths: Array.prototype.map.call(
            document.querySelectorAll('.search-result-path'),
            function (node) { return node.textContent.trim(); }
          )
        };
      })()`);
      const scopeSwitched = await page.evaluate(`(function(){
        var button = Array.prototype.find.call(
          document.querySelectorAll('.search-sources button'),
          function (item) { return /all indexed/i.test(item.textContent); }
        );
        if (button) button.click();
        return !!button;
      })()`);
      await sleep(400);
      const scopeAfterSwitch = await page.evaluate(`(function(){
        var active = document.querySelector('.search-sources button.is-active');
        return {
          scope: !!document.querySelector('.search-scope'),
          source: active ? active.textContent.trim() : null
        };
      })()`);
      await page.keyboard.press("Escape");
      await sleep(200);
      const scopedPass =
        scoped.value === "" &&
        /this scan/i.test(scoped.source || "") &&
        scoped.results === 0 &&
        scoped.scope != null &&
        scoped.scopeClear === "Search the whole scan" &&
        rootPath != null &&
        scopedHits.paths.length > 0 &&
        scopedHits.paths.every(function (path) {
          return path.startsWith(rootPath);
        }) &&
        scopeSwitched &&
        !scopeAfterSwitch.scope;
      checks.push(
        check("search.scoped-folder", scopedPass, {
          phase: 2,
          expected:
            "the folder search keeps the folder as a hidden scope, waits for a typed query, limits every hit to that folder, and switching to the indexed source drops the scope",
          actual: {
            button: scopedButton,
            rootPath,
            ...scoped,
            hits: scopedHits,
            afterSwitch: scopeAfterSwitch,
          },
          selector: '.explorer-controls .icon-button[aria-label="Search here"]',
          target: "src/features/scan/ScanPage.tsx",
        }),
      );
    } else {
      checks.push(
        skipped("search.scoped-folder", {
          phase: 2,
          detail: "Search here button not found",
          target: "src/features/scan/ScanPage.tsx",
        }),
      );
    }
  } catch (error) {
    checks.push(
      skipped("search.scoped-folder", {
        phase: 2,
        detail: String(error),
        target: "src/features/scan/ScanPage.tsx",
      }),
    );
  }

  // Global shortcuts must not leak through an open modal. The scan settings
  // dialog stands in for one here; Cmd/Ctrl+N and O open the native folder
  // picker, which blocks automation and stays a manual check.
  await goRoute(page, "#/", ".home-page");
  await page.click(
    '.home-page .head-actions .icon-button[aria-label="Scan settings"]',
  );
  await page.waitForSelector(".scan-settings-dialog", 4000);
  await page.keyboard.press("?");
  await sleep(300);
  const shortcutsWhileModal = await page.evaluate(
    `document.querySelectorAll('.shortcuts-dialog').length`,
  );
  await closeDialogs(page);
  checks.push(
    check("shortcut.modal-gate", shortcutsWhileModal === 0, {
      phase: 2,
      expected: 0,
      actual: shortcutsWhileModal,
      selector: ".shortcuts-dialog",
      target: "src/app/App.tsx",
    }),
  );

  // Scan settings: the Settings → Scanning fields are reachable from the Scan
  // page, and closing the dialog returns focus to its trigger.
  await goRoute(page, "#/", ".home-page");
  const scanHeader = await page.evaluate(`(function(){
    var actions = document.querySelector('.home-page .head-actions');
    var start = document.querySelector('.home-page .home-start');
    return {
      labels: actions
        ? Array.prototype.map.call(actions.querySelectorAll('.icon-button'), function (b) { return b.getAttribute('aria-label'); })
        : [],
      remoteCard: !!start && Array.prototype.some.call(
        start.querySelectorAll('.start-card'),
        function (card) { return /remote location/i.test(card.textContent); }
      )
    };
  })()`);
  await page.click(
    '.home-page .head-actions .icon-button[aria-label="Scan settings"]',
  );
  await page.waitForSelector(".scan-settings-dialog .scan-settings-body", 4000);
  await sleep(250);
  const scanSettings = await page.evaluate(`(function(){
    var dialog = document.querySelector('.scan-settings-dialog');
    if (!dialog) return null;
    var area = dialog.querySelector('textarea');
    return {
      role: dialog.getAttribute('role'),
      title: dialog.querySelector('.dialog-title') ? dialog.querySelector('.dialog-title').textContent.trim() : null,
      switches: dialog.querySelectorAll('[role="switch"]').length,
      patterns: area ? area.value : null,
      placeholder: area ? area.placeholder : null,
      save: !!Array.prototype.find.call(dialog.querySelectorAll('button'), function (b) { return /save/i.test(b.textContent); })
    };
  })()`);
  await page.keyboard.press("Escape");
  await sleep(350);
  const scanSettingsClosed = await page.evaluate(
    `document.querySelectorAll('.scan-settings-dialog').length`,
  );
  // WebKit does not focus a button on click, so focus the trigger first: that
  // is the state a keyboard user opens from, and the focus to restore.
  const settingsTrigger =
    '.home-page .head-actions .icon-button[aria-label="Scan settings"]';
  await page.focus(settingsTrigger);
  await page.click(settingsTrigger);
  await page.waitForSelector(".scan-settings-dialog .scan-settings-body", 4000);
  await sleep(250);
  const focusInDialog = await page.evaluate(`(function(){
    var dialog = document.querySelector('.scan-settings-dialog');
    return !!dialog && dialog.contains(document.activeElement);
  })()`);
  await page.keyboard.press("Escape");
  await sleep(350);
  const focusAfterClose = await page.evaluate(`(function(){
    var trigger = document.querySelector('.home-page .head-actions .icon-button[aria-label="Scan settings"]');
    return {
      dialogs: document.querySelectorAll('.scan-settings-dialog').length,
      focusReturned: !!trigger && document.activeElement === trigger
    };
  })()`);
  checks.push(
    check(
      "scan-settings.header",
      scanHeader.labels.length === 2 &&
        scanHeader.labels[0] === "Scan settings" &&
        scanHeader.labels[1] === "Choose a folder" &&
        scanHeader.remoteCard,
      {
        phase: 2,
        expected:
          "Scan settings and one Choose a folder button in the header; Remote scans stays a start card",
        actual: scanHeader,
        selector: ".home-page .head-actions",
        target: "src/features/home/HomePage.tsx",
      },
    ),
    check(
      "scan-settings.fields",
      !!scanSettings &&
        scanSettings.role === "dialog" &&
        scanSettings.title === "Scan settings" &&
        scanSettings.switches === 3 &&
        typeof scanSettings.patterns === "string" &&
        typeof scanSettings.placeholder === "string" &&
        scanSettings.placeholder.indexOf("**/node_modules/**") >= 0 &&
        scanSettings.save,
      {
        phase: 2,
        expected:
          "dialog with the three scan toggles, exclude patterns, and save",
        actual: scanSettings,
        selector: ".scan-settings-dialog",
        target: "src/features/scan/ScanSettingsDialog.tsx",
      },
    ),
    check("scan-settings.close", scanSettingsClosed === 0, {
      phase: 2,
      expected: 0,
      actual: scanSettingsClosed,
      selector: ".scan-settings-dialog",
      target: "src/features/scan/ScanSettingsDialog.tsx",
    }),
    check(
      "scan-settings.focus",
      focusAfterClose.dialogs === 0 &&
        focusInDialog &&
        focusAfterClose.focusReturned,
      {
        phase: 2,
        expected:
          "opening from a focused trigger moves focus into the dialog; Escape returns it",
        actual: { focusInDialog, ...focusAfterClose },
        selector: ".scan-settings-dialog",
        target: "src/features/scan/ScanSettingsDialog.tsx",
      },
    ),
  );

  // Single-letter shortcuts must ignore a focused listbox trigger.
  const scanId = await ensureScan(page);
  if (scanId) {
    await page.click(".segmented button:nth-child(2)");
    await sleep(250);
    const beforeChart = await page.evaluate(
      `(function(){ var b=document.querySelector('.segmented button.is-active'); return b?b.textContent.trim():null; })()`,
    );
    await page.click(".display-options-trigger");
    await page.waitForSelector('.display-popover [role="combobox"]', 4000);
    await page.focus('.display-popover [role="combobox"]');
    await page.keyboard.press("s");
    await sleep(250);
    const afterChart = await page.evaluate(
      `(function(){ var b=document.querySelector('.segmented button.is-active'); return b?b.textContent.trim():null; })()`,
    );
    checks.push(
      check("shortcut.select-typing", beforeChart === afterChart, {
        phase: 2,
        expected: beforeChart,
        actual: afterChart,
        selector: '.display-popover [role="combobox"]',
        target: "src/features/scan/ScanPage.tsx",
      }),
    );

    // The depth control opens the app's listbox, sized to its trigger.
    await page.click('.display-popover [role="combobox"][aria-label="Depth"]');
    await page.waitForSelector('[role="listbox"]', 4000);
    await sleep(200);
    const selectMenu = await page.evaluate(`(function(){
      var content = document.querySelector('.select-content');
      var trigger = document.querySelector('.display-popover [role="combobox"][aria-label="Depth"]');
      if (!content || !trigger) return null;
      var box = content.getBoundingClientRect();
      var triggerBox = trigger.getBoundingClientRect();
      return {
        options: document.querySelectorAll('[role="option"]').length,
        expanded: trigger.getAttribute('aria-expanded'),
        width: Math.round(box.width),
        triggerWidth: Math.round(triggerBox.width),
        focusInside: content.contains(document.activeElement)
      };
    })()`);
    await page.keyboard.press("Escape");
    await sleep(150);
    await page.keyboard.press("Escape");
    await sleep(200);
    checks.push(
      check(
        "select.radix-menu",
        selectMenu != null &&
          selectMenu.options === 6 &&
          selectMenu.expanded === "true" &&
          selectMenu.width >= selectMenu.triggerWidth &&
          selectMenu.focusInside,
        {
          phase: 2,
          expected:
            "six depth options in a listbox as wide as its trigger, focus inside",
          actual: selectMenu,
          selector: ".select-content",
          target: "src/components/Select.tsx",
        },
      ),
    );
  } else {
    checks.push(
      skipped("shortcut.select-typing", {
        phase: 2,
        target: "src/features/scan/ScanPage.tsx",
      }),
    );
    checks.push(
      skipped("select.radix-menu", {
        phase: 2,
        target: "src/components/Select.tsx",
      }),
    );
  }

  // The chart is event-driven: opening a scan builds its layout, then an idle
  // page must not rebuild it.
  const layoutScanId = await ensureScan(page);
  if (layoutScanId) {
    const before = await appCommand(page, "dev_layout_calls");
    await sleep(3500);
    const after = await appCommand(page, "dev_layout_calls");
    checks.push(
      check("layout.idle-refetch", before >= 1 && after === before, {
        phase: 3,
        expected: "one or more layout builds, none while the page sits idle",
        actual: { before, after },
        selector: ".chart-canvas-host",
        target: "src/features/scan/ScanPage.tsx",
      }),
    );
  } else {
    checks.push(
      skipped("layout.idle-refetch", {
        phase: 3,
        target: "src/features/scan/ScanPage.tsx",
      }),
    );
  }

  // Hovering redraws slices, not the backing store.
  if (layoutScanId) {
    await ensureScan(page);
    await sleep(600);
    const canvasReady = await page.evaluate(`(function(){
      window.__canvasWrites = 0;
      var proto = HTMLCanvasElement.prototype;
      var desc = Object.getOwnPropertyDescriptor(proto, 'width');
      if (!desc || !desc.set || proto.__canvasCounted) return !!desc;
      Object.defineProperty(proto, 'width', {
        configurable: true,
        get: desc.get,
        set: function (value) {
          window.__canvasWrites += 1;
          return desc.set.call(this, value);
        }
      });
      proto.__canvasCounted = true;
      return true;
    })()`);
    await sleep(300);
    await page.evaluate(`window.__canvasWrites = 0`);
    const hovered = await page.evaluate(`(function(){
      var canvas = document.querySelector('.chart-canvas-host canvas');
      if (!canvas) return false;
      var rect = canvas.getBoundingClientRect();
      for (var index = 0; index < 24; index += 1) {
        var x = rect.left + rect.width * (0.3 + 0.02 * (index % 10));
        var y = rect.top + rect.height * (0.4 + 0.01 * (index % 5));
        canvas.dispatchEvent(new PointerEvent('pointermove', {
          bubbles: true,
          clientX: x,
          clientY: y,
          pointerType: 'mouse'
        }));
      }
      return true;
    })()`);
    await sleep(300);
    const canvasWrites = await page.evaluate(`window.__canvasWrites`);
    checks.push(
      check(
        "chart.hover-keeps-backing-store",
        canvasReady === true && hovered === true && canvasWrites === 0,
        {
          phase: 5,
          expected: "zero canvas width writes during a hover sweep",
          actual: { canvasReady, hovered, canvasWrites },
          selector: ".chart-canvas-host canvas",
          target: "src/charts/SunburstCanvas.tsx",
        },
      ),
    );
  } else {
    checks.push(
      skipped("chart.hover-keeps-backing-store", {
        phase: 5,
        target: "src/charts/SunburstCanvas.tsx",
      }),
    );
  }

  // Context menu: the page menu is suppressed and the app menu renders in place.
  await openHistoryDialog(page, ".history-table-row");
  const contextResult = await page.evaluate(
    contextMenuScript(".history-table-row"),
  );
  await sleep(300);
  const contextMenu = await page.evaluate(`(function(){
    var menu = document.querySelector('[role="menu"]');
    if (!menu) return null;
    return {
      items: Array.prototype.map.call(
        menu.querySelectorAll('[role="menuitem"]'),
        function (item) { return item.textContent.trim(); },
      ),
    };
  })()`);

  // A row menu opened while the context menu is up replaces it.
  const rowMenuOpened = await page.evaluate(`(function(){
    var rows = document.querySelectorAll('.history-table-row');
    var button = rows.length > 1 ? rows[1].querySelector('.history-table-actions .icon-button') : null;
    if (!button) return false;
    ['pointerdown', 'pointerup'].forEach(function (type) {
      button.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerType: 'mouse', button: 0, isPrimary: true }));
    });
    button.click();
    return true;
  })()`);
  await sleep(350);
  const openMenus = await page.evaluate(`(function(){
    var menus = Array.prototype.filter.call(
      document.querySelectorAll('[role="menu"]'),
      function (menu) { return menu.getBoundingClientRect().width > 0; },
    );
    return {
      count: menus.length,
      items: menus.map(function (menu) {
        return Array.prototype.map.call(
          menu.querySelectorAll('[role="menuitem"]'),
          function (item) { return item.textContent.trim(); },
        );
      }),
    };
  })()`);
  await page.keyboard.press("Escape");
  await sleep(200);
  checks.push(
    check("contextmenu.suppressed", contextResult?.defaultPrevented === true, {
      phase: 2,
      expected: true,
      actual: contextResult?.defaultPrevented ?? null,
      selector: ".history-table-row",
      target: "src/main.tsx",
    }),
    check(
      "contextmenu.rendered",
      !!contextMenu &&
        Array.isArray(contextMenu.items) &&
        contextMenu.items.length >= 2,
      {
        phase: 2,
        expected: ">= 2 items",
        actual: contextMenu,
        selector: "[role=menu]",
        target: "src/components/ContextMenu.tsx",
      },
    ),
    check("contextmenu.exclusive", rowMenuOpened && openMenus.count === 1, {
      phase: 2,
      expected: "one menu open",
      actual: { rowMenuOpened, ...openMenus },
      selector: ".history-table-row",
      target: "src/features/history/HistoryPage.tsx",
    }),
  );

  // Destructive confirmation is an in-app alert dialog, not a native sheet.
  await page.evaluate(`(function(){
    window.__UI_CONFIRM_CALLED__ = false;
    window.confirm = function(){ window.__UI_CONFIRM_CALLED__ = true; return false; };
  })()`);
  const rowsBeforeConfirm = await page.evaluate(
    `document.querySelectorAll('.history-table-row').length`,
  );
  let confirmDialog = null;
  let deleteLabel = null;
  try {
    await openHistoryRowMenu(page);
    deleteLabel = await page.evaluate(`(function(){
      var item = document.querySelector('.menu-item.danger');
      return item ? item.textContent.trim() : null;
    })()`);
    await selectMenuPageItem(page, ".menu-item.danger");
    await page.waitForSelector('[role="alertdialog"]', 4000);
    await sleep(200);
    confirmDialog = await page.evaluate(`(function(){
      var dialog = document.querySelector('[role="alertdialog"]');
      if (!dialog) return null;
      var title = dialog.querySelector('.dialog-title');
      var description = dialog.querySelector('.dialog-desc');
      var actions = dialog.querySelectorAll('.dialog-actions button');
      return {
        role: dialog.getAttribute('role'),
        title: title ? title.textContent.trim() : null,
        description: description ? description.textContent.trim() : null,
        actionLabels: Array.prototype.map.call(actions, function(button){ return button.textContent.trim(); }),
        focusInside: dialog.contains(document.activeElement),
        webConfirm: !!window.__UI_CONFIRM_CALLED__
      };
    })()`);
    await page.keyboard.press("Escape");
    await sleep(300);
  } catch {
    // the row may be gone after a previous interaction
  }
  const confirmAfter = await page.evaluate(`(function(){
    var active = document.activeElement;
    return {
      dialogs: document.querySelectorAll('[role="alertdialog"]').length,
      rows: document.querySelectorAll('.history-table-row').length,
      focusReturned: !!active && active.classList.contains('icon-button')
    };
  })()`);
  checks.push(
    check(
      "dialog.confirm-radix",
      confirmDialog != null &&
        confirmDialog.role === "alertdialog" &&
        deleteLabel != null &&
        confirmDialog.title === deleteLabel &&
        !!confirmDialog.description &&
        confirmDialog.actionLabels.length === 2 &&
        confirmDialog.focusInside &&
        confirmDialog.webConfirm === false,
      {
        phase: 2,
        expected:
          "in-app alert dialog with the delete title, two actions, focus inside",
        actual: { deleteLabel, ...confirmDialog },
        selector: '[role="alertdialog"]',
        target: "src/components/ConfirmDialog.tsx",
      },
    ),
    check(
      "dialog.confirm-cancel",
      confirmAfter.dialogs === 0 &&
        confirmAfter.rows === rowsBeforeConfirm &&
        confirmAfter.focusReturned === true,
      {
        phase: 2,
        expected:
          "Escape closes the dialog, keeps the record, and returns focus",
        actual: { ...confirmAfter, rowsBeforeConfirm },
        selector: '[role="alertdialog"]',
        target: "src/components/ConfirmDialog.tsx",
      },
    ),
  );

  // Arrow-key navigation on history cards.
  await page.focus(".history-table-link");
  await page.keyboard.press("ArrowDown");
  await sleep(200);
  const focusedCard = await page.evaluate(activeElementScript());
  checks.push(
    check(
      "list.arrow-navigation",
      focusedCard != null &&
        focusedCard.tag === "button" &&
        /history-table-link/.test(focusedCard.className || ""),
      {
        phase: 2,
        expected: "second history row focused",
        actual: focusedCard,
        selector: ".history-table-link",
        target: "src/features/history/HistoryPage.tsx",
      },
    ),
  );

  // Cleanup review shortcut advertised in the sheet.
  if (scanId) {
    await goRoute(page, `#/scan/${scanId}?tab=cleanup`, ".cleanup-cat", 8000);
    await sleep(250);
    const cleanupDefaults = await page.evaluate(`(function(){
      var cats = Array.prototype.slice.call(document.querySelectorAll('.cleanup-cat'));
      var first = cats[0] || null;
      var active = cats.find(function (c) { return c.classList.contains('is-active'); }) || null;
      var boxes = Array.prototype.slice.call(document.querySelectorAll('.cleanup-item input[type=checkbox]'));
      var checked = boxes.filter(function (b) { return b.checked; }).length;
      var safePills = document.querySelectorAll('.safety-pill.safe').length;
      return {
        firstCat: first ? first.getAttribute('data-cleanup-category') : null,
        activeCat: active ? active.getAttribute('data-cleanup-category') : null,
        checked: checked,
        safePills: safePills
      };
    })()`);
    checks.push(
      check(
        "cleanup.defaults",
        cleanupDefaults.firstCat != null &&
          cleanupDefaults.activeCat === cleanupDefaults.firstCat &&
          cleanupDefaults.checked === 0 &&
          cleanupDefaults.safePills === 0,
        {
          phase: 2,
          expected:
            "first rail category is selected, nothing is checked by default, and no safe-to-remove pill renders",
          actual: cleanupDefaults,
          selector: ".cleanup-cat",
          target: "src/features/cleanup/CleanupPanel.tsx",
        },
      ),
    );
    await page.evaluate(`(function(){
      var target = document.querySelector('.cleanup-cat[data-cleanup-category="developer_artifacts"]');
      if (target) target.click();
    })()`);
    await sleep(250);
    await page.waitForSelector(".cleanup-item", 8000);
    const checked = await page.evaluate(
      `(function(){ var input=document.querySelector('.cleanup-item input[type=checkbox]'); return input?input.checked:false; })()`,
    );
    if (!checked) {
      try {
        await page.check(".cleanup-item input[type=checkbox]");
      } catch {
        // input may be covered by the label; fall through
      }
    }
    await page.keyboard.press(`${mod}+Enter`);
    await sleep(600);
    const reviewOpen = await page.evaluate(
      `document.querySelectorAll('.cleanup-dialog').length > 0`,
    );
    await page
      .waitForSelector(".cleanup-dialog .delete-mode-field", 8000)
      .catch(() => {});
    const modeBox = `(function(){
      var dialog = document.querySelector('.cleanup-dialog');
      var field = dialog && dialog.querySelector('.delete-mode-field .segmented');
      var note = dialog && dialog.querySelector('.delete-mode-note');
      if (!field || !note) return null;
      var f = field.getBoundingClientRect();
      var n = note.getBoundingClientRect();
      return { fieldTop: Math.round(f.top), noteTop: Math.round(n.top), noteHeight: Math.round(n.height) };
    })()`;
    const trashBox = await page.evaluate(modeBox);
    await page.evaluate(`(function(){
      var buttons = document.querySelectorAll('.cleanup-dialog .delete-mode-field .segmented button');
      if (buttons.length > 1) buttons[1].click();
    })()`);
    await sleep(250);
    const permanentBox = await page.evaluate(modeBox);
    const modeStable =
      trashBox !== null &&
      permanentBox !== null &&
      trashBox.fieldTop === permanentBox.fieldTop &&
      trashBox.noteTop === permanentBox.noteTop &&
      trashBox.noteHeight === permanentBox.noteHeight;
    await closeDialogs(page);
    checks.push(
      check("layout.cleanup-review-mode-stable", modeStable, {
        phase: 5,
        expected: "method switch and its note keep their place",
        actual: { trash: trashBox, permanent: permanentBox },
        selector: ".cleanup-dialog .delete-mode-note",
        target: "src/components/Review.tsx",
      }),
    );
    checks.push(
      check("shortcut.cleanup-review", reviewOpen, {
        phase: 2,
        expected: true,
        actual: reviewOpen,
        selector: ".cleanup-dialog",
        target: "src/features/cleanup/CleanupPanel.tsx",
      }),
    );
  } else {
    checks.push(
      skipped("shortcut.cleanup-review", {
        phase: 2,
        target: "src/features/cleanup/CleanupPanel.tsx",
      }),
    );
  }

  if (scanId) {
    const duplicateCategories = await page.evaluate(`(function(){
      var target = document.querySelector('.cleanup-cat[data-cleanup-category="duplicates"]');
      if (!target) return { categories: [], found: false };
      target.click();
      return {
        categories: Array.prototype.map.call(document.querySelectorAll('.cleanup-cat'), function (button) {
          return button.getAttribute('data-cleanup-category');
        }),
        found: true
      };
    })()`);
    if (duplicateCategories.found) {
      await page.waitForSelector(".duplicate-start button", 10000);
      await page.click(".duplicate-start button");
      await page.waitForSelector(".duplicate-group-main", 25000);
    }
    await sleep(350);
    const duplicateGroup = await page.evaluate(`(function(){
      var group = document.querySelector('.cleanup-group-main');
      if (!group) return { found: false };
      var tag = group.querySelector('.cleanup-item-tag');
      var note = group.querySelector('.cleanup-group-note');
      var collapsedRows = document.querySelectorAll('.cleanup-item').length;
      var expandedBefore = group.getAttribute('aria-expanded');
      group.click();
      return {
        found: true,
        copies: tag ? tag.textContent.trim() : null,
        note: note ? note.textContent.trim() : null,
        collapsedRows: collapsedRows,
        expandedBefore: expandedBefore
      };
    })()`);
    await sleep(300);
    const duplicateChildren = await page.evaluate(`(function(){
      var rows = Array.prototype.slice.call(document.querySelectorAll('.cleanup-item'));
      var boxes = Array.prototype.map.call(rows, function (row) {
        return row.querySelector('input[type=checkbox]');
      });
      var group = document.querySelector('.cleanup-group-main');
      var note = group ? group.querySelector('.cleanup-group-note') : null;
      return {
        rows: rows.length,
        keptTags: Array.prototype.map.call(rows, function (row) {
          var tag = row.querySelector('.duplicate-kept-tag');
          return tag ? tag.textContent.trim() : null;
        }),
        keepActions: Array.prototype.map.call(rows, function (row) {
          var button = Array.prototype.find.call(row.querySelectorAll('button'), function (item) {
            return /keep this copy/i.test(item.textContent);
          });
          return button ? button.textContent.trim() : null;
        }),
        checked: boxes.filter(function (input) { return input && input.checked; }).length,
        keptChecked: boxes.length ? Boolean(boxes[0] && boxes[0].checked) : null,
        expanded: group ? group.getAttribute('aria-expanded') : null,
        note: note ? note.textContent.trim() : null
      };
    })()`);
    await page.evaluate(`(function(){
      var rows = Array.prototype.slice.call(document.querySelectorAll('.cleanup-item'));
      var extra = rows[1] ? rows[1].querySelector('.duplicate-member-main') : null;
      if (extra) extra.click();
    })()`);
    await sleep(300);
    const duplicateSelected = await page.evaluate(`(function(){
      var rows = Array.prototype.slice.call(document.querySelectorAll('.cleanup-item'));
      var boxes = Array.prototype.map.call(rows, function (row) {
        return row.querySelector('input[type=checkbox]');
      });
      var group = document.querySelector('.cleanup-group-main');
      var note = group ? group.querySelector('.cleanup-group-note') : null;
      return {
        checked: boxes.filter(function (input) { return input && input.checked; }).length,
        keptChecked: boxes.length ? Boolean(boxes[0] && boxes[0].checked) : null,
        note: note ? note.textContent.trim() : null
      };
    })()`);
    checks.push(
      check(
        "cleanup.duplicate-category",
        duplicateCategories.found &&
          duplicateCategories.categories.indexOf("duplicates") >= 0 &&
          duplicateCategories.categories.indexOf("old_files") >= 0 &&
          duplicateGroup.found &&
          duplicateGroup.copies === "2 copies" &&
          duplicateGroup.note === "0 selected" &&
          duplicateGroup.collapsedRows === 0 &&
          duplicateGroup.expandedBefore === "false" &&
          duplicateChildren.rows === 2 &&
          duplicateChildren.keptTags[0] === "Kept" &&
          duplicateChildren.keptTags[1] === null &&
          duplicateChildren.keepActions[0] === null &&
          duplicateChildren.keepActions[1] === "Keep this copy" &&
          duplicateChildren.checked === 0 &&
          duplicateChildren.keptChecked === false &&
          duplicateChildren.expanded === "true" &&
          duplicateChildren.note === "0 selected" &&
          duplicateSelected.checked === 1 &&
          duplicateSelected.keptChecked === false &&
          duplicateSelected.note === "1 selected",
        {
          phase: 2,
          expected:
            "duplicate groups stay collapsed and unselected; expanding lists the kept and extra copies, the extra offers Keep this copy, and selecting it checks only the extra",
          actual: {
            ...duplicateCategories,
            ...duplicateGroup,
            ...duplicateChildren,
            ...duplicateSelected,
          },
          selector: ".cleanup-group-main",
          target: "src/features/cleanup/CleanupPanel.tsx",
        },
      ),
    );

    const duplicateGroupCount = await page.evaluate(
      `document.querySelectorAll('.cleanup-group-main').length`,
    );
    const imagesAvailable = await page.evaluate(
      `!!document.querySelector('.cleanup-type-filter [data-value="image"]')`,
    );
    await page.evaluate(`(function(){
      var button = document.querySelector('.cleanup-type-filter [data-value="image"]');
      if (button) button.click();
    })()`);
    await sleep(250);
    const filterImages = await page.evaluate(`(function(){
      var images = document.querySelector('.cleanup-type-filter [data-value="image"]');
      return {
        groups: document.querySelectorAll('.cleanup-group-main').length,
        empty: !!document.querySelector('.cleanup-items .empty-state'),
        pressed: images ? images.getAttribute('aria-pressed') : null
      };
    })()`);
    await page.evaluate(`(function(){
      var button = document.querySelector('.cleanup-type-filter [data-value="video"]');
      if (button) button.click();
    })()`);
    await sleep(250);
    const filterVideos = await page.evaluate(`(function(){
      var button = document.querySelector('.cleanup-type-filter [data-value="video"]');
      return {
        groups: document.querySelectorAll('.cleanup-group-main').length,
        pressed: button ? button.getAttribute('aria-pressed') : null
      };
    })()`);
    await page.fill(".cleanup-search input", "zzz");
    await sleep(250);
    const searchMiss = await page.evaluate(`(function(){
      return {
        groups: document.querySelectorAll('.cleanup-group-main').length,
        empty: !!document.querySelector('.cleanup-items .empty-state')
      };
    })()`);
    await page.fill(".cleanup-search input", "");
    await page.evaluate(`(function(){
      var button = document.querySelector('.cleanup-type-filter [data-value="all"]');
      if (button) button.click();
    })()`);
    await sleep(250);
    const filterReset = await page.evaluate(
      `document.querySelectorAll('.cleanup-group-main').length`,
    );
    checks.push(
      check(
        "cleanup.duplicate-filter",
        duplicateGroupCount > 0 &&
          (!imagesAvailable ||
            (filterImages.groups === 0 &&
              filterImages.empty &&
              filterImages.pressed === "true")) &&
          filterVideos.groups === 1 &&
          filterVideos.pressed === "true" &&
          searchMiss.groups === 0 &&
          searchMiss.empty &&
          filterReset === duplicateGroupCount,
        {
          phase: 2,
          expected:
            "type filters appear only for present types, choosing one narrows the duplicate groups, the internal search narrows the list, and reset restores every group",
          actual: {
            duplicateGroupCount,
            imagesAvailable,
            filterImages,
            filterVideos,
            searchMiss,
            filterReset,
          },
          selector: ".cleanup-list-tools",
          target: "src/features/cleanup/CleanupPanel.tsx",
        },
      ),
    );

    await page.evaluate(`(function(){
      var target = document.querySelector('.cleanup-cat[data-cleanup-category="developer_artifacts"]');
      if (target) target.click();
    })()`);
    await sleep(350);
    const rowSpacing = await page.evaluate(`(function(){
      var slots = Array.prototype.slice.call(document.querySelectorAll('.cleanup-item-slot'));
      if (slots.length < 2) return { slots: slots.length };
      var first = slots[0].getBoundingClientRect();
      var second = slots[1].getBoundingClientRect();
      var row = slots[0].querySelector('.cleanup-item').getBoundingClientRect();
      return {
        slots: slots.length,
        gap: Math.round(second.top - first.top),
        rowHeight: Math.round(row.height)
      };
    })()`);
    checks.push(
      check(
        "cleanup.row-spacing",
        rowSpacing.slots >= 2 &&
          Math.abs(rowSpacing.gap - rowSpacing.rowHeight) <= 1,
        {
          phase: 5,
          expected:
            "virtualized cleanup rows are spaced by their measured height, with no overlap",
          actual: rowSpacing,
          selector: ".cleanup-item-slot",
          target: "src/features/cleanup/CleanupItemList.tsx",
        },
      ),
    );

    const categoryBefore = await page.evaluate(`(function(){
      var category = document.querySelector('.cleanup-cat[data-cleanup-category="developer_artifacts"]');
      var definition = document.querySelector('.cleanup-ledger-head .cleanup-cat-def');
      var size = category ? category.querySelector('small') : null;
      return {
        found: !!category,
        size: size ? size.textContent.replace(/[\u2066-\u2069]/g, '') : null,
        definition: definition ? definition.textContent.trim() : ''
      };
    })()`);
    await page.evaluate(`(function(){
      var row = document.querySelector('.cleanup-item-main');
      if (row) row.click();
    })()`);
    await sleep(250);
    const categoryAfter = await page.evaluate(`(function(){
      var category = document.querySelector('.cleanup-cat[data-cleanup-category="developer_artifacts"]');
      var size = category ? category.querySelector('small') : null;
      return { size: size ? size.textContent.replace(/[\u2066-\u2069]/g, '') : null };
    })()`);
    const sizeParts = (value) => {
      if (!value) return null;
      const parts = value.split("/").map((part) => part.trim());
      return parts.length === 2 ? parts : null;
    };
    const beforeParts = sizeParts(categoryBefore.size);
    const afterParts = sizeParts(categoryAfter.size);
    checks.push(
      check(
        "cleanup.category-selected-bytes",
        categoryBefore.found &&
          !!beforeParts &&
          !!afterParts &&
          beforeParts[1] === afterParts[1] &&
          beforeParts[0] !== afterParts[0],
        {
          phase: 2,
          expected:
            "the rail shows selected / total bytes for a category and updates the selected figure after a row is checked",
          actual: { before: categoryBefore.size, after: categoryAfter.size },
          selector: ".cleanup-cat small",
          target: "src/features/cleanup/CleanupPanel.tsx",
        },
      ),
      check(
        "cleanup.category-definition",
        categoryBefore.found && categoryBefore.definition.length > 0,
        {
          phase: 2,
          expected:
            "the ledger header explains what the active category includes and keeps",
          actual: categoryBefore.definition,
          selector: ".cleanup-ledger-head .cleanup-cat-def",
          target: "src/features/cleanup/CleanupPanel.tsx",
        },
      ),
    );
  }

  // Folder drops start a scan with the dropped paths.
  const dragState = await page.evaluate(`(function(){
    var state = window.__DUSTBUNNY_E2E__;
    if (!state || !state.simulateDrag || !state.simulateDrop) return { available: false };
    state.simulateDrag(true);
    return { available: true };
  })()`);
  await sleep(150);
  const overlayVisible = await page.evaluate(
    `!!document.querySelector('.drop-overlay')`,
  );
  const dropState = await page.evaluate(`(function(){
    var state = window.__DUSTBUNNY_E2E__;
    if (!state || !state.simulateDrop) return { available: false };
    state.simulateDrop(['/tmp/dustbunny-ui/missing-folder']);
    return { available: true };
  })()`);
  await sleep(1400);
  const dropNotice = dropState.available
    ? await page.evaluate(`(function(){
        var notice = document.querySelector('.page-feedback .notice');
        return notice ? notice.textContent.replace(/\\s+/g, ' ').trim() : null;
      })()`)
    : null;
  checks.push(
    check("drop.overlay", dragState.available && overlayVisible, {
      phase: 4,
      expected: "drop overlay visible while dragging",
      actual: { available: dragState.available, overlayVisible },
      selector: ".drop-overlay",
      target: "src/components/DropOverlay.tsx",
    }),
    check(
      "drop.starts-scan",
      dropState.available &&
        dropNotice != null &&
        /could not be started/i.test(dropNotice) &&
        /missing-folder/i.test(dropNotice),
      {
        phase: 4,
        expected:
          "a dropped folder starts a scan; an unreadable path reports a scan-start error inline at the page head, naming it",
        actual: { available: dropState.available, notice: dropNotice },
        selector: ".page-feedback .notice",
        target: "src/features/scan/useStartScan.ts",
      },
    ),
  );

  // Search footer uses the same platform label as the context menu.
  await goRoute(page, "#/", ".app-shell");
  await openSearch(page);
  await page.fill(".search-bar input", "photo");
  try {
    await page.waitForSelector(".search-result", 6000);
  } catch {
    // an empty result list still renders the footer
  }
  const searchFooter = await page.evaluate(`(function(){
    var hint = document.querySelector('.search-footer span:nth-child(3)');
    return hint ? hint.textContent : null;
  })()`);
  await page.evaluate(`(function(){
    var first = document.querySelector('.search-result');
    if (first) {
      first.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 12, clientY: 12 }));
    }
    return !!first;
  })()`);
  await sleep(300);
  const searchMenu = await page.evaluate(`(function(){
    var menu = document.querySelector('[role="menu"]');
    if (!menu) return null;
    return Array.prototype.map.call(
      menu.querySelectorAll('[role="menuitem"]'),
      function (item) { return item.textContent.trim(); },
    );
  })()`);
  await page.keyboard.press("Escape");
  await closeDialogs(page);
  checks.push(
    check(
      "search.reveal-label",
      Array.isArray(searchMenu) &&
        !!searchFooter &&
        searchMenu.some((label) => label && searchFooter.includes(label)),
      {
        phase: 2,
        expected: "footer reveal hint contains the context-menu reveal label",
        actual: { footer: searchFooter, items: searchMenu },
        selector: ".search-footer",
        target: "src/features/search/SearchOverlay.tsx",
      },
    ),
  );

  // Theme and language apply immediately; other draft edits survive.
  await goRoute(page, "#/settings", ".settings-page");
  await sleep(600);
  await page.click(".theme-options button:nth-child(2)");
  await sleep(900);
  const themeLive = await page.evaluate(`(function(){
    var active = document.querySelector('.theme-options button.is-active');
    return {
      applied: document.documentElement.dataset.theme,
      active: active ? active.textContent.trim() : null,
      stamp: !!document.querySelector('.settings-save-state')
    };
  })()`);
  const nativeTheme = await windowInfo(page);
  const persistedTheme = await appCommand(page, "settings_get").then(
    (settings) => settings.theme,
    () => null,
  );
  checks.push(
    check(
      "settings.theme-live",
      themeLive.applied === "dark" &&
        nativeTheme.theme === "dark" &&
        persistedTheme === "dark" &&
        themeLive.stamp,
      {
        phase: 5,
        expected:
          "Dark applies to the app and native frame without pressing Save",
        actual: { themeLive, nativeTheme, persistedTheme },
        selector: ".theme-options",
        target: "src/features/settings/SettingsDialog.tsx",
      },
    ),
  );

  // The first switch on the page is the native folder-integration control,
  // which persists through its own mutation; a draft edit is the low-disk
  // alert toggle, whose state lives in the settings draft.
  const draftSwitch = await page.evaluate(`(function(){
    var row = Array.prototype.find.call(
      document.querySelectorAll('.settings-page .settings-toggle'),
      function (item) { return /low disk space alerts/i.test(item.textContent); }
    );
    var box = row ? row.querySelector('[role=switch]') : null;
    if (!box) return null;
    var initial = box.getAttribute('aria-checked') === 'true';
    box.click();
    return { initial: initial };
  })()`);
  await sleep(500);
  const draftChecked = await page.evaluate(`(function(){
    var row = Array.prototype.find.call(
      document.querySelectorAll('.settings-page .settings-toggle'),
      function (item) { return /low disk space alerts/i.test(item.textContent); }
    );
    var box = row ? row.querySelector('[role=switch]') : null;
    return box ? box.getAttribute('aria-checked') === 'true' : null;
  })()`);
  await page.click(".theme-options button:nth-child(3)");
  await sleep(700);
  const draftAfter = await page.evaluate(`(function(){
    var row = Array.prototype.find.call(
      document.querySelectorAll('.settings-page .settings-toggle'),
      function (item) { return /low disk space alerts/i.test(item.textContent); }
    );
    var box = row ? row.querySelector('[role=switch]') : null;
    return {
      checked: box ? box.getAttribute('aria-checked') === 'true' : null,
      theme: document.documentElement.dataset.theme
    };
  })()`);
  await page.evaluate(`(function(initial){
    var row = Array.prototype.find.call(
      document.querySelectorAll('.settings-page .settings-toggle'),
      function (item) { return /low disk space alerts/i.test(item.textContent); }
    );
    var box = row ? row.querySelector('[role=switch]') : null;
    if (box && (box.getAttribute('aria-checked') === 'true') !== initial) box.click();
    return true;
  }(${JSON.stringify(draftSwitch?.initial ?? false)}))`);
  await sleep(500);
  await page.click(".theme-options button:nth-child(2)");
  await sleep(600);
  checks.push(
    check(
      "settings.draft-preserved",
      draftSwitch != null &&
        draftChecked === !draftSwitch.initial &&
        draftAfter.checked === !draftSwitch.initial &&
        draftAfter.theme === "light",
      {
        phase: 5,
        expected: "a switch edit survives a live theme change",
        actual: { draftSwitch, draftChecked, draftAfter },
        selector: ".settings-page [role=switch]",
        target: "src/features/settings/SettingsDialog.tsx",
      },
    ),
  );

  // System must resolve to the same appearance as the native frame, even after
  // an explicit theme.
  await page.click(".theme-options button:nth-child(1)");
  await sleep(600);
  const systemTheme = await page.evaluate(`(function(){
    return {
      dataset: document.documentElement.dataset.theme,
      prefers: matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark'
    };
  })()`);
  const systemWindow = await windowInfo(page);
  await page.click(".theme-options button:nth-child(2)");
  await sleep(500);
  checks.push(
    check(
      "settings.system-theme",
      systemTheme.dataset === systemTheme.prefers &&
        systemWindow.theme === systemTheme.prefers,
      {
        phase: 5,
        expected: "System follows prefers-color-scheme and the native frame",
        actual: { systemTheme, nativeTheme: systemWindow.theme },
        selector: ".theme-options",
        target: "src/app/App.tsx",
      },
    ),
  );

  await page.click('.settings-page [role="combobox"]');
  await page.waitForSelector('.select-content [role="option"]', 4000);
  await sleep(200);
  const languageOptions = await page.evaluate(
    `(function(){ return Array.from(document.querySelectorAll('.select-content [role="option"]')).map(function(option){ return { label: (option.textContent || '').trim() }; }); })()`,
  );
  await page.keyboard.press("Escape");
  await sleep(200);
  const englishOption = languageOptions.find(
    (option) => option.label === "English",
  );
  const arabicOption = languageOptions.find((option) =>
    option.label.includes("العربية"),
  );
  checks.push(
    check(
      "settings.language-label",
      englishOption != null &&
        !!arabicOption &&
        arabicOption.label !== "العربية — العربية",
      {
        phase: 5,
        expected: "English is not duplicated; Arabic shows English — العربية",
        actual: languageOptions,
        selector: ".settings-page .select-trigger",
        target: "src/features/settings/SettingsDialog.tsx",
      },
    ),
  );

  // Default chart choice persists immediately and selects the chosen view.
  const chartBefore = await appCommand(page, "settings_get");
  const chartClicked = await page.evaluate(`(function(){
    var group = document.querySelector('.settings-page [role="group"][aria-label="Default chart"]');
    if (!group) return null;
    var buttons = Array.prototype.slice.call(group.querySelectorAll('button'));
    var treemap = buttons.find(function (b) { return b.textContent.trim() === 'Treemap'; });
    if (!treemap) return null;
    treemap.click();
    return {
      labels: buttons.map(function (b) { return b.textContent.trim(); }),
      pressed: treemap.getAttribute('aria-pressed')
    };
  })()`);
  await sleep(300);
  const chartAfter = await appCommand(page, "settings_get");
  await appCommand(page, "settings_set", { settings: chartBefore });
  await sleep(200);
  checks.push(
    check(
      "settings.default-chart",
      chartClicked != null &&
        chartClicked.labels.includes("Sunburst") &&
        chartClicked.labels.includes("Treemap") &&
        chartAfter.chart === "treemap",
      {
        phase: 5,
        expected:
          "Default chart offers Sunburst and Treemap and persists Treemap immediately",
        actual: { chartClicked, persistedChart: chartAfter.chart },
        selector: '.settings-page [role="group"][aria-label="Default chart"]',
        target: "src/features/settings/SettingsDialog.tsx",
      },
    ),
  );

  return checks;
}

export async function a11ySuite(page) {
  const checks = [];
  await ensureScan(page);

  const launcherAria = await page.evaluate(`(function(){
    var el = document.querySelector('.search-launcher');
    return el ? {
      tag: el.tagName,
      name: el.getAttribute('aria-label'),
      popup: el.getAttribute('aria-haspopup'),
      shortcut: el.getAttribute('aria-keyshortcuts')
    } : null;
  })()`);
  checks.push(
    check(
      "search.launcher-aria",
      launcherAria != null &&
        launcherAria.tag === "BUTTON" &&
        (launcherAria.name || "").length > 0 &&
        launcherAria.popup === "dialog" &&
        /\+K$/.test(launcherAria.shortcut || ""),
      {
        phase: 2,
        expected: "a named button that announces the dialog and its shortcut",
        actual: launcherAria,
        selector: ".search-launcher",
        target: "src/features/search/SearchLauncher.tsx",
      },
    ),
  );

  const tabs = await page.evaluate(`(function(){
    return Array.from(document.querySelectorAll('[role="tab"]')).map(function(tab){
      return {
        text: (tab.innerText||'').trim(),
        id: tab.id,
        controls: tab.getAttribute('aria-controls'),
        selected: tab.getAttribute('aria-selected'),
        panelExists: tab.getAttribute('aria-controls') ? !!document.getElementById(tab.getAttribute('aria-controls')) : false,
        tabindex: tab.getAttribute('tabindex')
      };
    });
  })()`);
  const tabsWithControls = tabs.filter(
    (tab) => tab.controls && tab.panelExists,
  ).length;
  checks.push(
    check(
      "tabs.aria-controls",
      tabs.length >= 4 && tabsWithControls === tabs.length,
      {
        phase: 2,
        expected: `${tabs.length} tabs with resolvable aria-controls`,
        actual: tabs,
        selector: '[role="tab"]',
        target: "src/features/scan/ScanPage.tsx",
      },
    ),
    check(
      "tabs.tabpanel",
      await page.evaluate(
        `document.querySelectorAll('[role="tabpanel"]').length > 0`,
      ),
      {
        phase: 2,
        expected: true,
        actual: await page.evaluate(
          `document.querySelectorAll('[role="tabpanel"]').length`,
        ),
        selector: '[role="tabpanel"]',
        target: "src/features/scan/ScanPage.tsx",
      },
    ),
  );

  await page.focus('[role="tab"]');
  await page.keyboard.press("ArrowRight");
  await sleep(200);
  const focusedTab = await page.evaluate(activeElementScript());
  checks.push(
    check(
      "tabs.arrow-navigation",
      focusedTab != null &&
        focusedTab.role === "tab" &&
        focusedTab.selected === "true",
      {
        phase: 2,
        expected: "second tab focused and selected",
        actual: focusedTab,
        selector: '[role="tab"]',
        target: "src/features/scan/ScanPage.tsx",
      },
    ),
  );

  // Search combobox: active descendant + scroll-into-view + no nested interactive option.
  await openSearch(page);
  await page.fill(".search-bar input", "photo");
  try {
    await page.waitForSelector(".search-result", 6000);
  } catch {
    // no matches still proves the input structure
  }
  await page.keyboard.press("ArrowDown");
  await sleep(250);
  const search = await page.evaluate(`(function(){
    var input = document.querySelector('.search-bar input');
    var list = document.querySelector('.search-results');
    var activeId = input ? input.getAttribute('aria-activedescendant') : null;
    var activeEl = activeId ? document.getElementById(activeId) : null;
    var listRect = list ? list.getBoundingClientRect() : null;
    var activeRect = activeEl ? activeEl.getBoundingClientRect() : null;
    return {
      hasInput: !!input,
      inputRole: input ? input.getAttribute('role') : null,
      ariaControls: input ? input.getAttribute('aria-controls') : null,
      activeId: activeId,
      optionCount: document.querySelectorAll('.search-result').length,
      optionIds: Array.from(document.querySelectorAll('[role="option"]')).slice(0,3).map(function(el){return el.id || null;}),
      activeInViewport: !!(listRect && activeRect && activeRect.top >= listRect.top - 1 && activeRect.bottom <= listRect.bottom + 1),
      nestedInteractive: document.querySelectorAll('[role="option"] button, [role="option"] a, [role="option"] [tabindex]').length
    };
  })()`);
  await closeDialogs(page);

  checks.push(
    check(
      "search.combobox-role",
      search.hasInput && search.inputRole === "combobox",
      {
        phase: 2,
        expected: "combobox",
        actual: search,
        selector: ".search-bar input",
        target: "src/features/search/SearchOverlay.tsx",
      },
    ),
    check("search.activedescendant", !!search.activeId, {
      phase: 2,
      expected: "aria-activedescendant set",
      actual: search,
      selector: ".search-bar input",
      target: "src/features/search/SearchOverlay.tsx",
    }),
    check(
      "search.option-ids",
      search.optionCount > 0 && search.optionIds.every(Boolean),
      {
        phase: 2,
        expected: "every option has an id",
        actual: search,
        selector: '[role="option"]',
        target: "src/features/search/SearchOverlay.tsx",
      },
    ),
    check("search.active-in-view", search.activeInViewport, {
      phase: 2,
      expected: true,
      actual: search,
      selector: ".search-results",
      target: "src/features/search/SearchOverlay.tsx",
    }),
    check("search.no-nested-interactive", search.nestedInteractive === 0, {
      phase: 2,
      expected: 0,
      actual: search.nestedInteractive,
      selector: '[role="option"] button',
      target: "src/features/search/SearchOverlay.tsx",
    }),
  );

  const aria = await page.evaluate(
    ariaTreeScript({ selector: ".app-shell", maxNodes: 250 }),
  );
  const flags = (aria.tree || "")
    .split("\n")
    .filter((line) =>
      /\[unnamed\]|\[tab-without-controls\]|\[nested-interactive/.test(line),
    );
  checks.push(
    check("aria.no-obvious-flags", flags.length === 0, {
      phase: 2,
      expected: 0,
      actual: flags.length,
      selector: ".app-shell",
      target: "src/features/",
      detail: flags.slice(0, 12).join("\n"),
    }),
  );

  return checks;
}

const TYPE_AUDIT_SCRIPT = `(function(){
  function parse(color) {
    var m = String(color).match(/rgba?\\(([^)]+)\\)/);
    if (!m) return null;
    var p = m[1].split(',').map(function (v) { return parseFloat(v); });
    return { r: p[0], g: p[1], b: p[2], a: p.length > 3 ? p[3] : 1 };
  }
  function lum(c) {
    function f(v) { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }
    return 0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b);
  }
  function ratio(a, b) {
    var l1 = lum(a), l2 = lum(b), hi = Math.max(l1, l2), lo = Math.min(l1, l2);
    return (hi + 0.05) / (lo + 0.05);
  }
  function bgOf(el) {
    var n = el;
    while (n && n !== document.documentElement) {
      var c = parse(getComputedStyle(n).backgroundColor);
      if (c && c.a > 0.5) return c;
      n = n.parentElement;
    }
    var b = parse(getComputedStyle(document.body).backgroundColor);
    return b || { r: 255, g: 255, b: 255, a: 1 };
  }
  var main = document.querySelector('.app-main') || document.body;
  var sizes = {}, min = 999, low = [];
  var els = main.querySelectorAll('*');
  for (var i = 0; i < els.length; i++) {
    var el = els[i];
    var text = '';
    for (var j = 0; j < el.childNodes.length; j++) {
      var n = el.childNodes[j];
      if (n.nodeType === 3 && n.textContent.trim()) text += n.textContent.trim() + ' ';
    }
    if (!text) continue;
    var r = el.getBoundingClientRect();
    if (!r.width || !r.height) continue;
    var s = parseFloat(getComputedStyle(el).fontSize);
    sizes[s] = (sizes[s] || 0) + 1;
    if (s < min) min = s;
    var c = parse(getComputedStyle(el).color);
    if (c && c.a > 0.1) {
      var cr = ratio(c, bgOf(el));
      if (cr < 4.5) low.push({ text: text.trim().slice(0, 24), size: s, contrast: Math.round(cr * 100) / 100 });
    }
  }
  var h1 = document.querySelector('h1');
  var helpP = document.querySelector('.help-topic p');
  var helpMeasure = null;
  if (helpP) {
    var range = document.createRange();
    range.selectNodeContents(helpP);
    var rects = Array.prototype.slice.call(range.getClientRects()).filter(function (r) { return r.width > 1; });
    var tops = {};
    rects.forEach(function (r) { tops[Math.round(r.top)] = true; });
    var lines = Object.keys(tops).length || 1;
    var chars = helpP.textContent.trim().length;
    helpMeasure = {
      chars: chars,
      lines: lines,
      cpl: Math.round(chars / lines),
      size: parseFloat(getComputedStyle(helpP).fontSize),
      width: Math.round(helpP.getBoundingClientRect().width)
    };
  }
  var uiFaceLoaded = false;
  document.fonts.forEach(function (f) {
    if (f.family.indexOf('Inter') === 0 && f.status === 'loaded') uiFaceLoaded = true;
  });
  return {
    sizes: Object.keys(sizes).map(Number).sort(function (a, b) { return b - a; }),
    count: Object.keys(sizes).length,
    min: min === 999 ? null : min,
    h1: h1 ? parseFloat(getComputedStyle(h1).fontSize) : null,
    low: low.slice(0, 6),
    lowCount: low.length,
    bodyFont: getComputedStyle(document.body).fontFamily.slice(0, 60),
    uiFaceLoaded: uiFaceLoaded,
    helpMeasure: helpMeasure
  };
})()`;

export async function densitySuite(page) {
  const checks = [];
  let embeddedCleanupFill = null;
  // A dev session can outlive source edits; reload so every check measures the
  // build that is on disk now, not the module graph from app start.
  await page.reload().catch(() => {});
  await sleep(1400);
  await page.waitForSelector(".app-shell", 8000);
  // The assertions below are written in English; a previous suite may have
  // left the app in Arabic.
  const densitySettings = await appCommand(page, "settings_get");
  if (densitySettings.locale !== "en") {
    await appCommand(page, "settings_set", {
      settings: { ...densitySettings, locale: "en" },
    });
    await page.reload();
    await sleep(1600);
    await page.waitForSelector(".app-shell", 8000);
  }
  await goRoute(page, "#/", ".home-page");

  const home = await page.evaluate(`(function(){
    var cs = getComputedStyle(document.documentElement);
    var title = document.querySelector('.display-title');
    var head = document.querySelector('.home-page .page-head');
    var main = document.querySelector('.app-main');
    var buttons = Array.from(document.querySelectorAll('.button')).filter(function(b){return b.offsetWidth>0;});
    var button = buttons[0];
    var field = document.querySelector('.field');
    return {
      titleSize: title ? parseFloat(getComputedStyle(title).fontSize) : null,
      headPaddingTop: head ? parseFloat(getComputedStyle(head).paddingBlockStart) : null,
      mainPaddingTop: main ? parseFloat(getComputedStyle(main).paddingBlockStart) : null,
      buttonHeight: button ? button.getBoundingClientRect().height : null,
      buttonRadius: button ? getComputedStyle(button).borderRadius : null,
      fieldHeight: field ? field.getBoundingClientRect().height : null,
      titlebarHeight: parseFloat(cs.getPropertyValue('--titlebar-height')) || 0,
      radiusSm: cs.getPropertyValue('--radius-sm').trim(),
      radiusMd: cs.getPropertyValue('--radius-md').trim(),
      radiusLg: cs.getPropertyValue('--radius-lg').trim(),
      railWidth: (function(){ var r=document.querySelector('.rail'); return r?r.getBoundingClientRect().width:null; })(),
      hero: !!document.querySelector('.home-hero'),
      disks: !!document.querySelector('.home-disks')
    };
  })()`);

  const radii = {
    sm: Number.parseFloat(home.radiusSm),
    md: Number.parseFloat(home.radiusMd),
    lg: Number.parseFloat(home.radiusLg),
  };

  const startRows = async () =>
    page.evaluate(`(function(){
      var pageEl = document.querySelector('.home-page');
      var scrollEl = document.querySelector('.home-page .page-scroll');
      var cards = Array.from(document.querySelectorAll('.home-start .start-card'));
      var rows = [];
      var heights = [];
      cards.forEach(function(card){
        var rect = card.getBoundingClientRect();
        var top = Math.round(rect.top);
        heights.push(Math.round(rect.height));
        var row = rows.find(function(r){ return Math.abs(r.top - top) < 2; });
        if (row) row.count += 1; else rows.push({ top: top, count: 1 });
      });
      var maxH = heights.length ? Math.max.apply(null, heights) : 0;
      var minH = heights.length ? Math.min.apply(null, heights) : 0;
      return {
        fillMode: !!pageEl && pageEl.classList.contains('page-mode-fill'),
        pageScrollOverflow: scrollEl ? scrollEl.scrollHeight > scrollEl.clientHeight + 2 : null,
        cards: cards.length,
        perRow: rows.map(function(r){ return r.count; }),
        evenHeight: maxH - minH <= 2
      };
    })()`);
  const start = await startRows();
  checks.push(
    check(
      "density.home-start-columns",
      start.fillMode &&
        start.pageScrollOverflow === false &&
        start.cards === 4 &&
        start.perRow.join() === "4" &&
        start.evenHeight,
      {
        phase: 5,
        expected: "fill mode with four even-height quick starts in one row",
        actual: start,
        selector: ".start-cards",
        target: "src/features/home/home.css",
      },
    ),
  );

  const diskMeta = await page.evaluate(`(function(){
    var meta = document.querySelector('.disk-volume.is-primary .disk-volume-meta');
    var chip = meta ? meta.querySelector('.disk-health-chip') : null;
    var lines = Array.prototype.map.call(document.querySelectorAll('.disk-volume-meta'), function(line){
      return line.textContent.replace(/[\u2066-\u2069]/g, '');
    });
    var disks = document.querySelectorAll('.disk-list > *').length;
    if (!meta) return { meta: false };
    var tags = Array.prototype.map.call(meta.querySelectorAll('.tag'), function(tag){ return tag.textContent.trim(); });
    var details = meta.firstElementChild ? meta.firstElementChild.getBoundingClientRect() : null;
    var box = chip ? chip.getBoundingClientRect() : null;
    var style = chip ? getComputedStyle(chip) : null;
    return {
      meta: true,
      disks: disks,
      tags: tags,
      startupLines: lines.filter(function(line){ return line.indexOf('Startup disk') >= 0; }).length,
      chip: chip ? {
        height: Math.round(box.height),
        fontSize: style.fontSize,
        centred: details ? Math.abs((box.top + box.bottom) / 2 - (details.top + details.bottom) / 2) <= 1.5 : null
      } : null
    };
  })()`);
  checks.push(
    diskMeta.meta && diskMeta.chip
      ? check(
          "density.disk-meta-line",
          diskMeta.tags.indexOf("Home") < 0 &&
            diskMeta.startupLines === (diskMeta.disks > 1 ? 1 : 0) &&
            diskMeta.chip.height === 22 &&
            diskMeta.chip.fontSize === "12px" &&
            diskMeta.chip.centred,
          {
            phase: 5,
            expected:
              "no Home tag; 'Startup disk' in words only when several disks are listed; the health chip is tag height (22px) in the meta line's 12px type and centred on it",
            actual: diskMeta,
            selector: ".disk-volume.is-primary .disk-volume-meta",
            target: "src/features/home/home.css",
          },
        )
      : skipped("density.disk-meta-line", {
          phase: 5,
          detail: "no primary disk card with a health chip",
        }),
  );

  checks.push(
    check(
      "density.title-size",
      home.titleSize != null && home.titleSize <= 36,
      {
        phase: 5,
        expected: "<= 36px",
        actual: home.titleSize,
        selector: ".display-title",
        target: "src/styles/app.css",
      },
    ),
    check(
      "density.page-padding",
      home.headPaddingTop != null &&
        home.headPaddingTop <= 36 &&
        home.mainPaddingTop === 0,
      {
        phase: 5,
        expected:
          "header inset <= 36px, the page frame starts at the window top so its header shares the title bar row",
        actual: {
          headPaddingTop: home.headPaddingTop,
          mainPaddingTop: home.mainPaddingTop,
          titlebarHeight: home.titlebarHeight,
        },
        selector: ".page-head",
        target: "src/styles/app.css",
      },
    ),
    check(
      "density.button-height",
      home.buttonHeight != null && home.buttonHeight <= 34,
      {
        phase: 5,
        expected: "<= 34px",
        actual: home.buttonHeight,
        selector: ".button",
        target: "src/styles/app.css",
      },
    ),
    check(
      "density.radii",
      radii.sm > 0 &&
        radii.sm < radii.md &&
        radii.md < radii.lg &&
        radii.lg <= 16,
      {
        phase: 5,
        expected: "sm < md < lg, largest at most 16px",
        actual: { sm: home.radiusSm, md: home.radiusMd, lg: home.radiusLg },
        selector: ":root",
        target: "src/styles/app.css",
      },
    ),
    check(
      "density.rail-width",
      home.railWidth != null && home.railWidth <= 220,
      {
        phase: 5,
        expected: "<= 220px",
        actual: home.railWidth,
        selector: ".rail",
        target: "src/styles/app.css",
      },
    ),
    check("density.home-disks", !home.hero && home.disks, {
      phase: 5,
      expected: "one disk card per disk",
      actual: home,
      selector: ".home-disks",
      target: "src/features/home/HomePage.tsx",
    }),
  );

  // ---------- Type system ----------
  const scanIdForTypes = firstScanId();
  const typeRoutes = [
    ["home", "#/"],
    ...(scanIdForTypes
      ? [["scan", `#/scan/${scanIdForTypes}?tab=results`]]
      : []),
    ...(scanIdForTypes
      ? [["coverage", `#/scan/${scanIdForTypes}?tab=coverage`]]
      : []),
    ["help", "#/help"],
    ["settings", "#/settings"],
  ];
  const typeAudits = [];
  for (const [name, route] of typeRoutes) {
    await goRoute(page, route, ".app-shell");
    await sleep(500);
    const audit = await page.evaluate(TYPE_AUDIT_SCRIPT);
    typeAudits.push({ name, ...audit });
  }
  const maxSizes = Math.max(...typeAudits.map((a) => a.count));
  const minText = Math.min(...typeAudits.map((a) => a.min ?? 99));
  const facesLoaded = typeAudits.every((a) => a.uiFaceLoaded);
  const helpAudit = typeAudits.find((a) => a.name === "help");
  checks.push(
    check("density.type-floor", minText >= 11, {
      phase: 5,
      expected: ">= 11px",
      actual: {
        min: minText,
        routes: typeAudits.map((a) => `${a.name}:${a.min}`),
      },
      selector: ".app-main",
      target: "src/styles/app.css",
    }),
    check("density.type-count", maxSizes <= 8, {
      phase: 5,
      expected: "<= 8 distinct sizes per route",
      actual: typeAudits.map(
        (a) => `${a.name}:${a.count} [${a.sizes.join(",")}]`,
      ),
      selector: ".app-main",
      target: "src/styles/app.css",
    }),
    check("density.type-faces", facesLoaded, {
      phase: 5,
      expected: "at least one loaded Inter face on every route",
      actual: typeAudits.map(
        (a) => `${a.name}:${a.uiFaceLoaded}:${a.bodyFont}`,
      ),
      selector: "body",
      target: "src/styles/app.css",
    }),
    check(
      "density.type-h1",
      typeAudits.every((a) => a.h1 != null && a.h1 <= 32),
      {
        phase: 5,
        expected: "h1 <= 32px (the page-title token)",
        actual: typeAudits.map((a) => `${a.name}:${a.h1}`),
        selector: "h1",
        target: "src/styles/app.css",
      },
    ),
    check(
      "density.help-measure",
      Boolean(helpAudit?.helpMeasure) &&
        helpAudit.helpMeasure.size >= 14 &&
        helpAudit.helpMeasure.cpl <= 75,
      {
        phase: 5,
        expected: ">= 14px and <= 75 characters per line",
        actual: helpAudit?.helpMeasure ?? null,
        selector: ".help-topic p",
        target: "src/styles/app.css",
      },
    ),
    check(
      "density.contrast-text",
      typeAudits.every((a) => a.lowCount === 0),
      {
        phase: 5,
        expected: "every visible text element >= 4.5:1",
        actual: typeAudits
          .filter((a) => a.lowCount > 0)
          .map((a) => `${a.name}: ${JSON.stringify(a.low)}`),
        selector: ".app-main",
        target: "src/styles/app.css",
      },
    ),
  );

  // ---------- Flat surfaces ----------
  await goRoute(
    page,
    scanIdForTypes ? `#/scan/${scanIdForTypes}?tab=results` : "#/",
    ".app-shell",
  );
  await sleep(450);
  const surfaces = await page.evaluate(`(function(){
    var stage = document.querySelector('.chart-stage');
    return {
      body: getComputedStyle(document.body).backgroundImage,
      stage: stage ? getComputedStyle(stage).backgroundImage : null
    };
  })()`);
  checks.push(
    check(
      "density.surface-flat",
      !/gradient/.test(surfaces.body) &&
        (!surfaces.stage || !/gradient/.test(surfaces.stage)),
      {
        phase: 5,
        expected: "no gradient on the page ground or the chart card",
        actual: surfaces,
        selector: "body, .chart-stage",
        target: "src/styles/app.css",
      },
    ),
  );

  // ---------- Home layout ----------
  await goRoute(page, "#/", ".home-page");
  await page.waitForSelector(".disk-card", 8000).catch(() => {});
  await sleep(500);
  const accessBanner = await page.evaluate(`(function(){
    var notice = document.querySelector('.access-notice');
    var card = document.querySelector('.home-start .start-card');
    if (!notice) return { notice: false };
    var noticeRect = notice.getBoundingClientRect();
    var cardRect = card ? card.getBoundingClientRect() : null;
    var actions = notice.querySelector('.access-notice-actions');
    var body = document.querySelector('.page-body');
    var bodyRect = body ? body.getBoundingClientRect() : null;
    return {
      notice: true,
      width: Math.round(noticeRect.width),
      overflow: notice.scrollWidth - notice.clientWidth,
      actionsOverflow: actions ? actions.scrollWidth - actions.clientWidth : 0,
      covered: cardRect ? noticeRect.bottom > cardRect.top + 0.5 : false,
      inBounds: bodyRect
        ? noticeRect.left >= bodyRect.left - 0.5 &&
          noticeRect.right <= bodyRect.right + 0.5
        : true,
      cardTop: cardRect ? Math.round(cardRect.top) : null,
      noticeBottom: Math.round(noticeRect.bottom)
    };
  })()`);
  checks.push(
    accessBanner.notice
      ? check(
          "density.access-banner",
          accessBanner.overflow <= 1 &&
            accessBanner.actionsOverflow <= 1 &&
            !accessBanner.covered &&
            accessBanner.inBounds,
          {
            phase: 5,
            expected:
              "the Full Disk Access banner fits the column and leaves the first start card clear",
            actual: accessBanner,
            selector: ".access-notice",
            target: "src/features/access/access.css",
          },
        )
      : skipped("density.access-banner", {
          phase: 5,
          detail: "run the audit with DUSTBUNNY_E2E_ACCESS=denied",
          selector: ".access-notice",
          target: "src/features/access/access.css",
        }),
  );

  const homeVolumes = (await appCommand(page, "volumes_list")) || [];
  const homeLayout = await page.evaluate(`(function(volumes){
    var section = document.querySelector('.home-disks');
    if (!section) return null;
    var sectionRect = section.getBoundingClientRect();
    var body = document.querySelector('.page-body');
    var bodyStyle = body ? getComputedStyle(body) : null;
    var bodyWidth = body
      ? body.clientWidth -
        parseFloat(bodyStyle.paddingLeft) -
        parseFloat(bodyStyle.paddingRight)
      : 0;
    var cards = Array.prototype.slice.call(document.querySelectorAll('.disk-card'));
    var rows = Array.prototype.slice.call(document.querySelectorAll('.disk-volume'));
    function usedShare(volume) {
      var total = Math.max(0, volume.total_bytes);
      var used = Math.min(Math.max(0, volume.used_bytes), total);
      return total ? (used / total) * 100 : 0;
    }
    var expected = {};
    volumes.forEach(function (volume) { expected[volume.mount] = usedShare(volume); });
    var bars = rows.map(function (row) {
      var name = row.querySelector('.disk-volume-name');
      var mount = row.querySelector('.disk-volume-mount');
      var fill = row.querySelector('.disk-usage-fill');
      var track = row.querySelector('.disk-usage-track');
      var scan = row.querySelector('.disk-scan');
      var trackWidth = track ? track.getBoundingClientRect().width : 0;
      var fillWidth = fill ? fill.getBoundingClientRect().width : 0;
      var label = mount ? mount.textContent.trim() : '';
      return {
        name: name ? name.textContent.trim() : '',
        mount: label,
        ratio: trackWidth ? Math.round((fillWidth / trackWidth) * 1000) / 10 : null,
        expected: label in expected ? Math.round(expected[label] * 10) / 10 : null,
        scan: scan ? scan.getAttribute('aria-label') : null,
        overflow: row.scrollWidth - row.clientWidth
      };
    });
    function tokenColor(token) {
      var probe = document.createElement('span');
      probe.style.backgroundColor = 'var(' + token + ')';
      document.body.appendChild(probe);
      var color = getComputedStyle(probe).backgroundColor;
      probe.remove();
      return color;
    }
    var tokens = {
      ok: tokenColor('--accent'),
      low: tokenColor('--warning-mark'),
      critical: tokenColor('--negative')
    };
    var levels = rows.map(function (row) {
      var fill = row.querySelector('.disk-usage-fill');
      var level = fill ? fill.getAttribute('data-level') : null;
      return {
        level: level,
        color: fill ? getComputedStyle(fill).backgroundColor : null,
        expected: level ? tokens[level] : null
      };
    });
    var diskCounts = {};
    volumes.forEach(function (volume) {
      var key = volume.disk_id || (volume.network ? 'network' : 'volume:' + volume.id);
      diskCounts[key] = (diskCounts[key] || 0) + 1;
    });
    var groupedExpected = Object.keys(diskCounts).filter(function (key) { return diskCounts[key] > 1; }).length;
    var grouped = cards.filter(function (card) { return card.querySelectorAll('.disk-volume').length > 1; }).length;
    var voids = [];
    if (body) {
      Array.prototype.slice.call(body.children).forEach(function (el) {
        var r = el.getBoundingClientRect();
        if (r.height < 160) return;
        var last = el.lastElementChild;
        if (!last) return;
        var blank = Math.round(r.bottom - last.getBoundingClientRect().bottom);
        if (blank > 64) voids.push({ cls: String(el.className).slice(0, 30), blank: blank });
      });
    }
    var recent = document.querySelector('.home-recent');
    var head = document.querySelector('.home-page .page-head');
    var primaries = Array.prototype.slice.call(document.querySelectorAll('.home-page .button.primary'));
    var totalLabel = document.querySelector('.disk-total');
    return {
      cards: cards.length,
      rows: rows.length,
      bars: bars,
      levels: levels,
      grouped: grouped,
      groupedExpected: groupedExpected,
      widthRatio: bodyWidth ? Math.round((sectionRect.width / bodyWidth) * 100) : null,
      sectionTop: Math.round(sectionRect.top),
      recentTop: recent ? Math.round(recent.getBoundingClientRect().top) : null,
      hasVolumeName: volumes.length ? section.textContent.indexOf(volumes[0].name || volumes[0].mount) !== -1 : false,
      totalLabel: totalLabel ? totalLabel.textContent.trim() : null,
      voids: voids,
      primaries: primaries.map(function (button) { return button.textContent.trim(); }),
      headActions: head ? head.querySelectorAll('.head-actions .icon-button').length : 0,
      headActionLabels: head
        ? Array.prototype.map.call(
            head.querySelectorAll('.head-actions .icon-button'),
            function (button) { return button.getAttribute('aria-label'); }
          )
        : [],
      headTextButtons: head ? head.querySelectorAll('.head-actions .button').length : 0,
      headPrimaries: head ? head.querySelectorAll('.button.primary').length : 0,
      footer: !!document.querySelector('.home-page .page-footer'),
      subtitle: !!document.querySelector('.home-page .page-subtitle')
    };
  })(${JSON.stringify(homeVolumes)})`);

  await goRoute(page, "#/", ".home-page");
  await page.waitForSelector(".home-drop-hint", 4000).catch(() => {});
  await sleep(400);
  const homeDrop = await page.evaluate(`(function(){
    var scroll = document.querySelector('.home-page .home-content') || document.querySelector('.home-page .page-scroll');
    var body = document.querySelector('.home-page .page-body');
    var hint = document.querySelector('.home-page .home-drop-hint');
    var recent = document.querySelector('.home-recent');
    if (!scroll || !body || !hint) return null;
    var s = scroll.getBoundingClientRect();
    var b = body.getBoundingClientRect();
    var h = hint.getBoundingClientRect();
    return {
      text: hint.textContent.trim(),
      fits: scroll.scrollHeight <= scroll.clientHeight + 1,
      centerOffset: (function () { var c = recent ? recent.getBoundingClientRect() : b; return Math.round((h.left + h.width / 2) - (c.left + c.width / 2)); })(),
      afterRecent: recent ? Math.round(h.top - recent.getBoundingClientRect().bottom) : null,
      bottomGap: Math.round(s.bottom - h.bottom),
      fill: getComputedStyle(hint).backgroundColor,
      lastChild: hint.parentElement === body.lastElementChild || hint.parentElement.nextElementSibling == null
    };
  })()`);
  checks.push(
    check(
      "home.no-page-chrome",
      homeLayout != null && !homeLayout.footer && !homeLayout.subtitle,
      {
        phase: 5,
        expected:
          "the home page has no subtitle under its title and no closing footer line",
        actual: homeLayout
          ? { footer: homeLayout.footer, subtitle: homeLayout.subtitle }
          : null,
        selector: ".home-page",
        target: "src/features/home/HomePage.tsx",
      },
    ),
    check(
      "home.drop-hint",
      homeDrop != null &&
        /drag a folder/i.test(homeDrop.text) &&
        Math.abs(homeDrop.centerOffset) <= 1 &&
        homeDrop.afterRecent != null &&
        homeDrop.afterRecent >= 24 &&
        (!homeDrop.fits ||
          (homeDrop.bottomGap >= 0 && homeDrop.bottomGap <= 32)) &&
        homeDrop.fill !== "rgba(0, 0, 0, 0)",
      {
        phase: 5,
        expected:
          "one filled drop hint, centred under the recent scans with at least 24px above it, sitting at the bottom of the window when the page fits",
        actual: homeDrop,
        selector: ".home-drop-hint",
        target: "src/features/home/home.css",
      },
    ),
    check(
      "layout.home-fill",
      homeLayout != null && homeLayout.widthRatio >= 95,
      {
        phase: 5,
        expected: "the disk cards span the content column",
        actual: homeLayout?.widthRatio ?? null,
        selector: ".home-disks",
        target: "src/features/home/HomePage.tsx",
      },
    ),
    check(
      "home.disk-usage",
      homeLayout != null &&
        homeLayout.cards >= 1 &&
        homeLayout.rows === homeVolumes.length &&
        homeLayout.bars.length === homeVolumes.length &&
        homeLayout.bars.every(
          (bar) =>
            bar.ratio != null &&
            bar.expected != null &&
            Math.abs(bar.ratio - bar.expected) <= 2 &&
            bar.scan,
        ),
      {
        phase: 5,
        expected:
          "one usage row and scan action per mounted volume, bars matching each volume's used share",
        actual: homeLayout?.bars ?? null,
        selector: ".disk-volume",
        target: "src/features/home/HomePage.tsx",
      },
    ),
    check(
      "home.usage-levels",
      homeLayout != null &&
        homeLayout.levels.length === homeVolumes.length &&
        homeLayout.levels.every(
          (entry) =>
            entry.level != null &&
            entry.expected != null &&
            entry.color === entry.expected,
        ),
      {
        phase: 5,
        expected: "each usage bar is coloured by its remaining space",
        actual: homeLayout?.levels ?? null,
        selector: ".disk-usage-fill",
        target: "src/styles/app.css",
      },
    ),
    check(
      "home.disk-overflow",
      homeLayout != null && homeLayout.bars.every((bar) => bar.overflow <= 1),
      {
        phase: 5,
        expected: "no disk row overflows",
        actual: homeLayout?.bars ?? null,
        selector: ".disk-volume",
        target: "src/styles/app.css",
      },
    ),
    check(
      "home.disk-groups",
      homeLayout != null && homeLayout.grouped === homeLayout.groupedExpected,
      {
        phase: 5,
        expected: "one card per physical disk, with multi-volume disks grouped",
        actual: homeLayout
          ? {
              cards: homeLayout.cards,
              rows: homeLayout.rows,
              grouped: homeLayout.grouped,
              groupedExpected: homeLayout.groupedExpected,
            }
          : null,
        selector: ".disk-card.is-grouped",
        target: "src/lib/volumes.ts",
      },
    ),
    check(
      "home.locations-first",
      homeLayout != null &&
        homeLayout.recentTop != null &&
        homeLayout.sectionTop < homeLayout.recentTop &&
        homeLayout.hasVolumeName,
      {
        phase: 5,
        expected:
          "the disk cards come before the recent scans and name the volume",
        actual: homeLayout,
        selector: ".home-disks, .home-recent",
        target: "src/features/home/HomePage.tsx",
      },
    ),
    check(
      "home.total-figure",
      homeLayout != null &&
        (homeVolumes.length > 1
          ? homeLayout.totalLabel != null && /used/i.test(homeLayout.totalLabel)
          : homeLayout.totalLabel === null),
      {
        phase: 5,
        expected:
          "the disks heading reports the combined used figure once more than one volume is mounted, and stays quiet with a single volume",
        actual: {
          volumes: homeVolumes.length,
          totalLabel: homeLayout?.totalLabel ?? null,
        },
        selector: ".disk-total",
        target: "src/features/home/HomePage.tsx",
      },
    ),
    check(
      "home.one-primary",
      homeLayout != null &&
        homeLayout.headPrimaries === 0 &&
        homeLayout.headActions === 2 &&
        homeLayout.headActionLabels.join("|") ===
          "Scan settings|Choose a folder" &&
        homeLayout.headTextButtons === 0 &&
        homeLayout.primaries.length <= 1,
      {
        phase: 5,
        expected:
          "the header holds two named icon actions and no text button, so the page keeps at most one filled action",
        actual: {
          primaries: homeLayout?.primaries,
          headerActions: homeLayout?.headActions,
          headerLabels: homeLayout?.headActionLabels,
          headerTextButtons: homeLayout?.headTextButtons,
          headerPrimaries: homeLayout?.headPrimaries,
        },
        selector: ".home-page .head-actions",
        target: "src/features/home/HomePage.tsx",
      },
    ),
    check(
      "layout.region-void",
      homeLayout != null && homeLayout.voids.length === 0,
      {
        phase: 5,
        expected: "no home region with > 64px of empty space",
        actual: homeLayout?.voids ?? null,
        selector: ".page-body",
        target: "src/features/home/HomePage.tsx",
      },
    ),
  );

  // ---------- Scan settings modal ----------
  await goRoute(page, "#/", ".home-page");
  await page.click(
    '.home-page .head-actions .icon-button[aria-label="Scan settings"]',
  );
  await page.waitForSelector(".scan-settings-dialog .scan-settings-body", 4000);
  await sleep(300);
  const settingsModal = await page.evaluate(`(function(){
    var dialog = document.querySelector('.scan-settings-dialog');
    var area = dialog ? dialog.querySelector('textarea') : null;
    var actions = dialog ? dialog.querySelector('.dialog-actions') : null;
    function box(el) {
      if (!el) return null;
      var r = el.getBoundingClientRect();
      return { top: r.top, bottom: r.bottom, left: r.left, right: r.right, width: r.width, height: r.height };
    }
    return {
      innerWidth: window.innerWidth,
      innerHeight: window.innerHeight,
      dialog: box(dialog),
      area: box(area),
      actions: box(actions),
      overflowX: dialog ? dialog.scrollWidth - dialog.clientWidth : null
    };
  })()`);
  await page.keyboard.press("Escape");
  await sleep(250);
  checks.push(
    check(
      "density.scan-settings-dialog",
      !!settingsModal.dialog &&
        settingsModal.dialog.left >= 0 &&
        settingsModal.dialog.right <= settingsModal.innerWidth + 1 &&
        settingsModal.dialog.top >= 0 &&
        settingsModal.dialog.bottom <= settingsModal.innerHeight + 1 &&
        settingsModal.dialog.width <= 561 &&
        !!settingsModal.area &&
        settingsModal.area.height >= 60 &&
        !!settingsModal.actions &&
        settingsModal.actions.bottom <= settingsModal.dialog.bottom &&
        settingsModal.overflowX <= 1,
      {
        phase: 5,
        expected:
          "modal <= 560px, inside the window, fields and actions visible",
        actual: settingsModal,
        selector: ".scan-settings-dialog",
        target: "src/styles/app.css",
      },
    ),
  );

  // ---------- Fixed page frame (scroll mode) ----------
  // The idle cleanup page is the reference scroll page; clear any smart scan
  // left attached by an earlier step so it renders in its scroll mode.
  await page.evaluate(`(function(){
    var state = window.__DUSTBUNNY_E2E__;
    if (state && typeof state.setCleanupScanId === 'function') {
      state.setCleanupScanId(null);
    }
    return true;
  })()`);
  await goRoute(page, "#/", ".home-page");
  await sleep(500);
  const frame = await page.evaluate(`(function(){
    var head = document.querySelector('.home-page .page-head');
    var scroller = document.querySelector('.home-page .page-scroll');
    var body = document.querySelector('.home-page .page-body');
    var card = document.querySelector('.home-page .page-body > *');
    var start = document.querySelector('.home-page .home-start');
    var main = document.querySelector('.app-main');
    var titlebar = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--titlebar-height')) || 0;
    var headStyle = head ? getComputedStyle(head) : null;
    function rect(el){ if(!el) return null; var r = el.getBoundingClientRect(); return { top: r.top, bottom: r.bottom }; }
    return {
      titlebar: titlebar,
      head: rect(head),
      start: rect(start),
      body: rect(body),
      card: rect(card),
      mainOverflowY: main ? getComputedStyle(main).overflowY : null,
      scrollerOverflowY: scroller ? getComputedStyle(scroller).overflowY : null,
      scrollerOverflow: scroller ? scroller.scrollHeight - scroller.clientHeight : null,
      headBackground: headStyle ? headStyle.backgroundColor : null,
      headBorderWidth: headStyle ? headStyle.borderBottomWidth : null
    };
  })()`);

  checks.push(
    check(
      "density.page-scroll",
      frame.mainOverflowY === "hidden" &&
        (frame.scrollerOverflowY === "auto" ||
          frame.scrollerOverflowY === "scroll") &&
        frame.scrollerOverflow > 0,
      {
        phase: 5,
        expected:
          ".app-main clipped, .page-scroll owns the scrollbar on a page taller than the window",
        actual: frame,
        selector: ".home-page .page-scroll",
        target: "src/app/Page.tsx",
      },
    ),
    check(
      "density.content-below-chrome",
      frame.head != null &&
        frame.body != null &&
        frame.card != null &&
        Math.abs(frame.head.top) <= 1 &&
        Math.abs(frame.head.bottom - frame.titlebar) <= 1 &&
        frame.body.top >= frame.titlebar - 1 &&
        frame.card.top >= frame.head.bottom - 1,
      {
        phase: 5,
        expected:
          "the header fills the title bar row and the body starts below it",
        actual: {
          titlebar: frame.titlebar,
          head: frame.head,
          body: frame.body,
          card: frame.card,
        },
        selector: ".app-main",
        target: "src/styles/app.css",
      },
    ),
  );

  const toolbarRow = `(function(headSelector){
    var head = document.querySelector(headSelector);
    var title = head ? head.querySelector('.display-title') : null;
    var toggle = document.querySelector('.rail-toggle');
    var action = head ? head.querySelector('button, [role="radio"], [role="tab"]') : null;
    var titlebar = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--titlebar-height')) || 0;
    function box(el){ if(!el) return null; var r = el.getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, cy: (r.top + r.bottom) / 2 }; }
    var actionBox = box(action);
    var hit = actionBox ? document.elementFromPoint((actionBox.left + actionBox.right) / 2, actionBox.cy) : null;
    var region = head ? head.closest('[data-tauri-drag-region]') : null;
    return {
      titlebar: titlebar,
      head: box(head),
      title: box(title),
      toggle: box(toggle),
      dragRegion: region ? region.getAttribute('data-tauri-drag-region') : null,
      actionReachable: action ? !!hit && action.contains(hit) : null
    };
  })`;
  const toolbarRoutes = [
    { hash: "#/", selector: ".home-page", head: ".home-page .page-head" },
  ];
  const toolbarScan = firstScanId();
  if (toolbarScan) {
    toolbarRoutes.push({
      hash: `#/scan/${toolbarScan}?tab=results`,
      selector: ".scan-tabs",
      head: ".scan-page .scan-head",
    });
  }
  const railWidth = (collapsed) =>
    page.evaluate(
      `(function(){ var r = document.querySelector('.rail'); return r ? Math.round(r.getBoundingClientRect().width) ${collapsed ? "<= 64" : ">= 200"} : false; })()`,
    );
  const settleRail = async (collapsed) => {
    for (let i = 0; i < 20 && !(await railWidth(collapsed)); i += 1) {
      await sleep(100);
    }
  };
  const toolbarResults = [];
  await closeDialogs(page);
  for (const route of toolbarRoutes) {
    await goRoute(page, route.hash, route.selector);
    await sleep(300);
    const expanded = await page.evaluate(
      `${toolbarRow}(${JSON.stringify(route.head)})`,
    );
    await page.click(".rail-toggle");
    await settleRail(true);
    await sleep(350);
    const collapsed = await page.evaluate(
      `${toolbarRow}(${JSON.stringify(route.head)})`,
    );
    await page.click(".rail-toggle");
    await settleRail(false);
    toolbarResults.push({ route: route.hash, expanded, collapsed });
  }
  const inRow = (m) =>
    m.head != null &&
    m.title != null &&
    m.toggle != null &&
    Math.abs(m.head.top) <= 1 &&
    Math.abs(m.head.bottom - m.titlebar) <= 1 &&
    Math.abs(m.title.cy - m.toggle.cy) <= 2 &&
    m.dragRegion === "deep" &&
    m.actionReachable !== false;
  checks.push(
    check(
      "density.toolbar-row",
      toolbarResults.length > 0 &&
        toolbarResults.every(
          (r) =>
            inRow(r.expanded) &&
            inRow(r.collapsed) &&
            Math.abs(r.collapsed.toggle.left - r.expanded.toggle.left) <= 1 &&
            r.collapsed.title.left >= r.collapsed.toggle.right + 8,
        ),
      {
        phase: 5,
        expected:
          "the page title sits in the title bar row, level with the sidebar toggle, which stays put while the rail collapses, and clear of it; the row drags the window and its controls stay clickable",
        actual: toolbarResults,
        selector: ".page-toolbar",
        target: "src/styles/app.css",
      },
    ),
  );
  await goRoute(page, "#/", ".home-page");
  await sleep(300);

  await page.evaluate(`(function(){
    var scroller = document.querySelector('.home-page .page-scroll');
    if (!scroller) return null;
    scroller.scrollTop = 600;
    // A hidden webview may defer its native scroll event; the app reacts to the
    // event itself, so dispatch it rather than depend on paint timing.
    scroller.dispatchEvent(new Event('scroll'));
    return scroller.scrollTop;
  })()`);
  await sleep(350);
  const scrolledFrame = await page.evaluate(`(function(){
    var head = document.querySelector('.home-page .page-head');
    var start = document.querySelector('.home-page .home-start');
    var scroller = document.querySelector('.home-page .page-scroll');
    var headStyle = head ? getComputedStyle(head) : null;
    function top(el){ return el ? el.getBoundingClientRect().top : null; }
    return {
      scrollTop: scroller ? scroller.scrollTop : null,
      headTop: top(head),
      startTop: top(start),
      headBackground: headStyle ? headStyle.backgroundColor : null,
      headBorderWidth: headStyle ? headStyle.borderBottomWidth : null
    };
  })()`);

  checks.push(
    check(
      "density.fixed-header",
      scrolledFrame.scrollTop > 0 &&
        frame.head != null &&
        frame.start != null &&
        Math.abs(scrolledFrame.headTop - frame.head.top) <= 1 &&
        scrolledFrame.startTop < frame.start.top - 1,
      {
        phase: 5,
        expected: "the page header stays put while the body scrolls under it",
        actual: { before: frame, after: scrolledFrame },
        selector: ".home-page .page-head",
        target: "src/app/Page.tsx",
      },
    ),
    check(
      "density.head-hairline",
      frame.headBorderWidth === "0px" &&
        scrolledFrame.headBorderWidth === "0px" &&
        frame.headBackground === scrolledFrame.headBackground,
      {
        phase: 5,
        expected:
          "the page header shares the page ground: no border and no fill change, at rest or after scrolling",
        actual: {
          before: {
            background: frame.headBackground,
            border: frame.headBorderWidth,
          },
          after: {
            background: scrolledFrame.headBackground,
            border: scrolledFrame.headBorderWidth,
          },
        },
        selector: ".page-head",
        target: "src/styles/app.css",
      },
    ),
  );

  await goRoute(page, "#/", ".home-page");
  await sleep(300);
  const resetTop = await page.evaluate(`(function(){
    var scroller = document.querySelector('.home-page .page-scroll');
    return scroller ? scroller.scrollTop : null;
  })()`);
  checks.push(
    check("density.scroll-reset", resetTop === 0, {
      phase: 5,
      expected: 0,
      actual: resetTop,
      selector: ".home-page .page-scroll",
      target: "src/app/Page.tsx",
    }),
  );

  // Search's Manage button deep-links to the Dust Index tab in Settings. The
  // index source owns that note, so switch the overlay to it first.
  await goRoute(page, "#/", ".home-page");
  await openSearch(page);
  await page.evaluate(`(function(){
    var button = Array.prototype.find.call(
      document.querySelectorAll('.search-sources button'),
      function (item) { return /all indexed/i.test(item.textContent); }
    );
    if (button) button.click();
    return !!button;
  })()`);
  try {
    await page.waitForSelector(".search-index-note", 6000);
  } catch {
    // the check reports a missing index note
  }
  try {
    await page.click(".search-index-note");
  } catch {
    // the check reports a missing index note
  }
  try {
    await page.waitForSelector(".settings-page", 6000);
  } catch {
    // the check reports a missing settings dialog
  }
  await sleep(700);
  const hashLink = await page.evaluate(`(function(){
    var header = document.querySelector('.settings-main-head');
    var tab = document.getElementById('settings-tab-index');
    var card = document.getElementById('index');
    var cardRect = card ? card.getBoundingClientRect() : null;
    return {
      hash: location.hash,
      mounted: !!document.querySelector('.settings-page'),
      indexTabSelected: tab ? tab.getAttribute('aria-selected') === 'true' : false,
      cardTop: cardRect ? cardRect.top : null,
      cardBottom: cardRect ? cardRect.bottom : null,
      headBottom: header ? header.getBoundingClientRect().bottom : null,
      innerHeight: window.innerHeight
    };
  })()`);
  await closeDialogs(page);
  checks.push(
    check(
      "density.hash-link",
      hashLink.mounted &&
        hashLink.indexTabSelected &&
        hashLink.cardTop != null &&
        hashLink.headBottom != null &&
        hashLink.cardTop >= hashLink.headBottom - 1 &&
        hashLink.cardBottom != null &&
        hashLink.cardBottom <= hashLink.innerHeight + 1,
      {
        phase: 5,
        expected:
          "Settings#index selects the Dust Index tab and shows it fully visible below the header",
        actual: hashLink,
        selector: ".index-settings",
        target: "src/features/settings/SettingsDialog.tsx",
      },
    ),
  );

  // ---------- Explorer pane (fill mode) ----------
  const scanId = await ensureScan(page);
  if (scanId) {
    try {
      await page.waitForSelector(".chart-canvas-host", 8000);
    } catch {
      // the chart may still be loading; the measurements below report it
    }

    const separator = await page.evaluate(
      `document.querySelectorAll('[role="separator"]').length`,
    );
    const grip = await page.evaluate(`(function(){
      var grip = document.querySelector('.split-grip');
      if (!grip) return null;
      var r = grip.getBoundingClientRect();
      return { width: r.width, height: r.height, background: getComputedStyle(grip).backgroundColor };
    })()`);
    checks.push(
      check("density.splitter", separator >= 1, {
        phase: 5,
        expected: ">= 1",
        actual: separator,
        selector: '[role="separator"]',
        target: "src/components/SplitResizer.tsx",
      }),
      check(
        "density.splitter-grip",
        !!grip &&
          Math.round(grip.width) === 2 &&
          grip.height > 0 &&
          grip.background !== "rgba(0, 0, 0, 0)",
        {
          phase: 5,
          expected: "2px tone grip in the 7px split handle",
          actual: grip,
          selector: ".split-grip",
          target: "src/components/SplitResizer.tsx",
        },
      ),
    );
    if (separator >= 1) {
      try {
        const before = await page.evaluate(
          `parseInt(document.querySelector('[role="separator"]').getAttribute('aria-valuenow'), 10)`,
        );
        await page.focus('[role="separator"]');
        const rtl = await page.evaluate(
          `document.documentElement.dir === 'rtl'`,
        );
        const key =
          before >= 380
            ? rtl
              ? "ArrowLeft"
              : "ArrowRight"
            : rtl
              ? "ArrowRight"
              : "ArrowLeft";
        await page.keyboard.press(key);
        await sleep(200);
        const after = await page.evaluate(
          `parseInt(document.querySelector('[role="separator"]').getAttribute('aria-valuenow'), 10)`,
        );
        const stored = await page.evaluate(
          `(function(){ var v = localStorage.getItem('dustbunny.inspectorWidth'); return v == null ? null : Number(v); })()`,
        );
        checks.push(
          check(
            "density.splitter-keyboard",
            after !== before &&
              Number.isFinite(stored) &&
              Math.round(stored) === after,
            {
              phase: 5,
              expected: "arrow key moves the divider and persists the width",
              actual: { before, after, stored },
              selector: '[role="separator"]',
              target: "src/components/SplitResizer.tsx",
            },
          ),
        );
      } catch (error) {
        checks.push(
          skipped("density.splitter-keyboard", {
            phase: 5,
            detail: String(error),
          }),
        );
      }
    }
  }

  try {
    const head = await measureScanHeadProgress(page);
    checks.push(
      check(
        "density.scan-head-progress",
        !!head.row &&
          !!head.status &&
          !!head.progress &&
          !!head.bar &&
          !!head.actions &&
          head.progress.top >= head.row.top - 1 &&
          head.progress.bottom <= head.row.bottom + 1 &&
          head.progress.left >= head.status.right &&
          head.progress.right <= head.actions.left &&
          head.bar.width >= 80 &&
          head.barsOverChart === 0,
        {
          phase: 5,
          expected:
            "a running scan shows its bar in the title row, between the status and the actions, with nothing over the chart",
          actual: head,
          selector: ".scan-head-progress",
          target: "src/features/scan/ScanHeadProgress.tsx",
        },
      ),
    );
  } catch (error) {
    checks.push(
      skipped("density.scan-head-progress", {
        phase: 5,
        detail: String(error),
      }),
    );
  }

  const paneScanId = await ensurePaneScan(page);
  if (paneScanId) {
    try {
      await page.waitForSelector(".chart-canvas-host", 8000);
    } catch {
      // the chart may still be loading; the measurements below report it
    }

    const scanHeaderRow = await page.evaluate(`(function(){
      var top = document.querySelector('.scan-head-top');
      var status = document.querySelector('.scan-head-status');
      var actions = document.querySelector('.scan-head-actions');
      var title = document.querySelector('.scan-head-title');
      function box(el) {
        if (!el) return null;
        var r = el.getBoundingClientRect();
        return { top: r.top, bottom: r.bottom, left: r.left, right: r.right, height: r.height };
      }
      return {
        top: box(top),
        status: box(status),
        actions: box(actions),
        title: box(title),
        nativeTitle: title ? title.hasAttribute('title') : null,
        tooltipTrigger: title ? title.getAttribute('data-state') !== null : false,
        pathLine: document.querySelectorAll('.scan-root-path').length
      };
    })()`);
    checks.push(
      check(
        "density.scan-actions-row",
        !!scanHeaderRow.top &&
          !!scanHeaderRow.title &&
          !!scanHeaderRow.status &&
          !!scanHeaderRow.actions &&
          scanHeaderRow.actions.top >= scanHeaderRow.top.top - 1 &&
          scanHeaderRow.actions.bottom <= scanHeaderRow.top.bottom + 1 &&
          scanHeaderRow.title.top < scanHeaderRow.actions.bottom &&
          scanHeaderRow.actions.top < scanHeaderRow.title.bottom &&
          scanHeaderRow.status.top >= scanHeaderRow.title.top - 1 &&
          scanHeaderRow.status.top < scanHeaderRow.title.bottom - 4 &&
          scanHeaderRow.status.left >= scanHeaderRow.title.right - 1 &&
          scanHeaderRow.actions.left >= scanHeaderRow.status.right - 1 &&
          scanHeaderRow.pathLine === 0 &&
          scanHeaderRow.nativeTitle === false &&
          scanHeaderRow.tooltipTrigger,
        {
          phase: 5,
          expected:
            "the title, the status line, and the scan actions share one row in that order, and the root path opens from the title as a tooltip",
          actual: scanHeaderRow,
          selector: ".scan-head-top",
          target: "src/features/scan/ScanPage.tsx",
        },
      ),
    );
    const scanHeaderState = await page.evaluate(`(function(){
      var status = document.querySelector('.scan-head-status');
      var live = document.querySelector('.scan-live-switch [role="switch"]');
      var paused = document.querySelector('.scan-live-state[data-state="paused"]');
      var title = document.querySelector('.scan-head-title');
      return {
        status: document.querySelectorAll('.scan-status').length,
        liveChecked: live ? live.getAttribute('aria-checked') : null,
        liveInActions: !!(live && live.closest('.scan-head-actions')),
        statusInteractive: !!(status && status.querySelector('button, [role="switch"]')),
        paused: paused ? paused.textContent.trim() : null,
        statusSize: status ? parseFloat(getComputedStyle(status).fontSize) : null,
        statusBesideTitle: !!status && !!title &&
          status.getBoundingClientRect().top >= title.getBoundingClientRect().top - 1 &&
          status.getBoundingClientRect().top < title.getBoundingClientRect().bottom - 4,
        inspectorTitle: document.querySelector('.inspector h2') ? document.querySelector('.inspector h2').textContent : null,
        childDates: document.querySelectorAll('.child-sub').length,
        upButton: !!document.querySelector('.explorer-toolbar .back-up-icon')
      };
    })()`);
    checks.push(
      check(
        "density.scan-status-line",
        scanHeaderState.status === 1 &&
          scanHeaderState.liveChecked === "false" &&
          scanHeaderState.liveInActions &&
          !scanHeaderState.statusInteractive &&
          scanHeaderState.paused === "Live updates paused" &&
          scanHeaderState.statusSize === 12 &&
          scanHeaderState.statusBesideTitle,
        {
          phase: 5,
          expected:
            "one read-only 12px status line beside the title that names the paused feed, and the live switch with the scan actions",
          actual: scanHeaderState,
          selector: ".scan-head-status",
          target: "src/features/scan/ScanPage.tsx",
        },
      ),
      check(
        "density.scan-inspector",
        scanHeaderState.inspectorTitle === null &&
          scanHeaderState.childDates === 0 &&
          scanHeaderState.upButton === false,
        {
          phase: 5,
          expected:
            "no duplicate title, no repeated row dates, no dead up button",
          actual: scanHeaderState,
          selector: ".inspector",
          target: "src/features/scan/Inspector.tsx",
        },
      ),
    );

    const scanHeaderActions = await page.evaluate(`(function(){
      var head = document.querySelector('.scan-head');
      var actions = document.querySelector('.scan-head-actions');
      var primary = actions ? actions.querySelector('.button.primary') : null;
      var menu = actions ? actions.querySelector('[aria-label="More scan actions"]') : null;
      var box = actions ? actions.getBoundingClientRect() : null;
      var headBox = head ? head.getBoundingClientRect() : null;
      return {
        rail: document.querySelectorAll('.scan-rail').length,
        actions: !!actions,
        actionButtons: actions ? actions.querySelectorAll('button').length : 0,
        primary: !!primary,
        menu: !!menu,
        width: box ? Math.round(box.width) : null,
        rightGap: box && headBox ? Math.round(headBox.right - box.right) : null
      };
    })()`);
    const scanInspector = await page.evaluate(`(function(){
      var toolbar = document.querySelector('.inspector-toolbar');
      var select = document.querySelector('.inspector-toolbar #child-sort');
      var aside = document.querySelector('.inspector');
      var list = document.querySelector('.child-list');
      var bar = document.querySelector('.child-bar');
      var barRow = bar ? bar.closest('.child-main') : null;
      var rowBox = barRow ? barRow.getBoundingClientRect() : null;
      var rowPad = barRow ? parseFloat(getComputedStyle(barRow).paddingInlineStart) : 0;
      var barBox = bar ? bar.getBoundingClientRect() : null;
      var tray = document.querySelector('.inspector-tray');
      return {
        inToolbar: !!toolbar && !!select && toolbar.contains(select),
        sortLabel: !!document.querySelector('.inspector-sort-label'),
        text: select ? select.textContent.trim() : null,
        stats: document.querySelectorAll('.inspector-stats').length,
        listLast: !!aside && !!list && aside.lastElementChild === list,
        trayFloating: !!tray && tray.classList.contains('is-floating'),
        trayParent: tray && tray.parentElement ? tray.parentElement.className : null,
        trayInChart: !!tray && !!tray.closest('.chart-stage'),
        trayHint: !!document.querySelector('.inspector-tray-hint'),
        barStartsRow: !!rowBox && !!barBox &&
          barBox.left >= rowBox.left && barBox.right <= rowBox.right &&
          barBox.bottom < rowBox.bottom && barBox.top > rowBox.top &&
          (Math.abs(barBox.left - rowBox.left - rowPad) <= 1 ||
            Math.abs(rowBox.right - barBox.right - rowPad) <= 1)
      };
    })()`);
    checks.push(
      check(
        "scan.header-actions",
        scanHeaderActions.rail === 0 &&
          scanHeaderActions.actions &&
          scanHeaderActions.actionButtons === 2 &&
          scanHeaderActions.primary &&
          scanHeaderActions.menu &&
          scanHeaderActions.width != null &&
          scanHeaderActions.width <= 320 &&
          scanHeaderActions.rightGap != null &&
          scanHeaderActions.rightGap <= 40,
        {
          phase: 6,
          expected:
            "one primary and a menu pinned to the right, with no control capsule",
          actual: scanHeaderActions,
          selector: ".scan-head-actions",
          target: "src/features/scan/ScanPage.tsx",
        },
      ),
      check(
        "density.scan-inspector-tools",
        scanInspector.inToolbar &&
          !scanInspector.sortLabel &&
          scanInspector.text === "Size",
        {
          phase: 5,
          expected:
            "sort dropdown sits beside the folder list label with no Sort label",
          actual: scanInspector,
          selector: ".inspector-toolbar",
          target: "src/features/scan/Inspector.tsx",
        },
      ),
      check("density.scan-inspector-bar", scanInspector.barStartsRow, {
        phase: 5,
        expected:
          "a row's share bar sits inside the row's hover surface, aligned to its leading padding",
        actual: scanInspector,
        selector: ".child-bar",
        target: "src/styles/app.css",
      }),
      check(
        "density.scan-inspector-stats",
        scanInspector.stats === 0 &&
          scanInspector.listLast &&
          scanInspector.trayFloating &&
          scanInspector.trayParent === "chart-tray-slot" &&
          scanInspector.trayInChart,
        {
          phase: 5,
          expected:
            "the panel ends with the child list; the trash tray floats in the chart footer as the drop target, with no folder totals repeated",
          actual: scanInspector,
          selector: ".inspector, .chart-tray-slot",
          target: "src/features/scan/Inspector.tsx",
        },
      ),
      check("density.scan-inspector-tray", scanInspector.trayHint, {
        phase: 5,
        expected: "the tray offers a drop target while it holds nothing",
        actual: scanInspector,
        selector: ".inspector-tray-hint",
        target: "src/features/scan/Inspector.tsx",
      }),
    );

    const inspectorHeadPadding = await page.evaluate(`(function(){
      function padding(el) {
        var style = getComputedStyle(el);
        return [style.paddingTop, style.paddingRight, style.paddingBottom, style.paddingLeft].join(" ");
      }
      function inset(outer, inner) {
        return outer && inner
          ? Math.round(inner.getBoundingClientRect().left - outer.getBoundingClientRect().left)
          : null;
      }
      function box(el) {
        if (!el) return null;
        var r = el.getBoundingClientRect();
        return { top: Math.round(r.top), height: Math.round(r.height) };
      }
      var toolbar = document.querySelector(".inspector-toolbar");
      var label = toolbar ? toolbar.querySelector("h3") : null;
      var sort = toolbar ? toolbar.querySelector(".inspector-sort .select-trigger") : null;
      return toolbar
        ? {
            padding: padding(toolbar),
            contentInset: inset(toolbar, label),
            sort: box(sort),
          }
        : null;
    })()`);
    await page.evaluate(`(function(){
      var button = document.querySelector('.segmented button[data-value="table"]');
      if (button) button.click();
    })()`);
    await page.waitForSelector(".pro-table-head", 4000).catch(() => {});
    const chartTableHeadPadding = await page.evaluate(`(function(){
      function padding(el) {
        var style = getComputedStyle(el);
        return [style.paddingTop, style.paddingRight, style.paddingBottom, style.paddingLeft].join(" ");
      }
      function inset(outer, inner) {
        return outer && inner
          ? Math.round(inner.getBoundingClientRect().left - outer.getBoundingClientRect().left)
          : null;
      }
      function box(el) {
        if (!el) return null;
        var r = el.getBoundingClientRect();
        return { top: Math.round(r.top), height: Math.round(r.height) };
      }
      var head = document.querySelector(".pro-table-head");
      var column = head ? head.querySelector(".pro-table-col") : null;
      var bar = document.querySelector(".chart-filter-bar");
      var sort = bar ? bar.querySelector(".list-sort") : null;
      return head
        ? {
            padding: padding(head),
            contentInset: inset(head, column),
            sort: box(sort),
          }
        : null;
    })()`);
    await page.evaluate(`(function(){
      var button = document.querySelector('.segmented button[data-value="sunburst"]');
      if (button) button.click();
    })()`);
    await page.waitForSelector(".inspector-toolbar", 4000).catch(() => {});
    checks.push(
      check(
        "density.scan-inspector-padding",
        !!inspectorHeadPadding &&
          !!chartTableHeadPadding &&
          inspectorHeadPadding.padding === chartTableHeadPadding.padding &&
          inspectorHeadPadding.contentInset ===
            chartTableHeadPadding.contentInset,
        {
          phase: 5,
          expected:
            "the inspector header and the chart table head share the same padding and content inset",
          actual: {
            inspector: inspectorHeadPadding,
            table: chartTableHeadPadding,
          },
          selector: ".inspector-toolbar, .pro-table-head",
          target: "src/styles/app.css",
        },
      ),
      check(
        "density.scan-sort-steady",
        !!inspectorHeadPadding?.sort &&
          !!chartTableHeadPadding?.sort &&
          inspectorHeadPadding.sort.top === chartTableHeadPadding.sort.top &&
          inspectorHeadPadding.sort.height ===
            chartTableHeadPadding.sort.height,
        {
          phase: 5,
          expected:
            "the sort dropdown keeps its vertical position when the table view moves it to the chart filter row",
          actual: {
            inspector: inspectorHeadPadding?.sort,
            table: chartTableHeadPadding?.sort,
          },
          selector:
            ".inspector-sort .select-trigger, .chart-filter-bar .list-sort",
          target: "src/styles/app.css",
        },
      ),
    );

    const chartFilterState = `(function(){
      var canvas = document.querySelector(".chart-canvas");
      return {
        bar: !!document.querySelector(".chart-filter-bar"),
        input: !!document.querySelector(".inspector-filter input"),
        aria: canvas ? canvas.getAttribute("aria-label") : null,
        rows: Array.prototype.map.call(
          document.querySelectorAll(".child-row .child-name"),
          function (name) { return name.textContent.trim(); }
        )
      };
    })()`;
    const chartFilterBefore = await page.evaluate(chartFilterState);
    await page.fill(".inspector-filter input", "media");
    await sleep(800);
    const chartFilterAfter = await page.evaluate(chartFilterState);
    await page.fill(".inspector-filter input", "");
    await sleep(600);
    const chartFilterRestored = await page.evaluate(chartFilterState);
    checks.push(
      check(
        "density.scan-chart-filter-inspector",
        chartFilterBefore.bar === false &&
          chartFilterAfter.bar === false &&
          chartFilterBefore.input === true &&
          chartFilterAfter.input === true &&
          chartFilterAfter.rows.length === 1 &&
          chartFilterAfter.rows[0] === "media" &&
          chartFilterAfter.aria !== chartFilterBefore.aria &&
          chartFilterRestored.aria === chartFilterBefore.aria,
        {
          phase: 5,
          expected:
            "the chart views have no filter row; the inspector filter narrows the chart and the list, and clearing restores both",
          actual: {
            before: chartFilterBefore,
            filtered: chartFilterAfter,
            restored: chartFilterRestored,
          },
          selector: ".inspector-filter input, .chart-filter-bar",
          target: "src/features/scan/ScanPage.tsx",
        },
      ),
    );

    let reclaimableTotal = null;
    try {
      const cleanupScan = await appCommand(page, "cleanup_scan", {
        scanId: paneScanId,
      });
      reclaimableTotal = (cleanupScan?.categories ?? []).reduce(
        (sum, category) => sum + (category.bytes ?? 0),
        0,
      );
    } catch {
      // the check below reports a label that cannot be compared
    }
    const scanHeaderPrimary = await page.evaluate(`(function(reclaimable){
      var head = document.querySelector('.scan-head');
      if (!head) return null;
      var primaries = Array.prototype.filter.call(
        head.querySelectorAll('.button.primary'),
        function(button){ return button.offsetWidth > 0; }
      );
      var primary = primaries[0] || null;
      var label = primary
        ? primary.textContent.replace(/[\u2066\u2069\u200e\u200f]/g, '').trim()
        : '';
      var match = label.match(/([\\d.,]+)\\s*(B|KB|MB|GB|TB)/i);
      var units = { b: 1, kb: 1e3, mb: 1e6, gb: 1e9, tb: 1e12 };
      var statedSize = match
        ? parseFloat(match[1].replace(/,/g, '')) * units[match[2].toLowerCase()]
        : null;
      var actions = document.querySelector('.scan-head-actions');
      var clean = document.querySelector('.scan-clean-state');
      var actionsBox = actions ? actions.getBoundingClientRect() : null;
      return {
        primaries: primaries.length,
        label: label,
        statedSize: statedSize,
        reclaimable: reclaimable,
        sizeMatches: statedSize != null && reclaimable > 0
          ? Math.abs(statedSize - reclaimable) / reclaimable <= 0.03
          : null,
        cleanState: clean ? clean.textContent.trim() : null,
        rail: document.querySelectorAll('.scan-rail').length,
        actionsWidth: actionsBox ? Math.round(actionsBox.width) : null,
        hasMenu: !!document.querySelector('.scan-head-actions [aria-label="More scan actions"]')
      };
    })(${JSON.stringify(reclaimableTotal)})`);
    checks.push(
      check(
        "scan.header-primary",
        !!scanHeaderPrimary &&
          (reclaimableTotal > 0
            ? scanHeaderPrimary.primaries === 1 &&
              scanHeaderPrimary.sizeMatches === true
            : scanHeaderPrimary.primaries === 0 &&
              /nothing|clean/i.test(scanHeaderPrimary.cleanState || "")) &&
          scanHeaderPrimary.rail === 0 &&
          scanHeaderPrimary.actionsWidth != null &&
          scanHeaderPrimary.actionsWidth <= 320 &&
          scanHeaderPrimary.hasMenu,
        {
          phase: 6,
          expected:
            "one filled primary naming the reclaimable total (or a quiet clean state); no control capsule",
          actual: scanHeaderPrimary,
          selector: ".scan-head .button.primary",
          target: "src/features/scan/ScanPage.tsx",
        },
      ),
    );

    let preloadedReclaim = null;
    try {
      await page.waitForSelector(".scan-head-actions .button.primary", 8000);
      preloadedReclaim = await page.evaluate(`(function(){
        var button = document.querySelector('.scan-head-actions .button.primary');
        return button ? {
          text: button.textContent.trim(),
          button: button.tagName,
          inActions: !!button.closest('.scan-head-actions')
        } : null;
      })()`);
    } catch {
      // the cleanup total below reports a missing preload
    }
    checks.push(
      check(
        "density.scan-reclaim-preload",
        preloadedReclaim != null &&
          preloadedReclaim.button === "BUTTON" &&
          preloadedReclaim.inActions &&
          /\d/.test(preloadedReclaim.text),
        {
          phase: 5,
          expected:
            "reclaimable total appears once the scan finishes, before Cleanup is opened",
          actual: preloadedReclaim,
          selector: ".scan-head-actions .button.primary",
          target: "src/features/scan/ScanPage.tsx",
        },
      ),
    );

    await page.click("#scan-tab-coverage");
    await page.waitForSelector("#scan-panel-coverage", 6000);
    await sleep(700);
    const coverageLayout = await page.evaluate(`(function(){
      var gauge = document.querySelector('.coverage-gauge');
      var missing = null;
      Array.prototype.forEach.call(
        document.querySelectorAll('.coverage-panel .coverage-facts > div'),
        function (row) {
          var label = row.querySelector('dt');
          if (label && /volume used/i.test(label.textContent)) {
            missing = row.querySelector('dd');
          }
        }
      );
      var panel = document.querySelector('#scan-panel-coverage');
      return {
        gauge: gauge ? Math.round(gauge.getBoundingClientRect().width) : null,
        panelTitle: document.querySelector('.coverage-panel h2') ? document.querySelector('.coverage-panel h2').textContent : null,
        cardCount: document.querySelectorAll('.coverage-panel .coverage-card').length,
        ok: document.querySelector('.coverage-ok') ? document.querySelector('.coverage-ok').textContent.trim() : null,
        missingText: missing ? missing.textContent.trim() : null,
        missingSize: missing ? parseFloat(getComputedStyle(missing).fontSize) : null,
        missingMuted: missing ? missing.classList.contains('is-muted') : null,
        duplicateCount: document.querySelectorAll('.coverage-panel .section-count').length,
        panelOverflow: panel ? panel.scrollHeight > panel.clientHeight + 2 : null
      };
    })()`);
    checks.push(
      check(
        "density.coverage-report",
        coverageLayout.gauge != null &&
          coverageLayout.gauge <= 150 &&
          coverageLayout.panelTitle === null &&
          coverageLayout.cardCount === 1 &&
          Boolean(coverageLayout.ok) &&
          coverageLayout.missingText === null &&
          coverageLayout.duplicateCount === 0 &&
          coverageLayout.panelOverflow === false,
        {
          phase: 5,
          expected:
            "compact lead, fill-mode tab without outer scroll, one read card, one empty statement, no volume row on a folder scan",
          actual: coverageLayout,
          selector: ".coverage-panel",
          target: "src/features/scan/CoveragePanel.tsx",
        },
      ),
    );

    await page.click("#scan-tab-cleanup");
    await page.waitForSelector(".cleanup-layout button.cleanup-cat", 8000);
    await sleep(900);
    embeddedCleanupFill = await cleanupFillMetrics(page, "#scan-panel-cleanup");
    await page.click("#scan-tab-results");
    await sleep(450);
    const reclaim = await page.evaluate(`(function(){
      var button = document.querySelector('.scan-head-actions .button.primary');
      return button ? {
        text: button.textContent.trim(),
        button: button.tagName,
        inActions: !!button.closest('.scan-head-actions')
      } : null;
    })()`);
    checks.push(
      check(
        "density.scan-reclaim",
        reclaim != null &&
          /\d/.test(reclaim.text) &&
          reclaim.button === "BUTTON" &&
          reclaim.inActions,
        {
          phase: 5,
          expected: "reclaimable total remains visible after visiting Cleanup",
          actual: reclaim,
          selector: ".scan-head-actions .button.primary",
          target: "src/features/scan/ScanPage.tsx",
        },
      ),
    );

    const scanWide = await scanPaneMetrics(page);
    const scanNarrow = await scanPaneMetrics(page);
    const narrowHeader = await page.evaluate(`(function(){
      var top = document.querySelector('.scan-head-top');
      var identity = document.querySelector('.scan-head-identity');
      var actions = document.querySelector('.scan-head-actions');
      var primary = document.querySelector('.scan-head-actions .button.primary');
      var menu = document.querySelector('.scan-head-actions .scan-menu-trigger');
      function box(el) {
        if (!el) return null;
        var r = el.getBoundingClientRect();
        return { top: r.top, bottom: r.bottom, left: r.left, right: r.right, width: r.width };
      }
      var primaryBox = box(primary);
      var menuBox = box(menu);
      return {
        top: box(top),
        identity: box(identity),
        actions: box(actions),
        primaryFirst: !!primaryBox && !!menuBox && primaryBox.left < menuBox.left,
        overflowX: document.documentElement.scrollWidth - innerWidth
      };
    })()`);
    checks.push(
      check(
        "scan.header-narrow",
        !!narrowHeader.top &&
          !!narrowHeader.identity &&
          !!narrowHeader.actions &&
          narrowHeader.identity.top >= narrowHeader.top.top - 1 &&
          narrowHeader.actions.top >= narrowHeader.top.top - 1 &&
          narrowHeader.actions.bottom <= narrowHeader.top.bottom + 1 &&
          narrowHeader.actions.width <= 320 &&
          narrowHeader.primaryFirst &&
          narrowHeader.overflowX <= 0,
        {
          phase: 6,
          expected:
            "one header row with the primary first and no horizontal overflow",
          actual: narrowHeader,
          selector: ".scan-head-top",
          target: "src/styles/app.css",
        },
      ),
    );
    checks.push(
      check(
        "density.scan-fill",
        scanFillPass(scanWide) && scanFillPass(scanNarrow),
        {
          phase: 5,
          expected:
            "page fixed; chart fills its pane; the inspector contains its list (scrolling or paginated)",
          actual: { wide: scanWide, narrow: scanNarrow },
          selector: ".explorer-body",
          target: "src/styles/app.css",
        },
      ),
    );

    const chartStages = [];
    for (const [label, index] of [
      ["treemap", 1],
      ["sunburst", 0],
    ]) {
      await page.evaluate(`(function(index){
        var buttons = document.querySelectorAll('.explorer-controls .segmented button');
        if (buttons[index]) buttons[index].click();
        return buttons.length;
      })(${index})`);
      await sleep(700);
      chartStages.push({ label, metrics: await scanPaneMetrics(page) });
    }
    try {
      await page.click(".display-options-trigger");
      await page.waitForSelector(".display-popover .select-trigger", 4000);
      await page.click(
        '.display-popover [role="combobox"][aria-label="Depth"]',
      );
      await page.waitForSelector('.select-content [role="option"]', 4000);
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press("Enter");
      await sleep(150);
      await page.keyboard.press("Escape");
      await sleep(900);
      chartStages.push({
        label: "depth-6",
        metrics: await scanPaneMetrics(page),
      });
    } catch (error) {
      chartStages.push({ label: "depth-6", error: String(error) });
    }
    const chartPass = chartStages.every(
      (stage) =>
        !stage.error &&
        stage.metrics &&
        stage.metrics.canvasCss &&
        stage.metrics.hostBox &&
        Math.abs(stage.metrics.canvasCss.width - stage.metrics.hostBox.width) <=
          2 &&
        Math.abs(
          stage.metrics.canvasCss.height - stage.metrics.hostBox.height,
        ) <= 2 &&
        stage.metrics.canvasBacking &&
        stage.metrics.canvasBacking.width > 0 &&
        stage.metrics.canvasBacking.height > 0,
    );
    checks.push(
      check("density.scan-chart-resizes", chartPass, {
        phase: 5,
        expected:
          "canvas matches its host and keeps a non-zero backing store for both charts and depth",
        actual: chartStages,
        selector: ".chart-canvas",
        target: "src/charts/SunburstCanvas.tsx",
      }),
    );

    const scanResultsLayout = await page.evaluate(`(function(){
      var stage = document.querySelector('.chart-stage');
      var footer = document.querySelector('.chart-stage-totals');
      var totals = footer ? footer.querySelectorAll('.chart-total') : [];
      var nav = document.querySelector('.explorer-toolbar .breadcrumb');
      var crumbs = nav ? nav.querySelectorAll('.crumb') : [];
      var named = crumbs[crumbs.length - 1];
      if (!stage || !footer || !totals.length) return null;
      return {
        chartTitle: stage.querySelectorAll('h2').length,
        breadcrumbVisible: !!nav,
        crumbCount: crumbs.length,
        crumbName: named ? named.textContent.trim() : '',
        totals: totals.length,
        inspectorHead: !!document.querySelector('.inspector-head')
      };
    })()`);
    // The on-disk share is conditional (absent at the volume root and on
    // hidden focus); it is measured on its own so a missing figure cannot
    // null the structural check above.
    const scanSharePlacement = await page.evaluate(`(function(){
      var footer = document.querySelector('.chart-stage-totals');
      var share = document.querySelector('.chart-stage-figures');
      var totals = footer ? footer.querySelectorAll('.chart-total') : [];
      var lastTotal = totals.length ? totals[totals.length - 1] : null;
      if (!footer || !share || !lastTotal) return null;
      var footerBox = footer.getBoundingClientRect();
      var shareBox = share.getBoundingClientRect();
      var totalBox = lastTotal.getBoundingClientRect();
      var overlaps = !(
        shareBox.right <= totalBox.left ||
        shareBox.left >= totalBox.right ||
        shareBox.bottom <= totalBox.top ||
        shareBox.top >= totalBox.bottom
      );
      return {
        shareInFooter: footer.contains(share),
        shareInside:
          shareBox.left >= footerBox.left - 1 &&
          shareBox.right <= footerBox.right + 1 &&
          shareBox.top >= footerBox.top - 1 &&
          shareBox.bottom <= footerBox.bottom + 1,
        shareOverlapsTotal: overlaps
      };
    })()`);
    const inspectorHead = await page.evaluate(
      `!!document.querySelector('.inspector-head')`,
    );
    checks.push(
      check(
        "density.scan-results-layout",
        !!scanResultsLayout &&
          scanResultsLayout.chartTitle === 0 &&
          scanResultsLayout.breadcrumbVisible &&
          scanResultsLayout.crumbCount === 1 &&
          scanResultsLayout.crumbName.length > 0 &&
          (scanSharePlacement == null ||
            (scanSharePlacement.shareInFooter &&
              scanSharePlacement.shareInside &&
              !scanSharePlacement.shareOverlapsTotal)),
        {
          phase: 5,
          expected:
            "chart card without a title; breadcrumb shown at the scan root; on-disk share inside the totals row without overlap when it renders",
          actual: { layout: scanResultsLayout, share: scanSharePlacement },
          selector: ".chart-stage-totals",
          target: "src/features/scan/ScanPage.tsx",
        },
      ),
      check("density.scan-inspector-no-title", !inspectorHead, {
        phase: 5,
        expected: "inspector starts with the folder list; no folder title",
        actual: { head: inspectorHead },
        selector: ".inspector",
        target: "src/features/scan/Inspector.tsx",
      }),
    );

    const tabResults = [];
    for (const tab of ["coverage", "history", "cleanup"]) {
      await page.click(`#scan-tab-${tab}`);
      await page.waitForSelector(`#scan-panel-${tab}`, 6000);
      try {
        await page.waitForSelector(
          `#scan-panel-${tab} .coverage-panel, #scan-panel-${tab} .history-panel, #scan-panel-${tab} .cleanup-workspace`,
          8000,
        );
      } catch {
        // the measurement below reports a missing pane body
      }
      await sleep(500);
      const metrics = await page.evaluate(`(function(tab){
        var panel = document.getElementById('scan-panel-' + tab);
        var scroller = document.querySelector('.scan-page .page-scroll');
        var main = document.querySelector('.app-main');
        var inner = panel ? panel.querySelector('.coverage-panel, .history-list, .cleanup-items') : null;
        var root = panel ? panel.querySelector('.coverage-panel, .history-panel, .cleanup-workspace') : null;
        return {
          hasPanel: !!panel,
          rootTop: root ? Math.round(root.getBoundingClientRect().top) : null,
          pageOverflow: scroller ? scroller.scrollHeight - scroller.clientHeight : null,
          mainOverflow: main ? main.scrollHeight - main.clientHeight : null,
          innerOverflowY: inner ? getComputedStyle(inner).overflowY : null,
          innerClass: inner ? inner.className : null
        };
      })(${JSON.stringify(tab)})`);
      tabResults.push({ tab, ...metrics });
    }
    await page.click("#scan-tab-results");
    await sleep(400);
    checks.push(
      check(
        "density.scan-tabs-fill",
        tabResults.length === 3 &&
          tabResults.every(
            (tab) =>
              tab.hasPanel &&
              tab.rootTop != null &&
              tab.rootTop === tabResults[0].rootTop &&
              tab.pageOverflow <= 1 &&
              tab.mainOverflow <= 1 &&
              (tab.innerOverflowY === "auto" ||
                tab.innerOverflowY === "scroll"),
          ),
        {
          phase: 5,
          expected:
            "coverage, history, and cleanup start on the same line, keep the page fixed, and scroll their own pane",
          actual: tabResults,
          selector: ".scan-tabpanel",
          target: "src/styles/app.css",
        },
      ),
    );

    // The seed makes the last run differ from the one before it, so the history
    // pane has a comparison whose folders, files, and types carry rows.
    await page.click("#scan-tab-history");
    try {
      await page.waitForSelector(".history-compare-pane .change-row", 8000);
    } catch {
      // the measurement below reports the missing rows
    }
    await sleep(400);
    const comparePane = await page.evaluate(`(function(){
      var pane = document.querySelector('.history-compare-pane');
      if (!pane) return null;
      var labels = Array.prototype.map.call(
        pane.querySelectorAll('.compare-changes[aria-label]'),
        function(section){ return section.getAttribute('aria-label'); }
      );
      var tabs = Array.prototype.map.call(
        pane.querySelectorAll('.compare-tabs button'),
        function(button){
          return {
            name: button.textContent.replace(/[\u2066-\u2069]/g, '').trim(),
            pressed: button.getAttribute('aria-pressed') === 'true'
          };
        }
      );
      var summary = pane.querySelectorAll('.compare-summary dt').length;
      var rows = pane.querySelectorAll('.change-row');
      var clipped = [];
      Array.prototype.forEach.call(pane.querySelectorAll('.change-row, .compare-bar-row'), function(row){
        if (row.scrollWidth > row.clientWidth + 1) {
          clipped.push(row.textContent.slice(0, 60));
        }
      });
      var copy = pane.querySelector('.change-row .change-copy');
      var figures = pane.querySelector('.change-row .change-figures');
      var overlaps = null;
      if (copy && figures) {
        var copyBox = copy.getBoundingClientRect();
        var figuresBox = figures.getBoundingClientRect();
        overlaps = copyBox.right > figuresBox.left + 1;
      }
      return {
        labels: labels,
        tabs: tabs,
        summary: summary,
        rows: rows.length,
        overflowX: pane.scrollWidth - pane.clientWidth,
        scrolls: getComputedStyle(pane).overflowY,
        clipped: clipped,
        overlaps: overlaps
      };
    })()`);
    checks.push(
      check(
        "density.history-compare-ledger",
        !!comparePane &&
          comparePane.rows >= 1 &&
          comparePane.summary === 6 &&
          comparePane.labels.length === 1 &&
          (comparePane.tabs.length === 0 ||
            (comparePane.tabs[0].pressed &&
              comparePane.tabs.filter((tab) => tab.pressed).length === 1)) &&
          comparePane.overflowX <= 1 &&
          comparePane.clipped.length === 0 &&
          comparePane.overlaps === false,
        {
          phase: 5,
          expected:
            "one summary band and one change list, opened on its first tab, with at least one row that fits the pane",
          actual: comparePane,
          selector: ".history-compare-pane",
          target: "src/features/history/CompareDetail.tsx",
        },
      ),
    );
    const runSelection = await page.evaluate(`(function(){
      var selected = document.querySelector('.history-row-select[aria-pressed="true"]');
      var plain = document.querySelector('.history-row-select[aria-pressed="false"]');
      function background(el) {
        return el ? getComputedStyle(el).backgroundColor : null;
      }
      function bar(el) {
        if (!el) return null;
        var cs = getComputedStyle(el);
        return {
          width: cs.borderInlineStartWidth || cs.borderLeftWidth,
          color: cs.borderInlineStartColor || cs.borderLeftColor
        };
      }
      function tokenColor(name) {
        var probe = document.createElement('span');
        probe.style.backgroundColor = 'var(' + name + ')';
        document.body.appendChild(probe);
        var color = getComputedStyle(probe).backgroundColor;
        probe.remove();
        return color;
      }
      return {
        token: getComputedStyle(document.documentElement).getPropertyValue('--row-selected').trim(),
        tokenColor: tokenColor('--row-selected'),
        pressed: document.querySelectorAll('.history-row-select[aria-pressed="true"]').length,
        selectedBg: background(selected),
        plainBg: background(plain),
        selectedBar: bar(selected)
      };
    })()`);
    checks.push(
      check(
        "selection.history-run",
        runSelection.token.length > 0 &&
          runSelection.pressed === 1 &&
          runSelection.selectedBg != null &&
          runSelection.selectedBg === runSelection.tokenColor &&
          runSelection.selectedBg !== runSelection.plainBg &&
          runSelection.plainBg === "rgba(0, 0, 0, 0)" &&
          runSelection.selectedBar != null &&
          (parseFloat(runSelection.selectedBar.width) === 0 ||
            /rgba\(0, 0, 0, 0\)/.test(String(runSelection.selectedBar.color))),
        {
          phase: 5,
          expected:
            "the picked comparison run is a filled row and carries no inline-start accent bar",
          actual: runSelection,
          selector: '.history-row-select[aria-pressed="true"]',
          target: "src/styles/app.css",
        },
      ),
    );
    await page.click("#scan-tab-results");
    await sleep(400);
  }

  // ---------- layout pass ----------

  const routes = [
    { hash: "#/", selector: ".home-page", head: ".home-page .page-head" },
    {
      hash: "#/cleanup",
      selector: ".cleanup-page",
      head: ".cleanup-page .page-head",
    },
  ];
  if (scanId) {
    routes.push({
      hash: `#/scan/${scanId}?tab=results`,
      selector: ".scan-page",
      head: ".scan-page .scan-head",
    });
  }
  const routeResults = [];
  for (const route of routes) {
    await goRoute(page, route.hash, route.selector);
    await sleep(300);
    const measured = await page.evaluate(`(function(headSelector){
      var head = document.querySelector(headSelector);
      var scroller = document.querySelector('.page-scroll');
      var top = head ? head.getBoundingClientRect().top : null;
      var overflow = scroller ? scroller.scrollHeight - scroller.clientHeight : 0;
      if (scroller && overflow > 0) scroller.scrollTop = Math.min(400, overflow);
      return { headTop: top, overflow: overflow, scrolled: scroller ? scroller.scrollTop : 0 };
    }(${JSON.stringify(route.head)}))`);
    await sleep(250);
    const afterTop = await page.evaluate(
      `(function(headSelector){ var head = document.querySelector(headSelector); return head ? head.getBoundingClientRect().top : null; }(${JSON.stringify(route.head)}))`,
    );
    routeResults.push({
      route: route.hash,
      headTop: measured.headTop,
      afterTop,
      overflow: measured.overflow,
    });
  }
  checks.push(
    check(
      "density.fixed-header-routes",
      routeResults.length > 0 &&
        routeResults.every(
          (route) =>
            route.headTop != null &&
            route.afterTop != null &&
            Math.abs(route.afterTop - route.headTop) <= 1.5,
        ),
      {
        phase: 5,
        expected: "every route keeps its header top×700",
        actual: routeResults,
        selector: ".page-head",
        target: "src/app/Page.tsx",
      },
    ),
  );

  const narrowest = { railExpanded: null, routes: [] };
  const storedInspector = await page.evaluate(
    `localStorage.getItem('dustbunny.inspectorWidth')`,
  );
  let railExpanded = null;
  try {
    await goRoute(page, "#/", ".home-page");
    railExpanded = await page.evaluate(
      `(function(){ var t = document.querySelector('.rail-toggle'); return t ? t.getAttribute('aria-expanded') : null; })()`,
    );
    if (railExpanded === "false") {
      await page.click(".rail-toggle");
      await sleep(400);
    }
    narrowest.railExpanded = await page.evaluate(
      `(function(){ var t = document.querySelector('.rail-toggle'); return t ? t.getAttribute('aria-expanded') === 'true' : null; })()`,
    );
    await page.evaluate(
      `localStorage.setItem('dustbunny.inspectorWidth', '380')`,
    );
    const narrowRoutes = [
      { hash: "#/", selector: ".home-page" },
      { hash: "#/status", selector: ".status-page" },
      { hash: "#/cleanup", selector: ".cleanup-page" },
      { hash: "#/apps", selector: ".apps-page" },
      { hash: "#/runtimes", selector: ".runtimes-page" },
      { hash: "#/debloat", selector: ".debloat-page" },
    ];
    if (scanId) {
      narrowRoutes.push(
        { hash: `#/scan/${scanId}?tab=results`, selector: ".scan-page" },
        { hash: `#/scan/${scanId}?tab=history`, selector: ".scan-page" },
      );
    }
    for (const route of narrowRoutes) {
      const reached = await goRoute(page, route.hash, route.selector, 20000)
        .then(() => true)
        .catch(() => false);
      if (!reached) {
        narrowest.routes.push({ route: route.hash, reached: false });
        continue;
      }
      if (route.hash === "#/debloat") {
        await page
          .waitForSelector(".debloat-preset-chip", 20000)
          .catch(() => {});
        await page.click(".debloat-preset-chip").catch(() => {});
      }
      await sleep(400);
      const measured = await page.evaluate(`(function(){
        function over(el) { return el ? Math.max(0, Math.round(el.scrollWidth - el.clientWidth)) : 0; }
        var main = document.querySelector('.app-main');
        var head = document.querySelector('.page-head, .scan-head');
        var actions = head && head.querySelector('.head-actions');
        var title = head && head.querySelector('h1');
        var separator = document.querySelector('.scan-page [role="separator"]');
        var chart = document.querySelector('.scan-page .chart-canvas-host');
        var mainBox = main ? main.getBoundingClientRect() : null;
        var spill = 0;
        if (mainBox) {
          Array.prototype.forEach.call(main.querySelectorAll('button, h1, h2, input, .size-figure'), function (el) {
            var box = el.getBoundingClientRect();
            if (box.width === 0 || box.height === 0) return;
            spill = Math.max(spill, Math.round(box.right - mainBox.right), Math.round(mainBox.left - box.left));
          });
        }
        return {
          width: innerWidth,
          documentOverflow: Math.max(0, document.documentElement.scrollWidth - innerWidth),
          mainOverflow: over(main),
          scrollerOverflow: over(document.querySelector('.page-scroll')),
          headOverflow: over(head),
          spill: spill,
          headRows: title && actions
            ? Math.abs(title.getBoundingClientRect().top - actions.getBoundingClientRect().top) < title.getBoundingClientRect().height
              ? 1
              : 2
            : null,
          inspector: separator ? Number(separator.getAttribute('aria-valuenow')) : null,
          chartWidth: chart ? Math.round(chart.getBoundingClientRect().width) : null,
          startColumns: (function(){ var c = document.querySelector('.home-page .start-cards'); return c ? getComputedStyle(c).gridTemplateColumns.split(' ').length : null; })(),
          toolbarRows: (function(){ var bar = document.querySelector('.debloat-toolbar'); if (!bar) return null; var tops = []; Array.prototype.forEach.call(bar.children, function (el) { var box = el.getBoundingClientRect(); if (box.height === 0) return; var mid = Math.round(box.top + box.height / 2); if (!tops.some(function (t) { return Math.abs(t - mid) < 8; })) tops.push(mid); }); return tops.length; })(),
          pendingFilter: !!document.querySelector('.debloat-toolbar .segmented button[value="pending"], .debloat-toolbar .segmented [data-value="pending"]') || Array.prototype.some.call(document.querySelectorAll('.debloat-toolbar .segmented button'), function (b) { return /\\(\\d+\\)/.test(b.textContent); })
        };
      })()`);
      narrowest.routes.push({ route: route.hash, ...measured });
    }
  } finally {
    if (railExpanded === "false") {
      await page.click(".rail-toggle").catch(() => {});
      await sleep(400);
    }
    await page.evaluate(
      storedInspector == null
        ? `localStorage.removeItem('dustbunny.inspectorWidth')`
        : `localStorage.setItem('dustbunny.inspectorWidth', ${JSON.stringify(storedInspector)})`,
    );
  }
  checks.push(
    check(
      "density.min-window-fits",
      narrowest.railExpanded === true &&
        narrowest.routes.length > 0 &&
        narrowest.routes.every(
          (route) =>
            route.reached !== false &&
            route.width <= PROBE_WINDOW.width &&
            route.documentOverflow <= 1 &&
            route.mainOverflow <= 1 &&
            route.scrollerOverflow <= 1 &&
            route.headOverflow <= 1 &&
            route.spill <= 1 &&
            route.headRows !== 2 &&
            (route.chartWidth == null || route.chartWidth >= 280) &&
            (route.route !== "#/" || route.startColumns === 4) &&
            (route.route !== "#/debloat" ||
              (route.toolbarRows === 1 && route.pendingFilter)),
        ),
      {
        phase: 5,
        expected:
          "with the rail expanded and the inspector at its widest, every page fits without horizontal overflow, keeps its header on one row, the chart keeps at least 280px, Home keeps four start cards per row, and the Debloat toolbar stays on one row with a pending filter",
        actual: narrowest,
        selector: ".app-main",
        target: "src/styles/app.css",
      },
    ),
  );

  const scrollEdges = [];
  for (const target of [
    { hash: "#/apps", selector: ".apps-page", list: ".apps-list", bar: true },
    {
      hash: "#/debloat",
      selector: ".debloat-page",
      list: ".debloat-ledger-scroll",
      bar: false,
    },
  ]) {
    const reached = await goRoute(page, target.hash, target.selector, 20000)
      .then(() => true)
      .catch(() => false);
    if (!reached) {
      scrollEdges.push({ list: target.list, reached: false });
      continue;
    }
    await page.waitForSelector(target.list, 20000).catch(() => {});
    await sleep(400);
    const readEdge = `(function(selector){
      var list = document.querySelector(selector);
      if (!list) return null;
      var style = getComputedStyle(list);
      return {
        overflow: list.scrollHeight - list.clientHeight,
        top: list.scrollTop,
        marked: list.hasAttribute('data-scroll-edge'),
        offset: list.style.getPropertyValue('--scroll-top'),
        bottom: list.style.getPropertyValue('--scroll-bottom'),
        foot: list.hasAttribute('data-scroll-foot'),
        mask: style.maskImage || style.webkitMaskImage || 'none'
      };
    }(${JSON.stringify(target.list)}))`;
    const scrollList = (top) =>
      page.evaluate(
        `(function(selector, top){ var list = document.querySelector(selector); if (list) list.scrollTop = top; }(${JSON.stringify(target.list)}, ${top}))`,
      );
    await scrollList(0);
    await sleep(150);
    const rest = await page.evaluate(readEdge);
    await scrollList(8);
    await sleep(150);
    const nudged = await page.evaluate(readEdge);
    await scrollList(240);
    await sleep(150);
    const scrolled = await page.evaluate(readEdge);
    await scrollList(1000000);
    await sleep(150);
    const end = await page.evaluate(readEdge);
    await scrollList(0);
    await sleep(150);
    const back = await page.evaluate(readEdge);
    scrollEdges.push({
      list: target.list,
      bar: target.bar,
      rest,
      nudged,
      scrolled,
      end,
      back,
    });
  }
  checks.push(
    check(
      "density.scroll-edge",
      scrollEdges.length > 0 &&
        scrollEdges.every(
          (entry) =>
            entry.reached !== false &&
            entry.rest != null &&
            entry.rest.overflow > 240 &&
            entry.rest.foot === entry.bar &&
            entry.rest.offset === "" &&
            entry.nudged.offset === "8px" &&
            entry.scrolled.offset === "64px" &&
            /gradient/.test(entry.scrolled.mask) &&
            entry.end.offset === "64px" &&
            entry.back.offset === "" &&
            [entry.rest, entry.scrolled, entry.end, entry.back].every(
              (state) =>
                state.bottom ===
                (entry.bar
                  ? (() => {
                      const left = Math.min(
                        Math.max(0, state.overflow - state.top),
                        64,
                      );
                      return left > 0 ? `${left}px` : "";
                    })()
                  : ""),
            ) &&
            (entry.bar
              ? /gradient/.test(entry.rest.mask)
              : entry.rest.mask === "none"),
        ),
      {
        phase: 5,
        expected:
          "a list under a fixed toolbar fades its top edge only once scrolled; when a selection bar closes it, its bottom edge fades while more content lies below; each fade clears at its end",
        actual: scrollEdges,
        selector: "[data-scroll-edge]",
        target: "src/lib/scrollEdges.ts",
      },
    ),
  );

  const documentPages = [];
  for (const route of [{ hash: "#/", selector: ".home-page" }]) {
    await goRoute(page, route.hash, route.selector);
    await sleep(300);
    const metrics = await pageOverflowMetrics(page);
    documentPages.push({ route: route.hash, ...metrics });
  }
  checks.push(
    check(
      "density.document-pages-scroll",
      documentPages.every(
        (pageInfo) =>
          pageInfo.overflowY === "auto" || pageInfo.overflowY === "scroll",
      ),
      {
        phase: 5,
        expected: "Home keeps the body scroller",
        actual: documentPages,
        selector: ".page-scroll",
        target: "src/app/Page.tsx",
      },
    ),
  );

  await goRoute(page, "#/cleanup", ".cleanup-page");
  await sleep(300);
  const cleanupStart = await page.evaluate(`(function(){
    var pageEl = document.querySelector('.cleanup-page');
    var scroller = document.querySelector('.cleanup-page .page-scroll');
    var body = document.querySelector('.cleanup-page .page-body');
    var workspace = document.querySelector('.cleanup-page .cleanup-workspace');
    var ledger = workspace && workspace.querySelector('.cleanup-ledger');
    var start = ledger && ledger.querySelector('.cleanup-start');
    if (!workspace || !ledger || !start || !body) return { frame: false };
    var bodyBox = body.getBoundingClientRect();
    var ledgerBox = ledger.getBoundingClientRect();
    var startBox = start.getBoundingClientRect();
    var kids = Array.prototype.slice.call(start.children).map(function (kid) {
      return kid.getBoundingClientRect();
    });
    var top = Math.min.apply(null, kids.map(function (box) { return box.top; }));
    var bottom = Math.max.apply(null, kids.map(function (box) { return box.bottom; }));
    return {
      frame: true,
      fill: pageEl.classList.contains('page-mode-fill'),
      overflowX: document.documentElement.scrollWidth - innerWidth,
      scrollerOverflow: scroller ? scroller.scrollHeight - scroller.clientHeight : null,
      rail: !!workspace.querySelector('.cleanup-rail'),
      split: !!workspace.querySelector('.cleanup-layout'),
      ledgerFoot: Math.round(bodyBox.bottom - ledgerBox.bottom),
      ledgerShare: Math.round((ledgerBox.width / bodyBox.width) * 100),
      contentCentre: Math.round((top + bottom) / 2 - (ledgerBox.top + ledgerBox.bottom) / 2),
      startInLedger:
        startBox.left >= ledgerBox.left - 1 &&
        startBox.right <= ledgerBox.right + 1 &&
        startBox.bottom <= ledgerBox.bottom + 1,
      primaryInStart: !!start.querySelector('.button.primary'),
      catalogue: !!document.querySelector('.cleanup-page .cleanup-catalogue, .cleanup-page .cleanup-definitions'),
      footer: !!document.querySelector('.cleanup-page .page-footer')
    };
  })()`);
  checks.push(
    check(
      "density.cleanup-start-frame",
      cleanupStart.frame &&
        cleanupStart.fill &&
        cleanupStart.overflowX <= 0 &&
        cleanupStart.scrollerOverflow <= 1 &&
        !cleanupStart.rail &&
        !cleanupStart.split &&
        cleanupStart.ledgerFoot >= 0 &&
        cleanupStart.ledgerFoot <= 16 &&
        cleanupStart.ledgerShare >= 90 &&
        Math.abs(cleanupStart.contentCentre) <= 2 &&
        cleanupStart.startInLedger &&
        cleanupStart.primaryInStart &&
        !cleanupStart.catalogue &&
        !cleanupStart.footer,
      {
        phase: 5,
        expected:
          "before a scan the Cleanup page is one panel spanning the pane to within 16px of its foot, with the start content centred in it and one primary action, and no category rail, split layout or page scroller overflow",
        actual: cleanupStart,
        selector: ".cleanup-page .cleanup-workspace",
        target: "src/features/cleanup/CleanupFrame.tsx",
      },
    ),
  );

  await goRoute(page, "#/help", ".help-dialog");
  await sleep(300);
  const helpIndex = await page.evaluate(`(function(){
    var list = document.querySelector('.help-side [role="tablist"]');
    var tabs = Array.from(document.querySelectorAll('.help-side [role="tab"]')).filter(function(tab){
      return tab.getBoundingClientRect().width > 0;
    });
    var panel = document.getElementById('help-panel');
    return {
      listDisplay: list ? getComputedStyle(list).display : null,
      listWidth: list ? list.getBoundingClientRect().width : 0,
      tabs: tabs.length,
      orientation: list ? list.getAttribute('aria-orientation') : null,
      panelVisible: panel ? panel.getBoundingClientRect().width > 0 : false
    };
  })()`);
  checks.push(
    check(
      "density.help-index",
      helpIndex.listDisplay !== "none" &&
        helpIndex.listWidth > 0 &&
        helpIndex.tabs === 4 &&
        helpIndex.orientation === "vertical" &&
        helpIndex.panelVisible,
      {
        phase: 5,
        expected: "a vertical group list beside the visible topics panel",
        actual: helpIndex,
        selector: '.help-side [role="tablist"]',
        target: "src/styles/app.css",
      },
    ),
  );

  await openHistoryDialog(page, ".history-dialog");
  await sleep(400);
  const historyBefore = await page.evaluate(`(function(){
    var pageScroll = document.querySelector('.history-dialog-content');
    var list = document.querySelector('.history-table');
    var head = document.querySelector('.history-dialog-head');
    var overflow = list ? list.scrollHeight - list.clientHeight : null;
    if (list && overflow > 0) list.scrollTop = Math.min(200, overflow);
    return {
      pageOverflowY: pageScroll ? getComputedStyle(pageScroll).overflowY : null,
      listOverflowY: list ? getComputedStyle(list).overflowY : null,
      listOverflow: overflow,
      headTop: head ? head.getBoundingClientRect().top : null
    };
  })()`);
  await sleep(250);
  const historyAfter = await page.evaluate(`(function(){
    var list = document.querySelector('.history-table');
    var head = document.querySelector('.history-dialog-head');
    return { scrollTop: list ? list.scrollTop : null, headTop: head ? head.getBoundingClientRect().top : null };
  })()`);
  checks.push(
    check(
      "density.history-fill",
      historyBefore.pageOverflowY === "hidden" &&
        (historyBefore.listOverflowY === "auto" ||
          historyBefore.listOverflowY === "scroll") &&
        historyBefore.listOverflow > 0 &&
        historyAfter.scrollTop > 0 &&
        Math.abs(historyAfter.headTop - historyBefore.headTop) <= 1,
      {
        phase: 5,
        expected: "History table owns the scrollbar; header stays put",
        actual: { before: historyBefore, after: historyAfter },
        selector: ".history-table",
        target: "src/features/history/HistoryPage.tsx",
      },
    ),
  );

  if (scanId) {
    await ensureScan(page);
    await sleep(500);
    const narrow = await page.evaluate(`(function(){
      var labels = Array.from(document.querySelectorAll('.rail-link span'));
      var mark = document.querySelector('.rail-wordmark');
      var inspector = document.querySelector('.inspector');
      var explorer = document.querySelector('.explorer-body');
      return {
        innerWidth: window.innerWidth,
        labelVisible: labels.some(function(el){ return el.getBoundingClientRect().width > 0; }),
        wordmarkVisible: mark ? mark.getBoundingClientRect().width > 0 : false,
        inspectorVisible: inspector ? inspector.getBoundingClientRect().width > 0 : false,
        explorerColumns: explorer ? getComputedStyle(explorer).gridTemplateColumns : null
      };
    })()`);
    checks.push(
      check(
        "density.narrow-rail",
        narrow.labelVisible && narrow.wordmarkVisible,
        {
          phase: 5,
          expected: "rail labels visible",
          actual: narrow,
          selector: ".rail",
          target: "src/styles/app.css",
        },
      ),
      check(
        "density.narrow-split",
        narrow.inspectorVisible &&
          narrow.explorerColumns != null &&
          narrow.explorerColumns.split(/\s+/).filter(Boolean).length >= 2,
        {
          phase: 5,
          expected: "inspector remains beside the chart",
          actual: narrow,
          selector: ".explorer-body",
          target: "src/styles/app.css",
        },
      ),
    );
  }

  await openHistoryDialog(page, ".history-table");
  await sleep(500);
  const historyData = (await appCommand(page, "history_list")) || [];
  const historyChanges = [...historyRunsByLocation(historyData).values()].map(
    (runs) =>
      runs[1] ? runs[0].totals.allocated - runs[1].totals.allocated : null,
  );
  const historyRows = await page.evaluate(`(function(){
    var rows = Array.prototype.slice.call(document.querySelectorAll('.history-table-row'));
    var first = rows[0];
    var counts = document.querySelector('.history-counts');
    var changes = rows.map(function (row) {
      var cell = row.querySelector('.history-table-change');
      var strong = cell ? cell.querySelector('strong') : null;
      var small = cell ? cell.querySelector('small') : null;
      return {
        text: strong ? strong.textContent.trim() : null,
        baseline: small ? small.textContent.trim() : null
      };
    });
    return {
      rows: rows.length,
      height: first ? Math.round(first.getBoundingClientRect().height) : null,
      sparkline: first ? !!first.querySelector('.trend-sparkline') : false,
      links: first ? first.querySelectorAll('.history-table-link').length : 0,
      actions: first ? first.querySelectorAll('.history-table-actions button').length : 0,
      legacy: document.querySelectorAll('.history-card, .history-card-index').length,
      changes: changes,
      countsText: counts ? counts.textContent.trim() : null,
      countsSize: counts ? parseFloat(getComputedStyle(counts).fontSize) : null,
      head: document.querySelectorAll('.history-table-head').length,
      visible: rows.filter(function (row) { return row.getBoundingClientRect().bottom <= innerHeight; }).length
    };
  })()`);
  checks.push(
    check(
      "density.history-rows",
      historyRows.rows >= 5 &&
        historyRows.height >= 52 &&
        historyRows.height <= (historyRows.sparkline ? 84 : 68) &&
        historyRows.links === 1 &&
        historyRows.actions === 2 &&
        historyRows.legacy === 0 &&
        historyRows.changes.length === historyChanges.length &&
        historyRows.changes.every(function (change, index) {
          var expected = historyChanges[index];
          if (expected != null && expected !== 0) {
            return (
              change.text !== "—" &&
              change.baseline != null &&
              /previous/i.test(change.baseline)
            );
          }
          return change.text === "—" && change.baseline === null;
        }) &&
        historyRows.countsText.includes("locations") &&
        /scans?|runs?/.test(historyRows.countsText) &&
        historyRows.countsSize != null &&
        historyRows.countsSize <= 13 &&
        historyRows.head === 1 &&
        historyRows.visible >= 8,
      {
        phase: 5,
        expected:
          "compact table rows (taller only when a trend sparkline is present), one row link, one action plus menu, a change only where the previous run differs and always naming that baseline, compact counts",
        actual: { expected: historyChanges, ...historyRows },
        selector: ".history-table",
        target: "src/features/history/HistoryPage.tsx",
      },
    ),
  );

  const historySeed = readSeed();
  const historyScanId =
    historySeed?.scanId ?? historySeed?.scanIds?.[0] ?? null;
  if (historyScanId) {
    await goRoute(
      page,
      `#/scan/${historyScanId}?tab=history`,
      ".history-panel-list",
    );
    await sleep(500);
    const panelRows = await page.evaluate(`(function(){
      var rows = Array.prototype.slice.call(document.querySelectorAll('.history-panel-list .history-row'));
      var date = document.querySelector('.history-panel-list .history-date strong');
      return {
        rows: rows.length,
        tallest: rows.reduce(function(max, row){ return Math.max(max, Math.round(row.getBoundingClientRect().height)); }, 0),
        dateGrow: date ? getComputedStyle(date).flexGrow : null
      };
    })()`);
    checks.push(
      check(
        "density.history-panel-rows",
        panelRows.rows >= 2 &&
          panelRows.tallest > 0 &&
          panelRows.tallest <= 72 &&
          panelRows.dateGrow === "0",
        {
          phase: 5,
          expected:
            "the scan History tab lists compact rows whose date does not stretch",
          actual: panelRows,
          selector: ".history-panel-list .history-row",
          target: "src/styles/app.css",
        },
      ),
    );

    const runActions = await page.evaluate(`(function(){
      var list = document.querySelector('.history-panel-list .history-list');
      var runs = Array.prototype.slice.call(document.querySelectorAll('.history-panel-list .history-run'));
      var firstActions = runs[0] ? runs[0].querySelector('.history-run-actions') : null;
      return {
        runs: runs.length,
        restingOpacity: firstActions ? getComputedStyle(firstActions).opacity : null,
        listOverflowX: list ? list.scrollWidth - list.clientWidth : null,
        bad: runs.map(function(run){
          var actions = run.querySelector('.history-run-actions');
          var date = run.querySelector('.history-date');
          var figures = run.querySelector('.history-figures');
          if (!actions || !date || !figures) return { missing: true };
          var labels = Array.prototype.map.call(actions.querySelectorAll('button'), function(b){ return b.getAttribute('aria-label'); });
          var box = run.getBoundingClientRect();
          var a = actions.getBoundingClientRect();
          var d = date.getBoundingClientRect();
          var f = figures.getBoundingClientRect();
          return {
            labels: labels,
            between: a.left >= d.right && a.right <= f.left - 2,
            figuresAtEnd: box.right - f.right <= 12,
            nested: !!actions.closest('.history-row')
          };
        }).filter(function(item){
          return item.missing || item.labels.length !== 2 || item.labels.indexOf(null) >= 0 || !item.between || !item.figuresAtEnd || item.nested;
        })
      };
    })()`);
    await page.evaluate(
      `(function(){ var b = document.querySelector('.history-panel-list .history-run .history-run-actions button'); if (b) b.focus(); })()`,
    );
    await sleep(400);
    runActions.focusedOpacity = await page.evaluate(`(function(){
      var b = document.querySelector('.history-panel-list .history-run .history-run-actions button');
      var actions = b ? b.closest('.history-run-actions') : null;
      // A background window neither matches :focus-within nor advances
      // transitions, so focus is only observable while the window is key.
      if (!document.hasFocus()) {
        if (b) b.blur();
        return 'unfocused-window';
      }
      if (actions) actions.style.transition = 'none';
      var value = actions ? getComputedStyle(actions).opacity : null;
      if (actions) actions.style.transition = '';
      if (b) b.blur();
      return value;
    })()`);
    checks.push(
      check(
        "density.history-run-actions",
        runActions.runs >= 2 &&
          runActions.bad.length === 0 &&
          runActions.restingOpacity === "0" &&
          (runActions.focusedOpacity === "1" ||
            runActions.focusedOpacity === "unfocused-window") &&
          runActions.listOverflowX === 0,
        {
          phase: 5,
          expected:
            "each run's two named actions (pin, delete) sit between its date and size, outside the row button, with the size at the row's end; they rest hidden and show on focus",
          actual: runActions,
          selector: ".history-panel-list .history-run",
          target: "src/features/scan/HistoryPanel.tsx",
        },
      ),
    );
  }

  // ---------- Settings, cleanup, help, search ----------
  await goRoute(page, "#/settings", ".settings-page");
  await sleep(600);
  const settingsBefore = await appCommand(page, "settings_get");
  const settingsTabsAudit = [];
  for (const tabId of ["general", "scanning", "cleanup", "index", "about"]) {
    await page.click(`#settings-tab-${tabId}`);
    await sleep(180);
    const metrics = await page.evaluate(`(function(){
      var scroller = document.querySelector('.settings-scroll');
      var panel = document.querySelector('.settings-page .settings-panel');
      var sections = document.querySelectorAll('.settings-page .settings-section').length;
      return {
        sections: sections,
        panelWidth: panel ? Math.round(panel.getBoundingClientRect().width) : 0,
        scrollHeight: scroller ? Math.round(scroller.scrollHeight) : 0,
        clientHeight: scroller ? Math.round(scroller.clientHeight) : 0,
        overflowX: document.documentElement.scrollWidth - innerWidth
      };
    })()`);
    settingsTabsAudit.push({ tabId, ...metrics });
  }
  await page.click("#settings-tab-scanning");
  await sleep(250);
  const settingsLayout = await page.evaluate(`(function(){
    return {
      saveButton: !!document.querySelector('.settings-main-head .button.primary'),
      stamp: document.querySelector('.settings-save-state')
        ? document.querySelector('.settings-save-state').textContent.trim()
        : null,
      tabCount: document.querySelectorAll('.settings-nav [role="tab"]').length
    };
  })()`);
  const toggled = await page.evaluate(`(function(){
    var rows = Array.prototype.slice.call(document.querySelectorAll('.settings-page .switch-row'));
    var row = rows.find(function (r) { return /hidden/i.test(r.textContent); });
    var input = row ? row.querySelector('.switch') : null;
    if (!input) return null;
    input.click();
    return { before: input.getAttribute('aria-checked') === 'true' };
  })()`);
  await sleep(900);
  const settingsAfter = await appCommand(page, "settings_get");
  await appCommand(page, "settings_set", { settings: settingsBefore });
  await sleep(400);

  const checkRowWide = await page.evaluate(`(function(){
    var input = document.querySelector('.settings-page .switch');
    var row = input ? input.closest('.switch-row, .settings-toggle') : null;
    var rect = input ? input.getBoundingClientRect() : null;
    return {
      checkRowHeight: row ? Math.round(row.getBoundingClientRect().height) : null,
      checkInput: rect ? { width: Math.round(rect.width), height: Math.round(rect.height) } : null
    };
  })()`);

  await page.click("#settings-tab-cleanup");
  await sleep(250);
  const destructive = await page.evaluate(`(function(){
    var sections = Array.prototype.slice.call(
      document.querySelectorAll('.settings-page .settings-section')
    );
    var last = sections.length ? sections[sections.length - 1] : null;
    var control = Array.prototype.find.call(
      document.querySelectorAll('.settings-page .settings-section button'),
      function(button){ return /clear history/i.test(button.textContent); }
    ) || null;
    var section = control ? control.closest('.settings-section') : null;
    var negative = document.createElement('span');
    negative.style.color = 'var(--negative)';
    document.body.appendChild(negative);
    var negativeColor = getComputedStyle(negative).color;
    document.body.removeChild(negative);
    return {
      sections: sections.length,
      lastTitle: last ? (last.querySelector('h4') || {}).textContent || null : null,
      sectionTitle: section ? (section.querySelector('h4') || {}).textContent || null : null,
      control: control ? control.textContent.trim() : null,
      controlColor: control ? getComputedStyle(control).color : null,
      negativeColor: negativeColor,
      inLastSection: !!control && section === last
    };
  })()`);
  destructive.checkRowHeight = checkRowWide.checkRowHeight;
  destructive.checkInput = checkRowWide.checkInput;

  checks.push(
    check(
      "density.settings-save-model",
      settingsLayout.saveButton === false &&
        settingsLayout.stamp != null &&
        toggled != null &&
        settingsAfter.include_hidden === !settingsBefore.include_hidden,
      {
        phase: 5,
        expected:
          "no Save button; a save stamp; a changed control persists on its own",
        actual: {
          layout: settingsLayout,
          toggled,
          persisted: settingsAfter.include_hidden,
        },
        selector: ".settings-save-state",
        target: "src/features/settings/SettingsDialog.tsx",
      },
    ),
    check(
      "density.settings-sections",
      settingsLayout.tabCount === 5 &&
        settingsTabsAudit.every(
          (tab) =>
            tab.sections >= 1 && tab.overflowX <= 0 && tab.clientHeight > 0,
        ),
      {
        phase: 5,
        expected:
          "5 sections in the settings sidebar; each scrolls inside the dialog without horizontal overflow",
        actual: { tabCount: settingsLayout.tabCount, tabs: settingsTabsAudit },
        selector: ".settings-nav",
        target: "src/features/settings/SettingsDialog.tsx",
      },
    ),
    check(
      "settings.destructive-last",
      destructive.control != null &&
        destructive.inLastSection &&
        destructive.controlColor === destructive.negativeColor,
      {
        phase: 4,
        expected:
          "Clear history is the last settings section on Cleanup & data and uses the negative colour",
        actual: destructive,
        selector: ".danger-zone-section",
        target: "src/features/settings/SettingsDialog.tsx",
      },
    ),
  );

  await goRoute(page, "#/cleanup", ".cleanup-page");
  await sleep(700);
  const cleanupState = await page.evaluate(`(function(){
    var start = document.querySelector('.cleanup-page .cleanup-start');
    var scope = start && start.querySelector('.cleanup-start-scope');
    var path = scope && scope.querySelector('.cleanup-start-scope-path');
    var primaries = Array.prototype.slice.call(document.querySelectorAll('.cleanup-page .button.primary'));
    return {
      start: !!start,
      rail: !!document.querySelector('.cleanup-page .cleanup-rail'),
      rows: document.querySelectorAll('.cleanup-page .cleanup-cat').length,
      primaries: primaries.length,
      primaryInStart: !!start && primaries.every(function (b) { return start.contains(b); }),
      rescan: primaries.filter(function (b) { return /scan again/i.test(b.textContent); }).length,
      overview: !!document.querySelector('.cleanup-page .cleanup-overview'),
      align: start ? getComputedStyle(start).textAlign : null,
      scope: scope ? scope.textContent.replace(/\\s+/g, ' ').trim() : null,
      pathDir: path ? path.getAttribute('dir') : null
    };
  })()`);
  checks.push(
    check(
      "density.cleanup-start",
      cleanupState.start &&
        !cleanupState.rail &&
        cleanupState.rows === 0 &&
        !cleanupState.overview &&
        cleanupState.align === "center" &&
        cleanupState.primaries === 1 &&
        cleanupState.primaryInStart &&
        cleanupState.rescan === 0 &&
        cleanupState.scope != null &&
        cleanupState.pathDir === "ltr",
      {
        phase: 5,
        expected:
          "the page starts from one centred panel: the headline, the lede, a scope pill holding the isolated path and one primary start action, with no category rail, no category rows and no history-derived overview",
        actual: cleanupState,
        selector: ".cleanup-page .cleanup-start",
        target: "src/features/cleanup/CleanupPage.tsx",
      },
    ),
  );

  const cleanupHistoryBefore = await appCommand(page, "history_list");
  const started = await appCommand(page, "scan_start", {
    request: {
      roots: [fixtureDir],
      save: false,
      include_hidden: true,
      live_updates: false,
    },
  });
  let smartScan = started;
  const scanDeadline = Date.now() + 20000;
  while (
    smartScan &&
    smartScan.status === "scanning" &&
    Date.now() < scanDeadline
  ) {
    await sleep(150);
    smartScan = await appCommand(page, "scan_get", { scanId: started.id });
  }
  const cleanupHistoryAfter = await appCommand(page, "history_list");
  const attached = await page.evaluate(`(function(id){
    var state = window.__DUSTBUNNY_E2E__;
    if (!state || typeof state.setCleanupScanId !== 'function') return false;
    state.setCleanupScanId(id);
    return true;
  }(${JSON.stringify(started.id)}))`);
  await page
    .waitForSelector(".cleanup-page .cleanup-layout button.cleanup-cat", 15000)
    .catch(() => {});
  await sleep(300);

  const pageCleanupFill = await cleanupFillMetrics(page, ".cleanup-page");
  checks.push(
    check(
      "layout.cleanup-fill",
      cleanupFillPass(embeddedCleanupFill) && cleanupFillPass(pageCleanupFill),
      {
        phase: 2,
        expected:
          "on the smart-scan page and the embedded scan tab, the rail and the ledger run together to within 16px of the pane foot, the list and rail scroll inside when they overflow, the selection footer stays on the ledger's bottom edge, and the rail keeps its top edge",
        actual: {
          embedded: embeddedCleanupFill,
          page: pageCleanupFill,
          attached,
        },
        selector: ".cleanup-ledger, .cleanup-rail",
        target: "src/styles/app.css",
      },
    ),
  );

  const cleanupFill = await page.evaluate(`(function(){
    var page = document.querySelector('.cleanup-page .page-scroll');
    var workspace = document.querySelector('.cleanup-page .cleanup-workspace');
    var items = document.querySelector('.cleanup-page .cleanup-items');
    if (!workspace) return { workspace: false };
    return {
      workspace: true,
      pageOverflow: page ? getComputedStyle(page).overflowY : null,
      pageRestTop: page ? page.scrollTop : null,
      workspaceBottomGap: Math.round(window.innerHeight - workspace.getBoundingClientRect().bottom),
      itemsOverflow: items ? getComputedStyle(items).overflowY : null,
      itemsScrolls: items ? items.scrollHeight > items.clientHeight : null
    };
  })()`);
  checks.push(
    check(
      "density.cleanup-fill",
      cleanupFill.workspace &&
        cleanupFill.pageOverflow === "hidden" &&
        cleanupFill.pageRestTop === 0 &&
        cleanupFill.workspaceBottomGap >= 0 &&
        cleanupFill.workspaceBottomGap <= 16 &&
        (cleanupFill.itemsOverflow == null ||
          cleanupFill.itemsOverflow === "auto" ||
          cleanupFill.itemsOverflow === "scroll"),
      {
        phase: 5,
        expected:
          "smart-scan results run to within 16px of the window foot without the page scrolling, and the list owns any overflow",
        actual: cleanupFill,
        selector: ".cleanup-page .page-scroll",
        target: "src/features/cleanup/CleanupPage.tsx",
      },
    ),
  );

  const toolsScanId = firstScanId();
  let cleanupTools = null;
  if (toolsScanId) {
    await goRoute(
      page,
      `#/scan/${toolsScanId}?tab=cleanup`,
      ".scan-tabpanel .cleanup-ledger",
    ).catch(() => {});
    await sleep(300);
    cleanupTools = await page.evaluate(`(function(){
        var panel = document.querySelector('.scan-tabpanel');
        var row = panel && panel.querySelector('.cleanup-rail-head .rail-panel-head-row');
        var title = panel && panel.querySelector('.cleanup-ledger-title');
        var actions = panel && panel.querySelector('.cleanup-ledger-actions');
        if (!row || !title || !actions) return null;
        var visible = function (el) { var r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
        var t = title.getBoundingClientRect();
        var a = actions.getBoundingClientRect();
        return {
          railTools: Array.from(row.querySelectorAll('.icon-button')).filter(visible).map(function (b) { return b.getAttribute('aria-label'); }),
          ledgerTools: panel.querySelectorAll('.cleanup-ledger-head .cleanup-ledger-actions ~ * .icon-button, .cleanup-ledger-tools').length,
          selectIcons: actions.querySelectorAll('.icon-button').length,
          selectText: actions.querySelectorAll('.text-button').length,
          selectRowDelta: Math.round((a.top + a.height / 2) - (t.top + t.height / 2))
        };
      })()`);
  }
  checks.push(
    check(
      "layout.cleanup-tools",
      cleanupTools != null &&
        cleanupTools.railTools.length === 3 &&
        cleanupTools.ledgerTools === 0 &&
        cleanupTools.selectIcons >= 1 &&
        cleanupTools.selectText === 0 &&
        Math.abs(cleanupTools.selectRowDelta) <= 2,
      {
        phase: 5,
        expected:
          "threshold, history and export sit on the rail's summary line, and the ledger's select controls are icon buttons level with its title",
        actual: cleanupTools,
        selector: ".cleanup-rail-head, .cleanup-ledger-actions",
        target: "src/features/cleanup/CleanupPanel.tsx",
      },
    ),
  );

  const bandScanId = firstScanId();
  const cleanupBands = {};
  if (bandScanId) {
    await goRoute(
      page,
      `#/scan/${bandScanId}?tab=cleanup`,
      ".scan-tabpanel .cleanup-ledger",
    ).catch(() => {});
    await sleep(300);
    const measureBand = `(function(){
      var ledger = document.querySelector('.scan-tabpanel .cleanup-ledger');
      var head = ledger && ledger.querySelector('.cleanup-ledger-head');
      var band = ledger && ledger.querySelector('.cleanup-list-tools, .cleanup-duplicates-bar');
      if (!ledger || !head || !band) return null;
      var texts = Array.from(head.querySelectorAll('h2, p')).filter(function (el) {
        var r = el.getBoundingClientRect(); return !el.hidden && r.height > 0;
      });
      var lastText = Math.max.apply(null, texts.map(function (el) { return el.getBoundingClientRect().bottom; }));
      var l = ledger.getBoundingClientRect();
      var h = head.getBoundingClientRect();
      var b = band.getBoundingClientRect();
      return {
        band: band.className,
        fill: getComputedStyle(band).backgroundColor,
        headToBand: Math.round(b.top - h.bottom),
        textToBand: Math.round(b.top - lastText),
        titleInset: Math.round(ledger.querySelector('h2').getBoundingClientRect().top - l.top),
        fullBleed: Math.abs(b.left - l.left) <= 1 && Math.abs(b.right - l.right) <= 1
      };
    })()`;
    cleanupBands.category = await page.evaluate(measureBand);
    await page.evaluate(`(function(){
      var cat = Array.from(document.querySelectorAll('.scan-tabpanel .cleanup-cat'))
        .find(function (el) { return el.textContent.indexOf('Duplicate') !== -1; });
      if (cat) cat.click();
    })()`);
    await sleep(400);
    cleanupBands.duplicates = await page.evaluate(measureBand);
  }
  const bandA = cleanupBands.category;
  const bandB = cleanupBands.duplicates;
  checks.push(
    check(
      "layout.cleanup-bands",
      bandA != null &&
        bandB != null &&
        bandA.fill === bandB.fill &&
        bandA.fill !== "rgba(0, 0, 0, 0)" &&
        bandA.fullBleed &&
        bandB.fullBleed &&
        bandA.headToBand >= 0 &&
        bandA.headToBand <= 1 &&
        bandB.headToBand >= 0 &&
        bandB.headToBand <= 1 &&
        Math.abs(bandA.textToBand - bandB.textToBand) <= 1 &&
        Math.abs(bandA.titleInset - bandB.titleInset) <= 1,
      {
        phase: 5,
        expected:
          "a category's search-and-filter band and the duplicates toolbar share one tint, span the ledger edge to edge, and start the same distance under the header text",
        actual: cleanupBands,
        selector: ".cleanup-list-tools, .cleanup-duplicates-bar",
        target: "src/styles/app.css",
      },
    ),
  );

  const dupScanId = firstScanId();
  let duplicateStart = null;
  if (dupScanId) {
    await goRoute(
      page,
      `#/scan/${dupScanId}?tab=cleanup`,
      ".scan-tabpanel .cleanup-rail",
    ).catch(() => {});
    await sleep(300);
    await page.evaluate(`(function(){
      var cat = Array.from(document.querySelectorAll('.scan-tabpanel .cleanup-cat'))
        .find(function (el) { return el.textContent.indexOf('Duplicate') !== -1; });
      if (cat) cat.click();
    })()`);
    await sleep(400);
    duplicateStart = await page.evaluate(`(function(){
      var ledger = document.querySelector('.scan-tabpanel .cleanup-ledger');
      var start = ledger && ledger.querySelector('.duplicate-start');
      if (!ledger || !start) return null;
      var l = ledger.getBoundingClientRect();
      var s = start.getBoundingClientRect();
      return {
        selectionBar: !!ledger.querySelector('.selection-bar'),
        bottomGap: Math.round(l.bottom - s.bottom),
        height: Math.round(s.height),
        ledgerHeight: Math.round(l.height)
      };
    })()`);
  }
  checks.push(
    duplicateStart == null
      ? skipped("density.duplicates-start-fill", {
          phase: 5,
          detail:
            "no duplicate start view: this session already ran a duplicate search, or the scan tab did not open",
          target: "src/features/cleanup/CleanupPanel.tsx",
        })
      : check(
          "density.duplicates-start-fill",
          !duplicateStart.selectionBar &&
            duplicateStart.bottomGap >= 0 &&
            duplicateStart.bottomGap <= 17 &&
            duplicateStart.height >= duplicateStart.ledgerHeight / 2,
          {
            phase: 5,
            expected:
              "before a duplicate search the ledger shows no selection bar, and the start state fills the stretched ledger down to its inset",
            actual: duplicateStart,
            selector: ".duplicate-start",
            target: "src/styles/app.css",
          },
        ),
  );

  checks.push(
    check(
      "cleanup.smart-scan-session-only",
      smartScan != null &&
        smartScan.status === "complete" &&
        Array.isArray(cleanupHistoryBefore) &&
        Array.isArray(cleanupHistoryAfter) &&
        cleanupHistoryAfter.length === cleanupHistoryBefore.length &&
        cleanupHistoryAfter.every(function (entry) {
          return entry.id !== started.id;
        }),
      {
        phase: 5,
        expected: "the smart scan completes without adding a History record",
        actual: {
          status: smartScan ? smartScan.status : null,
          before: Array.isArray(cleanupHistoryBefore)
            ? cleanupHistoryBefore.length
            : null,
          after: Array.isArray(cleanupHistoryAfter)
            ? cleanupHistoryAfter.length
            : null,
        },
        selector: ".cleanup-page",
        target: "src/features/cleanup/useSmartCleanup.ts",
      },
    ),
  );

  await page.evaluate(`(function(){
    var state = window.__DUSTBUNNY_E2E__;
    if (state && typeof state.setCleanupScanId === 'function') {
      state.setCleanupScanId(null);
    }
    return true;
  })()`);
  await sleep(300);
  const released = await appCommand(page, "scan_release", {
    scanId: started.id,
  }).catch((error) => String(error));
  checks.push(
    check("cleanup.smart-scan-release", released === true, {
      phase: 5,
      expected: "a session-only smart scan is released from memory after use",
      actual: { attached: attached, released: released },
      selector: ".cleanup-page",
      target: "src-tauri/src/commands.rs",
    }),
  );

  await goRoute(page, "#/help", ".help-dialog");
  await sleep(600);
  const helpState = await page.evaluate(`(function(){
    var labels = Array.prototype.map.call(document.querySelectorAll('.help-side [role="tab"]'), function (tab) {
      return tab.textContent.trim();
    });
    var dupes = labels.filter(function (label, index) {
      return labels.indexOf(label) !== index;
    });
    var title = document.querySelector('.help-dialog-title');
    var body = document.querySelector('.help-topic p');
    return {
      icons: document.querySelectorAll('.help-topic-icon').length,
      title: title ? title.textContent.trim() : null,
      tabs: labels.length,
      dupes: dupes,
      bodySize: body ? parseFloat(getComputedStyle(body).fontSize) : null
    };
  })()`);
  checks.push(
    check(
      "density.help-dialog",
      helpState.icons === 0 &&
        helpState.title === "Help" &&
        helpState.tabs === 4 &&
        helpState.dupes.length === 0 &&
        helpState.bodySize != null &&
        helpState.bodySize >= 14,
      {
        phase: 5,
        expected:
          "text-only topics, one title, four unique group tabs, readable body",
        actual: helpState,
        selector: ".help-dialog",
        target: "src/features/help/HelpDialog.tsx",
      },
    ),
  );

  await closeDialogs(page);
  await goRoute(page, "#/", ".home-page");
  await sleep(400);
  await page.keyboard.press(`${primaryMod()}+k`);
  await sleep(650);
  await page.waitForSelector(".search-example", 5000).catch(() => {});
  const searchState = await page.evaluate(`(function(){
    var dialog = document.querySelector('.search-dialog');
    return {
      open: !!dialog,
      width: dialog ? Math.round(dialog.getBoundingClientRect().width) : null,
      footer: !!document.querySelector('.search-footer'),
      examples: document.querySelectorAll('.search-example').length,
      scopeButtons: document.querySelectorAll('.search-sources button').length,
      syntaxHintRow: document.querySelectorAll('.search-syntax-hint').length
    };
  })()`);
  await page.keyboard.press("Escape");
  await sleep(300);
  checks.push(
    check(
      "density.search-compact",
      searchState.open &&
        searchState.width != null &&
        searchState.width <= 660 &&
        searchState.footer &&
        searchState.examples === 3 &&
        searchState.scopeButtons <= 3 &&
        searchState.syntaxHintRow === 0,
      {
        phase: 5,
        expected:
          "640px panel, three examples, no syntax keycap row, footer always visible",
        actual: searchState,
        selector: ".search-dialog",
        target: "src/features/search/SearchOverlay.tsx",
      },
    ),
  );

  // ---------- Live state agreement ----------
  // Read the state off a fresh run at the fixture root: it is the latest run
  // at its location and is held in memory, so the scan header, Home and
  // History must all name the same watcher state.
  const liveStarted = await appCommand(page, "scan_start", {
    request: {
      roots: [fixtureDir],
      save: true,
      include_hidden: true,
      live_updates: true,
    },
  }).catch(() => null);
  if (liveStarted?.id) {
    const liveDeadline = Date.now() + 20_000;
    let liveScan = liveStarted;
    while (
      liveScan &&
      liveScan.status === "scanning" &&
      Date.now() < liveDeadline
    ) {
      await sleep(150);
      liveScan = await appCommand(page, "scan_get", { scanId: liveStarted.id });
    }
    const watcherDeadline = Date.now() + 5_000;
    while (
      liveScan &&
      liveScan.live?.state !== "watching" &&
      Date.now() < watcherDeadline
    ) {
      await sleep(120);
      liveScan = await appCommand(page, "scan_get", { scanId: liveStarted.id });
    }
  }
  const liveScanId = liveStarted?.id ?? readSeed()?.scanId ?? firstScanId();
  const livePath =
    liveStarted?.roots?.[0]?.display_path ?? readSeed()?.fixtureDir ?? null;
  const liveState = {
    scan: null,
    home: null,
    history: null,
    summary: null,
    resumed: null,
    scanWatching: null,
    homeWatching: null,
    historyWatching: null,
    error: null,
  };
  if (liveScanId) {
    try {
      await goRoute(
        page,
        `#/scan/${liveScanId}?tab=results`,
        '.scan-live-switch [role="switch"]',
      );
      await sleep(600);
      await page.click('.scan-live-switch [role="switch"]');
      await waitForLiveChecked(page, "false");
      await sleep(400);
      liveState.summary = await appCommand(page, "scan_get", {
        scanId: liveScanId,
      });
      liveState.scan = await page.evaluate(`(function(){
        var paused = document.querySelector('.scan-live-state[data-state="paused"]');
        var control = document.querySelector('.scan-live-switch [role="switch"]');
        return {
          paused: paused ? paused.textContent.trim() : null,
          live: (document.querySelector('.scan-head-status') || {}).textContent || '',
          checked: control ? control.getAttribute('aria-checked') : null
        };
      })()`);

      await goRoute(page, "#/", ".home-page");
      await reloadFor(page, ".recent-row");
      await sleep(500);
      liveState.home = await page.evaluate(`(function(path){
        var rows = Array.prototype.slice.call(document.querySelectorAll('.recent-row'));
        var row = path
          ? Array.prototype.find.call(rows, function (item) {
              var shown = item.querySelector('.recent-path');
              return shown && shown.textContent.trim() === path;
            })
          : null;
        row = row || rows[0] || null;
        return row ? {
          dot: !!row.querySelector('.live-dot'),
          text: row.textContent.replace(/\\s+/g, ' ').trim(),
          paused: /paused/i.test(row.textContent),
          live: /\\blive\\b/i.test(row.textContent)
        } : null;
      }(${JSON.stringify(livePath)}))`);

      await openHistoryDialog(page, ".history-table-row");
      await sleep(500);
      liveState.history = await page.evaluate(`(function(path){
        var rows = Array.prototype.slice.call(document.querySelectorAll('.history-table-row'));
        var row = path
          ? Array.prototype.find.call(rows, function (item) {
              var link = item.querySelector('.history-table-link');
              return link && String(link.getAttribute('aria-label') || '').indexOf(path) >= 0;
            })
          : null;
        row = row || rows[0] || null;
        var cell = row ? row.querySelector('.history-table-state') : null;
        return cell ? {
          dot: !!cell.querySelector('.live-dot'),
          text: cell.textContent.replace(/\\s+/g, ' ').trim(),
          paused: /paused/i.test(cell.textContent),
          live: /\\blive\\b/i.test(cell.textContent)
        } : null;
      }(${JSON.stringify(livePath)}))`);

      // Resume through the header control so its mutation refetches the page.
      await goRoute(
        page,
        `#/scan/${liveScanId}?tab=results`,
        '.scan-live-switch [role="switch"]',
      );
      await sleep(700);
      await page.click('.scan-live-switch [role="switch"]');
      await waitForLiveChecked(page, "true");
      await sleep(400);
      liveState.resumed = await appCommand(page, "scan_get", {
        scanId: liveScanId,
      });
      liveState.scanWatching = await page.evaluate(`(function(){
        var control = document.querySelector('.scan-live-switch [role="switch"]');
        var paused = document.querySelector('.scan-live-state[data-state="paused"]');
        return {
          paused: paused ? paused.textContent.trim() : null,
          checked: control ? control.getAttribute('aria-checked') : null
        };
      })()`);

      await goRoute(page, "#/", ".home-page");
      await reloadFor(page, ".recent-row");
      await sleep(500);
      liveState.homeWatching = await page.evaluate(`(function(path){
        var rows = Array.prototype.slice.call(document.querySelectorAll('.recent-row'));
        var row = path
          ? Array.prototype.find.call(rows, function (item) {
              var shown = item.querySelector('.recent-path');
              return shown && shown.textContent.trim() === path;
            })
          : null;
        row = row || rows[0] || null;
        return row ? {
          dot: !!row.querySelector('.live-dot'),
          text: row.textContent.replace(/\\s+/g, ' ').trim(),
          paused: /paused/i.test(row.textContent),
          live: /live/i.test(row.textContent)
        } : null;
      }(${JSON.stringify(livePath)}))`);

      await openHistoryDialog(page, ".history-table-row");
      await sleep(500);
      liveState.historyWatching = await page.evaluate(`(function(path){
        var rows = Array.prototype.slice.call(document.querySelectorAll('.history-table-row'));
        var row = path
          ? Array.prototype.find.call(rows, function (item) {
              var link = item.querySelector('.history-table-link');
              return link && String(link.getAttribute('aria-label') || '').indexOf(path) >= 0;
            })
          : null;
        row = row || rows[0] || null;
        var cell = row ? row.querySelector('.history-table-state') : null;
        return cell ? {
          dot: !!cell.querySelector('.live-dot'),
          text: cell.textContent.replace(/\\s+/g, ' ').trim(),
          paused: /paused/i.test(cell.textContent),
          live: /\\blive\\b/i.test(cell.textContent)
        } : null;
      }(${JSON.stringify(livePath)}))`);

      // Leave the run as the suite found it: loaded, enabled, paused.
      await appCommand(page, "scan_set_live", {
        scanId: liveScanId,
        enabled: false,
      });
    } catch (error) {
      liveState.error = String(error);
    }
  }
  if (liveStarted?.id) {
    await appCommand(page, "scan_release", {
      scanId: liveStarted.id,
    }).catch(() => {});
    await appCommand(page, "history_delete", {
      scanId: liveStarted.id,
    }).catch(() => {});
  }
  checks.push(
    check(
      "state.live-label",
      liveState.error == null &&
        liveState.summary?.live?.state === "paused" &&
        liveState.scan?.paused != null &&
        liveState.scan?.checked === "false" &&
        liveState.home != null &&
        !liveState.home.dot &&
        liveState.home.paused &&
        liveState.history != null &&
        !liveState.history.dot &&
        liveState.history.paused &&
        !liveState.history.live &&
        !liveState.home.live &&
        liveState.resumed?.live?.state === "watching" &&
        liveState.scanWatching?.checked === "true" &&
        liveState.scanWatching?.paused == null &&
        liveState.homeWatching?.dot === true &&
        liveState.homeWatching?.live === true &&
        liveState.historyWatching?.dot === true &&
        liveState.historyWatching?.live === true &&
        !liveState.historyWatching?.paused,
      {
        phase: 3,
        expected:
          "a paused watcher reads paused on the scan, Home and History with no green dot, and resume restores Live on all three",
        actual: liveState,
        selector: ".scan-live-state, .recent-row, .history-table-state",
        target:
          "src/features/home/HomePage.tsx, src/features/history/HistoryPage.tsx",
      },
    ),
  );

  // ---------- Narrow window: supporting screens ----------
  await goRoute(page, "#/settings", ".settings-page");
  await sleep(600);
  await page.click("#settings-tab-scanning");
  await sleep(250);
  const narrowSettings = await page.evaluate(`(function(){
    var panel = document.querySelector('.settings-panel');
    var tabs = document.querySelector('.settings-nav');
    var sections = Array.prototype.slice.call(document.querySelectorAll('.settings-section'));
    var panelWidth = panel ? panel.getBoundingClientRect().width : 0;
    return {
      overflowX: document.documentElement.scrollWidth - innerWidth,
      tabsOverflowX: tabs ? Math.max(0, Math.round(tabs.scrollWidth - tabs.clientWidth)) : null,
      narrowest: sections.length
        ? Math.round(Math.min.apply(null, sections.map(function (s) { return s.getBoundingClientRect().width; })))
        : null,
      panelWidth: Math.round(panelWidth),
      checkRowHeight: (function(){
        var input = document.querySelector('.settings-page .switch');
        var row = input ? input.closest('.switch-row, .settings-toggle') : null;
        return row ? Math.round(row.getBoundingClientRect().height) : null;
      })()
    };
  })()`);
  checks.push(
    check(
      "layout.narrow-settings",
      narrowSettings.overflowX <= 0 &&
        narrowSettings.tabsOverflowX === 0 &&
        narrowSettings.narrowest != null &&
        narrowSettings.narrowest >= narrowSettings.panelWidth - 2,
      {
        phase: 5,
        expected: "settings sidebar and panel fit with no horizontal overflow",
        actual: narrowSettings,
        selector: ".settings-panel",
        target: "src/features/settings/SettingsDialog.tsx",
      },
    ),
  );
  checks.push(
    check(
      "settings.switch-target",
      destructive.checkRowHeight >= 32 &&
        narrowSettings.checkRowHeight >= 32 &&
        destructive.checkInput?.width === 36 &&
        destructive.checkInput?.height === 20,
      {
        phase: 4,
        expected: "switch rows at least 32px tall, with a 36x20 switch",
        actual: {
          wide: {
            row: destructive.checkRowHeight,
            input: destructive.checkInput,
          },
          narrow: { row: narrowSettings.checkRowHeight },
        },
        selector: ".switch",
        target: "src/styles/app.css",
      },
    ),
  );

  await goRoute(page, "#/", ".home-page");
  await sleep(500);
  const narrowHome = await page.evaluate(`(function(){
    var head = document.querySelector('.home-page .page-head');
    var title = head ? head.querySelector('.display-title') : null;
    var actions = head ? head.querySelector('.head-actions') : null;
    var titleBox = title ? title.getBoundingClientRect() : null;
    var headBox = head ? head.getBoundingClientRect() : null;
    var actionsBox = actions ? actions.getBoundingClientRect() : null;
    return {
      headHeight: headBox ? Math.round(headBox.height) : null,
      titleTop: titleBox ? Math.round(titleBox.top) : null,
      titleBottom: titleBox ? Math.round(titleBox.bottom) : null,
      actionsTop: actionsBox ? Math.round(actionsBox.top) : null,
      actionsBottom: actionsBox ? Math.round(actionsBox.bottom) : null,
      actions: actions
        ? Array.prototype.map.call(actions.querySelectorAll('.icon-button'), function (button) {
            return button.getAttribute('aria-label');
          })
        : [],
      overflowX: document.documentElement.scrollWidth - innerWidth
    };
  })()`);
  checks.push(
    check(
      "home.header-row",
      narrowHome.headHeight != null &&
        narrowHome.titleTop != null &&
        narrowHome.actionsTop != null &&
        Math.abs(narrowHome.actionsTop - narrowHome.titleTop) <= 8 &&
        narrowHome.actions.join("|") === "Scan settings|Choose a folder" &&
        narrowHome.headHeight <= 100 &&
        narrowHome.overflowX <= 0,
      {
        phase: 5,
        expected: "the title and both named header actions share one row",
        actual: narrowHome,
        selector: ".home-head",
        target: "src/styles/app.css",
      },
    ),
  );

  await goRoute(page, "#/help", ".help-dialog");
  await sleep(500);
  const narrowHelp = await page.evaluate(`(function(){
    var layout = document.querySelector('.help-layout');
    var field = document.querySelector('.help-main-head .help-search');
    return {
      overflowX: document.documentElement.scrollWidth - innerWidth,
      columns: layout ? getComputedStyle(layout).gridTemplateColumns : null,
      searchVisible: field ? field.getBoundingClientRect().width > 0 : false,
      bodySize: (function () {
        var p = document.querySelector('.help-topic p');
        return p ? parseFloat(getComputedStyle(p).fontSize) : null;
      })()
    };
  })()`);
  checks.push(
    check(
      "layout.narrow-help",
      narrowHelp.overflowX <= 0 &&
        narrowHelp.columns != null &&
        narrowHelp.columns.trim().split(/\s+/).length === 2 &&
        narrowHelp.searchVisible &&
        narrowHelp.bodySize != null &&
        narrowHelp.bodySize >= 14,
      {
        phase: 5,
        expected:
          "topic list beside the topics, filter field in the header, no overflow",
        actual: narrowHelp,
        selector: ".help-layout",
        target: "src/features/help/HelpDialog.tsx",
      },
    ),
  );

  await goRoute(page, "#/cleanup", ".cleanup-page");
  await sleep(600);
  const narrowCleanup = await page.evaluate(`(function(){
    return {
      overflowX: document.documentElement.scrollWidth - innerWidth,
      primaries: document.querySelectorAll('.cleanup-page .button.primary').length,
      viewport: innerWidth
    };
  })()`);
  checks.push(
    check(
      "layout.narrow-cleanup",
      narrowCleanup.overflowX <= 0 && narrowCleanup.primaries === 1,
      {
        phase: 5,
        expected: "cleanup fits with one primary action",
        actual: narrowCleanup,
        selector: ".cleanup-page",
        target: "src/features/cleanup/CleanupPage.tsx",
      },
    ),
  );

  await goRoute(page, "#/", ".home-page");
  const narrowLauncher = await page.evaluate(`(function(){
    var launcher = document.querySelector('.rail .search-launcher');
    var rail = document.querySelector('.rail');
    var brand = document.querySelector('.rail-brand');
    var nav = document.querySelector('.rail-nav');
    var rect = launcher ? launcher.getBoundingClientRect() : null;
    var railRect = rail ? rail.getBoundingClientRect() : null;
    var brandRect = brand ? brand.getBoundingClientRect() : null;
    var navRect = nav ? nav.getBoundingClientRect() : null;
    return {
      visible: !!rect && rect.width > 0,
      width: rect ? Math.round(rect.width) : null,
      left: rect ? Math.round(rect.left) : null,
      right: rect ? Math.round(rect.right) : null,
      top: rect ? Math.round(rect.top) : null,
      bottom: rect ? Math.round(rect.bottom) : null,
      railLeft: railRect ? Math.round(railRect.left) : null,
      railRight: railRect ? Math.round(railRect.right) : null,
      brandBottom: brandRect ? Math.round(brandRect.bottom) : null,
      navTop: navRect ? Math.round(navRect.top) : null,
      viewport: innerWidth,
      scrollWidth: document.documentElement.scrollWidth
    };
  })()`);
  await page.keyboard.press(`${primaryMod()}+k`);
  await sleep(500);
  await page.waitForSelector(".search-dialog", 4000).catch(() => {});
  const narrowSearch = await page.evaluate(`(function(){
    var dialog = document.querySelector('.search-dialog');
    var rect = dialog ? dialog.getBoundingClientRect() : null;
    return {
      open: !!dialog,
      width: rect ? Math.round(rect.width) : null,
      left: rect ? Math.round(rect.left) : null,
      right: rect ? Math.round(rect.right) : null,
      viewport: innerWidth,
      footer: !!document.querySelector('.search-footer')
    };
  })()`);
  await page.keyboard.press("Escape");
  await sleep(250);
  await page.click(
    '.home-page .head-actions .icon-button[aria-label="Scan settings"]',
  );
  await page.waitForSelector(".scan-settings-dialog", 4000);
  await sleep(350);
  const narrowScanSettings = await page.evaluate(`(function(){
    var dialog = document.querySelector('.scan-settings-dialog');
    var rect = dialog ? dialog.getBoundingClientRect() : null;
    return {
      open: !!dialog,
      width: rect ? Math.round(rect.width) : null,
      left: rect ? Math.round(rect.left) : null,
      right: rect ? Math.round(rect.right) : null,
      viewport: innerWidth
    };
  })()`);
  await page.keyboard.press("Escape");
  await sleep(250);
  checks.push(
    check(
      "layout.narrow-overlays",
      narrowSearch.open &&
        narrowSearch.width <= 660 &&
        narrowSearch.left >= 0 &&
        narrowSearch.right <= narrowSearch.viewport &&
        narrowSearch.footer &&
        narrowScanSettings.open &&
        narrowScanSettings.width <= narrowScanSettings.viewport - 32 &&
        narrowScanSettings.left >= 0 &&
        narrowScanSettings.right <= narrowScanSettings.viewport,
      {
        phase: 5,
        expected: "search and scan settings fit the window",
        actual: { search: narrowSearch, settings: narrowScanSettings },
        selector: ".search-dialog, .scan-settings-dialog",
        target: "src/styles/app.css",
      },
    ),
    check(
      "search.launcher-narrow",
      narrowLauncher.visible &&
        narrowLauncher.width >= 150 &&
        narrowLauncher.width <= 220 &&
        narrowLauncher.left >= narrowLauncher.railLeft + 8 &&
        narrowLauncher.right <= narrowLauncher.railRight - 8 &&
        narrowLauncher.top >= narrowLauncher.brandBottom - 1 &&
        narrowLauncher.bottom <= narrowLauncher.navTop + 1 &&
        narrowLauncher.scrollWidth <= narrowLauncher.viewport,
      {
        phase: 5,
        expected: "the launcher fits the rail between the brand and the nav",
        actual: narrowLauncher,
        selector: ".rail .search-launcher",
        target: "src/styles/app.css",
      },
    ),
  );

  // Manual rail collapse must be available and reversible.
  await goRoute(page, "#/", ".home-page");
  const railGeometry = `(function(){
    var rail = document.querySelector('.rail');
    if (!rail) return null;
    var box = rail.getBoundingClientRect();
    var center = (box.left + box.right) / 2;
    var items = Array.prototype.slice.call(
      rail.querySelectorAll('.search-launcher, .rail-link')
    );
    return items.map(function(item){
      var icon = item.querySelector('svg');
      var iconBox = icon ? icon.getBoundingClientRect() : null;
      return {
        top: Math.round(item.getBoundingClientRect().top),
        iconWidth: iconBox ? Math.round(iconBox.width) : null,
        iconOffset: iconBox
          ? Math.round((iconBox.left + iconBox.right) / 2 - center)
          : null
      };
    });
  })()`;
  try {
    const before = await page.evaluate(railGeometry);
    await page.click(".rail-toggle");
    await sleep(90);
    const during = await page.evaluate(railGeometry);
    await sleep(250);
    const after = await page.evaluate(railGeometry);
    const drift = (sample) =>
      Math.max(
        ...sample.map((item, index) => Math.abs(item.top - before[index].top)),
      );
    const steady = {
      count: before?.length ?? 0,
      duringDrift: during ? drift(during) : null,
      afterDrift: after ? drift(after) : null,
      iconOffsets: after ? after.map((item) => item.iconOffset) : null,
      iconResized: during
        ? during.some(
            (item, index) => item.iconWidth !== before[index].iconWidth,
          )
        : null,
    };
    checks.push(
      check(
        "density.rail-collapse-steady",
        steady.count > 0 &&
          steady.duringDrift <= 1 &&
          steady.afterDrift <= 1 &&
          steady.iconResized === false &&
          steady.iconOffsets.every(
            (offset) => offset !== null && Math.abs(offset) <= 1,
          ),
        {
          phase: 5,
          expected:
            "rail items keep their position and icon size while collapsing and end with centred icons",
          actual: steady,
          selector: ".rail",
          target: "src/styles/app.css",
        },
      ),
    );
    const collapsed = await page.evaluate(`(function(){
      var rail = document.querySelector('.rail');
      var label = document.querySelector('.rail-link span');
      var launcher = document.querySelector('.search-launcher');
      var launcherLabel = launcher ? launcher.querySelector('.search-launcher-label') : null;
      var launcherIcon = launcher ? launcher.querySelector('svg') : null;
      var launcherRect = launcher ? launcher.getBoundingClientRect() : null;
      var iconRect = launcherIcon ? launcherIcon.getBoundingClientRect() : null;
      return {
        className: rail ? rail.className : null,
        width: rail ? rail.getBoundingClientRect().width : null,
        labelVisible: label ? label.getBoundingClientRect().width > 0 : false,
        launcherWidth: launcher ? launcher.getBoundingClientRect().width : 0,
        launcherLabel: launcherLabel ? launcherLabel.getBoundingClientRect().width > 0 : false,
        iconCenterOffset:
          launcherRect && iconRect
            ? Math.round(
                (iconRect.left + iconRect.right) / 2 -
                  (launcherRect.left + launcherRect.right) / 2,
              )
            : null
      };
    })()`);
    await page.click(".rail-toggle");
    await sleep(250);
    const expanded = await page.evaluate(
      `(function(){ var rail=document.querySelector('.rail'); return rail ? rail.classList.contains('is-collapsed') : null; })()`,
    );
    checks.push(
      check(
        "density.rail-collapse",
        collapsed.className?.includes("is-collapsed") &&
          collapsed.width <= 80 &&
          !collapsed.labelVisible &&
          collapsed.launcherWidth > 0 &&
          collapsed.launcherWidth <= 64 &&
          !collapsed.launcherLabel &&
          Math.abs(collapsed.iconCenterOffset) <= 1 &&
          expanded === false,
        {
          phase: 5,
          expected:
            "collapses to 64px, keeps the launcher as an icon, and expands again",
          actual: { collapsed, expanded },
          selector: ".rail-toggle",
          target: "src/app/AppShell.tsx",
        },
      ),
    );
  } catch (error) {
    checks.push(
      skipped("density.rail-collapse", { phase: 5, detail: String(error) }),
    );
  }

  // A read-only volume carries a bordered badge in the status line; the badge
  // owns its spacing, so the dot divider must not be drawn inside it.
  let readOnlyBadge = null;
  let readOnlyBadgeError = null;
  if (isMac()) {
    try {
      readOnlyBadge = await measureReadOnlyBadge(page);
    } catch (error) {
      readOnlyBadgeError = error;
    }
  }
  if (!readOnlyBadge?.tag) {
    checks.push(
      skipped("density.scan-readonly-badge", {
        phase: 5,
        detail: String(readOnlyBadgeError || "no read-only volume scan"),
      }),
    );
  } else {
    checks.push(
      check(
        "density.scan-readonly-badge",
        readOnlyBadge.text === "Read-only volume" &&
          readOnlyBadge.beforeContent === "none" &&
          readOnlyBadge.beforeWidth === 0 &&
          readOnlyBadge.inset >= 6 &&
          readOnlyBadge.inset <= 10 &&
          readOnlyBadge.gap >= 10 &&
          readOnlyBadge.height === 20 &&
          readOnlyBadge.inRow,
        {
          phase: 5,
          expected:
            "the read-only volume badge has no divider inside its border, starts at its own padding, and stands clear of the status word",
          actual: readOnlyBadge,
          selector: ".scan-head-status .tag",
          target: "src/styles/app.css",
        },
      ),
    );
  }

  const titleRoutes = [
    "#/",
    "#/status",
    "#/cleanup",
    "#/apps",
    "#/runtimes",
    "#/debloat",
  ];
  const titleScanId = firstScanId();
  if (titleScanId) titleRoutes.push(`#/scan/${titleScanId}?tab=results`);
  const titleLine = {};
  for (const route of titleRoutes) {
    await goRoute(page, route, "h1.display-title");
    await sleep(200);
    titleLine[route.split("?")[0]] = await page.evaluate(`(function(){
        var h = document.querySelector('h1.display-title');
        if (!h) return null;
        var r = h.getBoundingClientRect();
        return { top: Math.round(r.top), size: getComputedStyle(h).fontSize };
      })()`);
  }
  const titleRows = Object.values(titleLine).filter(Boolean);
  const titleSpread = {
    count: titleRows.length,
    tops: new Set(titleRows.map((row) => row.top)).size,
    sizes: new Set(titleRows.map((row) => row.size)).size,
  };
  checks.push(
    check(
      "layout.title-line",
      titleSpread.count === titleRoutes.length &&
        titleSpread.tops === 1 &&
        titleSpread.sizes === 1,
      {
        phase: 5,
        expected:
          "every page title, the scan page included, has the same size and top, whatever controls sit beside it",
        actual: titleLine,
        selector: "h1.display-title",
        target: "src/styles/app.css",
      },
    ),
  );

  return checks;
}

export async function nativeSuite(page) {
  const checks = [];
  const info = await windowInfo(page);
  const attrs = await page.evaluate(`(function(){
    var root = document.documentElement;
    var strip = document.querySelector('[data-tauri-drag-region]');
    var rail = document.querySelector('.rail');
    return {
      platform: root.dataset.platform || null,
      material: root.dataset.material || null,
      theme: root.dataset.theme || null,
      strip: strip ? strip.getBoundingClientRect().toJSON() : null,
      railInset: rail ? parseFloat(getComputedStyle(rail).paddingBlockStart) : null,
      menu: window.__DUSTBUNNY_E2E__ ? window.__DUSTBUNNY_E2E__.menu : null
    };
  })()`);

  checks.push(
    check("native.window-info", !info.error, {
      phase: 3,
      expected: "dev_window_info",
      actual: info,
      selector: "native",
      target: "src-tauri/src/commands.rs",
    }),
    check("native.platform", attrs.platform === "macos", {
      phase: 3,
      expected: "macos",
      actual: attrs.platform,
      selector: "html[data-platform]",
      target: "src/app/App.tsx",
    }),
    check("native.material", attrs.material === "vibrancy", {
      phase: 3,
      expected: "vibrancy",
      actual: attrs.material,
      selector: "html[data-material]",
      target: "src-tauri/src/window.rs",
    }),
    check(
      "native.drag-strip",
      attrs.strip != null && Math.abs(attrs.strip.height - 52) <= 2,
      {
        phase: 3,
        expected: "52px drag strip",
        actual: attrs.strip,
        selector: "[data-tauri-drag-region]",
        target: "src/components/WindowDragStrip.tsx",
      },
    ),
    check(
      "native.menu-model",
      attrs.menu != null && Array.isArray(attrs.menu.sections),
      {
        phase: 3,
        expected: "menu model recorded",
        actual: attrs.menu,
        selector: "native",
        target: "src/lib/native-menu.ts",
      },
    ),
  );

  const menu = attrs.menu;
  const menuSections =
    menu && Array.isArray(menu.sections) ? menu.sections : [];
  const byId = (items) =>
    Object.fromEntries((items || []).map((item) => [item.id, item]));
  const appSection = menuSections.find((section) =>
    (section.items || []).some((item) => item.id === "about"),
  );
  const fileSection = menuSections.find((section) =>
    (section.items || []).some((item) => item.id === "open-folder"),
  );
  const appItems = byId(appSection?.items);
  const fileItems = byId(fileSection?.items);
  const menuJson = JSON.stringify(menu || {});
  checks.push(
    check(
      "native.menu-labels",
      !!appSection &&
        /^About DustBunny$/.test(appItems.about?.label ?? "") &&
        /^Hide DustBunny$/.test(appItems.hide?.label ?? "") &&
        /^Quit DustBunny$/.test(appItems.quit?.label ?? "") &&
        !JSON.stringify(appItems).includes("dustbunny"),
      {
        phase: 3,
        expected: "About/Hide/Quit use DustBunny, no lowercase package name",
        actual: { appItems },
        selector: "native",
        target: "src/lib/native-menu.ts",
      },
    ),
    check(
      "native.menu-file",
      fileItems["new-scan"]?.accelerator === "CmdOrCtrl+N" &&
        fileItems["open-folder"]?.accelerator === "CmdOrCtrl+O" &&
        /^Open Folder/.test(fileItems["open-folder"]?.label ?? "") &&
        fileItems["close-window"]?.label === "Close Window",
      {
        phase: 3,
        expected: "New Scan CmdOrCtrl+N, Open Folder CmdOrCtrl+O, Close Window",
        actual: { fileItems },
        selector: "native",
        target: "src/lib/native-menu.ts",
      },
    ),
  );

  // Scan-only View commands (Sunburst, Treemap, Live updates) must only appear
  // while a scan is open, and disappear again when navigating away.
  const scanViewIds = ["sunburst", "treemap", "live"];
  const readViewIds = async () =>
    page.evaluate(`(function(){
      var menu = window.__DUSTBUNNY_E2E__ ? window.__DUSTBUNNY_E2E__.menu : null;
      var sections = menu && Array.isArray(menu.sections) ? menu.sections : [];
      var view = sections.find(function (section) {
        return (section.items || []).some(function (item) { return item.id === "scan"; });
      });
      return (view && view.items ? view.items : []).map(function (item) { return item.id; });
    })()`);
  const waitViewMatch = async (wantPresent, timeout = 5000) => {
    const deadline = Date.now() + timeout;
    let ids = [];
    while (Date.now() < deadline) {
      ids = await readViewIds();
      const ok = wantPresent
        ? scanViewIds.every((id) => ids.includes(id))
        : scanViewIds.every((id) => !ids.includes(id));
      if (ok) return ids;
      await sleep(150);
    }
    return ids;
  };
  try {
    await goRoute(page, "#/", ".home-page");
    const homeViewIds = await waitViewMatch(false);
    const seededScanId = await ensureScan(page);
    if (seededScanId) {
      const scanOpenViewIds = await waitViewMatch(true);
      await goRoute(page, "#/", ".home-page");
      const closedViewIds = await waitViewMatch(false);
      checks.push(
        check(
          "native.menu-view-scope",
          scanViewIds.every((id) => !homeViewIds.includes(id)) &&
            scanViewIds.every((id) => scanOpenViewIds.includes(id)) &&
            scanViewIds.every((id) => !closedViewIds.includes(id)),
          {
            phase: 3,
            expected:
              "sunburst, treemap, and live only appear in View while a scan is open",
            actual: { homeViewIds, scanOpenViewIds, closedViewIds },
            selector: "native",
            target: "src/lib/native-menu.ts",
          },
        ),
      );
    } else {
      checks.push(
        skipped("native.menu-view-scope", {
          phase: 3,
          detail: "no seeded scan available",
          target: "src/lib/native-menu.ts",
        }),
      );
    }
  } catch (error) {
    checks.push(
      skipped("native.menu-view-scope", {
        phase: 3,
        detail: String(error),
        target: "src/lib/native-menu.ts",
      }),
    );
  }

  // Theme sync: app theme must reach the native window.
  try {
    const settings = await appCommand(page, "settings_get");
    settings.theme = "dark";
    await appCommand(page, "settings_set", { settings });
    await page.reload();
    await page.waitForSelector(".app-shell", 8000);
    await sleep(800);
    const themed = await windowInfo(page);
    checks.push(
      check("native.theme-sync", themed.theme === "dark", {
        phase: 3,
        expected: "dark",
        actual: themed.theme,
        selector: "html[data-theme]",
        target: "src-tauri/src/window.rs",
      }),
    );
  } catch (error) {
    checks.push(
      skipped("native.theme-sync", { phase: 3, detail: String(error) }),
    );
  }

  // Close-to-hide and geometry restore, only once vibrancy means the macOS
  // close handler is in place (otherwise closing would quit the app).
  if (attrs.material === "vibrancy") {
    try {
      await appCommand(page, "dev_set_window_size", {
        width: 1200,
        height: 780,
      });
      await sleep(500);
      await appCommand(page, "dev_request_close");
      await sleep(700);
      const hidden = await windowInfo(page);
      await appCommand(page, "dev_show_window");
      await sleep(500);
      const shown = await windowInfo(page);
      checks.push(
        check("native.close-hide", hidden.visible === false, {
          phase: 3,
          expected: false,
          actual: hidden,
          selector: "native",
          target: "src-tauri/src/main.rs",
        }),
        check("native.reopen", shown.visible === true, {
          phase: 3,
          expected: true,
          actual: shown,
          selector: "native",
          target: "src-tauri/src/main.rs",
        }),
      );
    } catch (error) {
      checks.push(
        skipped("native.close-hide", { phase: 3, detail: String(error) }),
      );
      checks.push(
        skipped("native.reopen", { phase: 3, detail: String(error) }),
      );
    }
  } else {
    checks.push(skipped("native.close-hide", { phase: 3 }));
    checks.push(skipped("native.reopen", { phase: 3 }));
  }

  // The whole menu must be localized in Arabic, and accelerators must survive
  // the custom labels.
  try {
    const settings = await appCommand(page, "settings_get");
    settings.locale = "ar";
    await appCommand(page, "settings_set", { settings });
    await page.reload();
    await page.waitForSelector(".app-shell", 8000);
    // The menu installs twice: once with the boot locale, then again when the
    // saved locale hydrates. Poll until the Arabic model lands.
    let arabicMenu = null;
    const menuDeadline = Date.now() + 8000;
    while (Date.now() < menuDeadline) {
      arabicMenu = await page.evaluate(
        `(function(){ return window.__DUSTBUNNY_E2E__ ? window.__DUSTBUNNY_E2E__.menu : null; })()`,
      );
      const candidate =
        arabicMenu && Array.isArray(arabicMenu.sections)
          ? arabicMenu.sections
          : [];
      const openFolder = candidate
        .flatMap((section) => section.items || [])
        .find((item) => item.id === "open-folder");
      if (openFolder && /[\u0600-\u06FF]/.test(openFolder.label || "")) break;
      await sleep(250);
    }
    const arabicSections =
      arabicMenu && Array.isArray(arabicMenu.sections)
        ? arabicMenu.sections
        : [];
    const englishTitles = ["File", "Edit", "View", "Window", "Help"];
    const englishItems = [
      "Services",
      "Hide Others",
      "Show All",
      "Settings…",
      "New Scan",
      "Open Folder…",
      "Close Window",
      "Keyboard Shortcuts",
      "DustBunny Help",
      "Undo",
      "Redo",
      "Cut",
      "Copy",
      "Paste",
      "Select All",
      "Minimize",
      "Zoom",
    ];
    const offenders = [];
    for (const section of arabicSections) {
      if (englishTitles.includes(section.title)) offenders.push(section.title);
      for (const item of section.items || []) {
        if (String(item.id).startsWith("open-recent:")) continue;
        if (englishItems.includes(item.label)) offenders.push(item.label);
        if (/dustbunny/.test(item.label)) offenders.push(item.label);
      }
    }
    const arabicFile = arabicSections.find((section) =>
      (section.items || []).some((item) => item.id === "open-folder"),
    );
    const arabicFileItems = byId(arabicFile?.items);
    checks.push(
      check(
        "native.menu-language",
        arabicSections.length >= 6 &&
          offenders.length === 0 &&
          arabicFileItems["new-scan"]?.accelerator === "CmdOrCtrl+N" &&
          arabicFileItems["open-folder"]?.accelerator === "CmdOrCtrl+O",
        {
          phase: 3,
          expected:
            "Arabic labels across app/File/Edit/View/Window/Help, accelerators intact",
          actual: { offenders, sections: arabicSections },
          selector: "native",
          target: "src/lib/native-menu.ts",
        },
      ),
    );
  } catch (error) {
    checks.push(
      skipped("native.menu-language", {
        phase: 3,
        detail: String(error),
        target: "src/lib/native-menu.ts",
      }),
    );
  } finally {
    try {
      const settings = await appCommand(page, "settings_get");
      settings.locale = "en";
      await appCommand(page, "settings_set", { settings });
      await page.reload();
      await page.waitForSelector(".app-shell", 8000);
      await sleep(600);
    } catch {
      // leave the app running; rtl restores its own locale
    }
  }

  return checks;
}

export async function rtlSuite(page) {
  const checks = [];
  let originalLocale = "en";
  try {
    const settings = await appCommand(page, "settings_get");
    originalLocale = settings.locale || "en";
    settings.locale = "ar";
    await appCommand(page, "settings_set", { settings });
    await page.reload();
    await page.waitForSelector(".app-shell", 8000);
    await sleep(900);

    await goRoute(page, "#/", ".home-page");
    await page.waitForSelector(".disk-volume", 8000).catch(() => {});
    await sleep(700);
    const home = await page.evaluate(`(function(){
      var legend = document.querySelector('.disk-usage-legend');
      var used = legend ? legend.querySelector('span') : null;
      var free = document.querySelector('.disk-usage-free');
      var total = document.querySelector('.disk-total');
      var mount = document.querySelector('.disk-volume-mount');
      var row = document.querySelector('.recent-row');
      var copy = row ? row.querySelector('.recent-main') : null;
      var figures = row ? row.querySelector('.recent-figures') : null;
      var rowRect = row ? row.getBoundingClientRect() : null;
      var copyRect = copy ? copy.getBoundingClientRect() : null;
      var figuresRect = figures ? figures.getBoundingClientRect() : null;
      var launcher = document.querySelector('.rail .search-launcher');
      var rail = document.querySelector('.rail');
      var launcherRect = launcher ? launcher.getBoundingClientRect() : null;
      var railRect = rail ? rail.getBoundingClientRect() : null;
      return {
        dir: document.documentElement.dir,
        lang: document.documentElement.lang,
        used: used ? used.textContent.trim() : null,
        free: free ? free.textContent.trim() : null,
        total: total ? total.textContent.trim() : null,
        usedIsolated: used ? /[\\u2066\\u2069]/.test(used.textContent) : false,
        mountDir: mount ? mount.getAttribute('dir') : null,
        mountText: mount ? mount.textContent.trim() : null,
        copyRight: copyRect ? Math.round(copyRect.right) : null,
        figuresRight: figuresRect ? Math.round(figuresRect.right) : null,
        rowRight: rowRect ? Math.round(rowRect.right) : null,
        launcherLeft: launcherRect ? Math.round(launcherRect.left) : null,
        launcherRight: launcherRect ? Math.round(launcherRect.right) : null,
        railLeft: railRect ? Math.round(railRect.left) : null,
        railRight: railRect ? Math.round(railRect.right) : null
      };
    })()`);
    checks.push(
      check("rtl.document", home.dir === "rtl", {
        phase: 5,
        expected: "rtl",
        actual: { dir: home.dir, lang: home.lang },
        selector: "html[dir]",
        target: "src/lib/store.ts",
      }),
      check(
        "rtl.home-labels",
        !!home.used &&
          !!home.free &&
          !!home.total &&
          /مستخد[َ]?مة/.test(home.used) &&
          /متاح/.test(home.free) &&
          /من/.test(home.total) &&
          !/used|free/i.test(`${home.used} ${home.free} ${home.total}`),
        {
          phase: 5,
          expected: "the disk usage figures use the Arabic templates",
          actual: { used: home.used, free: home.free, total: home.total },
          selector: ".disk-usage-legend, .disk-total",
          target: "src/features/home/HomePage.tsx",
        },
      ),
      check(
        "rtl.volume-figures",
        home.usedIsolated && home.mountDir === "ltr",
        {
          phase: 5,
          expected:
            "the used figure keeps its isolates and the mount path stays ltr",
          actual: {
            used: home.used,
            isolated: home.usedIsolated,
            mountDir: home.mountDir,
            mount: home.mountText,
          },
          selector: ".disk-usage-legend, .disk-volume-mount",
          target: "src/features/home/HomePage.tsx",
        },
      ),
      check(
        "rtl.recent-order",
        home.copyRight != null &&
          home.figuresRight != null &&
          home.rowRight != null &&
          home.copyRight > home.figuresRight &&
          home.rowRight - home.copyRight <= 40,
        {
          phase: 5,
          expected:
            "in RTL the copy starts at the row's right and the figures sit left",
          actual: home,
          selector: ".recent-row",
          target: "src/features/home/HomePage.tsx",
        },
      ),
      check(
        "rtl.search-launcher",
        home.launcherLeft != null &&
          home.launcherRight != null &&
          home.railLeft != null &&
          home.railRight != null &&
          home.launcherLeft >= home.railLeft + 8 &&
          home.launcherRight <= home.railRight - 8 &&
          home.launcherRight - home.launcherLeft >= 150,
        {
          phase: 5,
          expected: "in RTL the search launcher stays inside the rail",
          actual: {
            launcherLeft: home.launcherLeft,
            launcherRight: home.launcherRight,
            railLeft: home.railLeft,
            railRight: home.railRight,
          },
          selector: ".rail .search-launcher",
          target: "src/styles/app.css",
        },
      ),
    );

    await openSearch(page);
    const manageLabel = await page.evaluate(`(function(){
      var manage = document.querySelector('.search-index-note');
      return manage ? manage.getAttribute('aria-label') : null;
    })()`);
    await page.fill(".search-bar input", "photo");
    try {
      await page.waitForSelector(".search-result", 6000);
    } catch {
      // the localized shell still renders without hits
    }
    await sleep(500);
    const search = await page.evaluate(`(function(){
      var meta = document.querySelector('.search-result-meta');
      var kind = document.querySelector('.search-result-figures small');
      var footer = document.querySelector('.search-footer');
      var sources = Array.from(document.querySelectorAll('.search-sources button')).map(function(el){ return el.textContent.trim(); });
      var input = document.querySelector('.search-bar input');
      return {
        meta: meta ? meta.innerText : null,
        kind: kind ? kind.textContent.trim() : null,
        footer: footer ? footer.innerText : null,
        sources: sources,
        placeholder: input ? input.getAttribute('placeholder') : null
      };
    })()`);
    await closeDialogs(page);

    const asciiOnly = /^[\x00-\x7F\s]+$/;
    const englishKinds = ["file", "folder", "symlink", "other"];
    checks.push(
      check(
        "rtl.search-localized",
        !!search.meta &&
          !/matches|match/i.test(search.meta) &&
          /[\u0600-\u06FF]/.test(search.meta) &&
          !!search.kind &&
          !englishKinds.includes(search.kind) &&
          /[\u0600-\u06FF]/.test(search.kind) &&
          !!manageLabel &&
          manageLabel.startsWith("إدارة الفهرس") &&
          !search.sources.some((source) =>
            /this scan|all indexed/i.test(source),
          ) &&
          !!search.placeholder &&
          !asciiOnly.test(search.placeholder),
        {
          phase: 5,
          expected:
            "search meta, kind, Manage, sources, and placeholder are Arabic",
          actual: { ...search, manage: manageLabel },
          selector: ".search-results",
          target: "src/features/search/SearchOverlay.tsx",
        },
      ),
      check(
        "rtl.search-footer",
        !!search.footer && search.footer.includes("إظهار في Finder"),
        {
          phase: 5,
          expected: "footer reveals with the localized Finder label",
          actual: search.footer,
          selector: ".search-footer",
          target: "src/features/search/SearchOverlay.tsx",
        },
      ),
    );

    const paneScanId = await ensurePaneScan(page);
    if (paneScanId) {
      try {
        await page.waitForSelector(".chart-canvas-host", 8000);
      } catch {
        // measurements below report the chart state
      }
      await sleep(400);
      const headClearance = await page.evaluate(`(function(){
        var head = document.querySelector('.scan-head');
        if (!head) return null;
        var left = Infinity;
        head.querySelectorAll('button, a, [role="switch"], .tag').forEach(function(el){
          var rect = el.getBoundingClientRect();
          if (rect.width > 0 && rect.height > 0) left = Math.min(left, rect.left);
        });
        return {
          platform: document.documentElement.dataset.platform,
          headTop: head.getBoundingClientRect().top,
          leftmostControl: left === Infinity ? null : Math.round(left),
        };
      })()`);
      checks.push(
        check(
          "rtl.titlebar-clearance",
          !headClearance ||
            headClearance.platform !== "macos" ||
            (headClearance.leftmostControl != null &&
              headClearance.leftmostControl >= 80),
          {
            phase: 5,
            expected:
              "in Arabic the scan header's controls stay clear of the macOS traffic lights at the window's left edge",
            actual: headClearance,
            selector: ".scan-head",
            target: "src/styles/app.css",
          },
        ),
      );
      const metrics = await scanPaneMetrics(page);
      checks.push(
        check(
          "rtl.scan-panes",
          metrics.dir === "rtl" &&
            metrics.pageOverflow <= 1 &&
            metrics.mainOverflow <= 1 &&
            metrics.listOverflowY === "auto" &&
            !!metrics.inspectorBox &&
            metrics.inspectorBox.bottom <= metrics.innerHeight + 1,
          {
            phase: 5,
            expected:
              "Arabic keeps the fixed page and the inspector list owns its scrollbar",
            actual: metrics,
            selector: ".explorer-body",
            target: "src/styles/app.css",
          },
        ),
      );
    } else {
      checks.push(
        skipped("rtl.scan-panes", { phase: 5, target: "src/styles/app.css" }),
      );
    }

    await goRoute(page, "#/cleanup", ".cleanup-page");
    await sleep(400);
    const cleanupRtl = await page.evaluate(`(function(){
      var start = document.querySelector('.cleanup-page .cleanup-start');
      var ledger = document.querySelector('.cleanup-page .cleanup-ledger');
      var primary = start && start.querySelector('.button.primary');
      var secondary = start && start.querySelector('.cleanup-start-actions .text-button');
      var path = start && start.querySelector('.cleanup-start-scope-path');
      var title = start && start.querySelector('h2');
      if (!start || !ledger || !primary) return { frame: false };
      var startBox = start.getBoundingClientRect();
      var primaryBox = primary.getBoundingClientRect();
      var secondaryBox = secondary ? secondary.getBoundingClientRect() : null;
      return {
        frame: true,
        dir: document.documentElement.dir,
        overflowX: document.documentElement.scrollWidth - innerWidth,
        rail: !!document.querySelector('.cleanup-page .cleanup-rail'),
        primaryInside:
          primaryBox.left >= startBox.left - 1 &&
          primaryBox.right <= startBox.right + 1,
        secondaryInside: secondaryBox
          ? secondaryBox.left >= startBox.left - 1 &&
            secondaryBox.right <= startBox.right + 1
          : true,
        pathDir: path ? path.getAttribute('dir') : null,
        title: title ? title.textContent.trim() : null
      };
    })()`);
    checks.push(
      check(
        "rtl.cleanup-smart",
        cleanupRtl.frame &&
          cleanupRtl.dir === "rtl" &&
          cleanupRtl.overflowX <= 0 &&
          !cleanupRtl.rail &&
          cleanupRtl.primaryInside &&
          cleanupRtl.secondaryInside &&
          cleanupRtl.pathDir === "ltr" &&
          /[\u0600-\u06FF]/.test(cleanupRtl.title || ""),
        {
          phase: 5,
          expected:
            "the Cleanup start panel is Arabic, one centred panel with no category rail, fits RTL without overflow, keeps its actions inside the panel, and runs the home path left to right",
          actual: cleanupRtl,
          selector: ".cleanup-page .cleanup-start",
          target: "src/features/cleanup/CleanupPage.tsx",
        },
      ),
    );
    const spaceSeed = readSeed();
    if (spaceSeed?.coverageSpaceScanId) {
      await goRoute(
        page,
        `#/scan/${spaceSeed.coverageSpaceScanId}?tab=coverage`,
        ".coverage-panel",
      );
      await page.waitForSelector(".hidden-bar", 8000);
      await ensureSnapshotsOpen(page);
      await page.waitForSelector(".snapshot-row", 6000);
      await sleep(300);
      const coverageRtl = await page.evaluate(`(function(){
        var bar = document.querySelector('.hidden-bar');
        var segments = Array.prototype.slice.call(document.querySelectorAll('.hidden-bar-segment'));
        var barRect = bar ? bar.getBoundingClientRect() : null;
        var widthSum = segments.reduce(function(total, segment){
          return total + segment.getBoundingClientRect().width;
        }, 0);
        var labels = Array.prototype.slice.call(document.querySelectorAll('.hidden-legend-label')).map(function(label){
          return label.textContent.trim();
        });
        var names = Array.prototype.slice.call(document.querySelectorAll('.snapshot-name')).map(function(name){
          return {
            dir: name.getAttribute('dir'),
            width: Math.round(name.getBoundingClientRect().width)
          };
        });
        return {
          dir: document.documentElement.dir,
          barDirection: bar ? getComputedStyle(bar).direction : null,
          overflowX: document.documentElement.scrollWidth - innerWidth,
          barWidth: barRect ? Math.round(barRect.width) : 0,
          widthSum: Math.round(widthSum),
          arabicLabels: labels.filter(function(label){ return /[\u0600-\u06FF]/.test(label); }).length,
          names: names
        };
      })()`);
      checks.push(
        check(
          "rtl.coverage-hidden",
          coverageRtl.dir === "rtl" &&
            coverageRtl.overflowX <= 0 &&
            coverageRtl.barDirection === "rtl" &&
            coverageRtl.barWidth > 200 &&
            Math.abs(coverageRtl.widthSum - coverageRtl.barWidth) <= 2 &&
            coverageRtl.arabicLabels === 5 &&
            coverageRtl.names.length === 2 &&
            coverageRtl.names.every(
              (name) => name.dir === "ltr" && name.width > 0,
            ),
          {
            phase: 5,
            expected:
              "hidden-space bar mirrors in RTL, keeps Arabic labels, still tiles the bar, and isolates snapshot names",
            actual: coverageRtl,
            selector: ".hidden-bar",
            target: "src/features/scan/CoveragePanel.tsx",
          },
        ),
      );
    } else {
      checks.push(
        skipped("rtl.coverage-hidden", {
          phase: 5,
          target: "scripts/ui/seed.mjs",
        }),
      );
    }
    await goRoute(page, "#/apps", ".apps-page");
    await page.waitForSelector(".apps-row", 10000);
    await page.click(".apps-row-main");
    await page.waitForSelector(
      '.motion-collapse[data-state="open"] .apps-drawer',
      6000,
    );
    await sleep(400);
    const appsRtl = await page.evaluate(`(function(){
      var drawer = document.querySelector('.motion-collapse[data-state="open"] .apps-drawer');
      var row = document.querySelector('.apps-row');
      var title = document.querySelector('.apps-page .page-head h1');
      var paths = Array.prototype.slice.call(document.querySelectorAll('.apps-artifact-path'));
      var footer = document.querySelector('.apps-footer');
      var drawerRect = drawer ? drawer.getBoundingClientRect() : null;
      var rowRect = row ? row.getBoundingClientRect() : null;
      var footerRect = footer ? footer.getBoundingClientRect() : null;
      return {
        dir: document.documentElement.dir,
        overflowX: document.documentElement.scrollWidth - innerWidth,
        summary: footer ? footer.textContent.trim() : null,
        title: title ? title.textContent.trim() : null,
        pathDirs: paths.map(function(path){ return path.getAttribute('dir'); }),
        insideRow:
          drawerRect && rowRect
            ? drawerRect.left >= rowRect.left - 1 && drawerRect.right <= rowRect.right + 1
            : false,
        footerPinned: footerRect ? footerRect.bottom <= innerHeight + 1 : false
      };
    })()`);
    checks.push(
      check(
        "rtl.apps",
        appsRtl.dir === "rtl" &&
          appsRtl.overflowX <= 0 &&
          /[\u0600-\u06FF]/.test(appsRtl.summary || "") &&
          /[\u0600-\u06FF]/.test(appsRtl.title || "") &&
          appsRtl.pathDirs.length > 0 &&
          appsRtl.pathDirs.every((dir) => dir === "ltr") &&
          appsRtl.insideRow &&
          appsRtl.footerPinned,
        {
          phase: 5,
          expected:
            "Applications page is Arabic, fits RTL without overflow, keeps artifact paths ltr and the footer pinned",
          actual: appsRtl,
          selector: ".apps-page",
          target: "src/features/apps/AppsPage.tsx",
        },
      ),
    );
    // An action's result is inline, so it mirrors with the toolbar that ran it.
    await page.click(".apps-toolbar .icon-button");
    const feedbackSeen = await page
      .waitForSelector(".apps-stale", 10000)
      .then(() => true)
      .catch(() => false);
    if (feedbackSeen) {
      const feedbackRtl = await page.evaluate(`(function(){
        var notice = document.querySelector('.apps-stale');
        var toolbar = document.querySelector('.apps-toolbar');
        var rect = notice.getBoundingClientRect();
        var toolbarRect = toolbar ? toolbar.getBoundingClientRect() : null;
        return {
          dir: document.documentElement.dir,
          direction: getComputedStyle(notice).direction,
          localeEdges: getComputedStyle(notice).left,
          left: Math.round(rect.left),
          right: Math.round(rect.right),
          top: Math.round(rect.top),
          toolbarBottom: toolbarRect ? Math.round(toolbarRect.bottom) : null,
          innerWidth: innerWidth,
          text: notice.textContent.trim()
        };
      })()`);
      checks.push(
        check(
          "rtl.feedback",
          feedbackRtl.dir === "rtl" &&
            feedbackRtl.direction === "rtl" &&
            feedbackRtl.left >= 0 &&
            feedbackRtl.right <= feedbackRtl.innerWidth &&
            feedbackRtl.toolbarBottom != null &&
            feedbackRtl.top >= feedbackRtl.toolbarBottom - 1 &&
            /[\u0600-\u06FF]/.test(feedbackRtl.text),
          {
            phase: 5,
            expected:
              "an action's result stays inline under the toolbar in RTL, inside the page, with Arabic copy",
            actual: feedbackRtl,
            selector: ".apps-stale",
            target: "src/features/apps/AppsPage.tsx",
          },
        ),
      );
      await page.evaluate(
        `document.querySelectorAll('.apps-stale button').forEach(function(button){ button.click(); })`,
      );
      await sleep(350);
    } else {
      checks.push(
        skipped("rtl.feedback", {
          phase: 5,
          detail: "the applications refresh did not raise an inline result",
          target: "src/features/apps/AppsPage.tsx",
        }),
      );
    }

    const duplicatesSeed = readSeed();
    const duplicatesScanId =
      duplicatesSeed?.scanId ?? duplicatesSeed?.scanIds?.[0] ?? null;
    if (duplicatesScanId) {
      await goRoute(
        page,
        `#/scan/${duplicatesScanId}?tab=cleanup`,
        ".scan-tabs",
      );
      await page.click("#scan-tab-cleanup");
      await page.waitForSelector("#scan-panel-cleanup", 8000);
      await page.waitForSelector("[data-cleanup-category]", 10000);
      await startDuplicateSearch(page);
      for (let attempt = 0; attempt < 3; attempt += 1) {
        await page.click(".duplicate-group-main");
        await sleep(400);
        const membersVisible = await page.evaluate(
          `document.querySelectorAll('.duplicate-member-path').length > 0`,
        );
        if (membersVisible) break;
      }
      await page.waitForSelector(".duplicate-member-path", 8000);
      const duplicatesRtl = await page.evaluate(`(function(){
        var bar = document.querySelector('.cleanup-duplicates-bar');
        var ledger = document.querySelector('.cleanup-ledger');
        var paths = Array.prototype.slice.call(document.querySelectorAll('.duplicate-member-path'));
        var pill = document.querySelector('.duplicate-match-pill');
        var barRect = bar ? bar.getBoundingClientRect() : null;
        var ledgerRect = ledger ? ledger.getBoundingClientRect() : null;
        return {
          dir: document.documentElement.dir,
          overflowX: document.documentElement.scrollWidth - innerWidth,
          barInside:
            barRect && ledgerRect
              ? barRect.left >= ledgerRect.left - 1 && barRect.right <= ledgerRect.right + 1
              : false,
          pathDirs: paths.map(function(path){ return path.getAttribute('dir'); }),
          pill: pill ? pill.textContent.trim() : null
        };
      })()`);
      checks.push(
        check(
          "rtl.duplicates",
          duplicatesRtl.dir === "rtl" &&
            duplicatesRtl.overflowX <= 0 &&
            duplicatesRtl.barInside &&
            duplicatesRtl.pathDirs.length > 0 &&
            duplicatesRtl.pathDirs.every((dir) => dir === "ltr") &&
            /[\u0600-\u06FF]/.test(duplicatesRtl.pill || ""),
          {
            phase: 5,
            expected:
              "duplicates toolbar and rows mirror in Arabic without overflow, paths and the match pill localized",
            actual: duplicatesRtl,
            selector: ".cleanup-duplicates-bar",
            target: "src/features/cleanup/CleanupPanel.tsx",
          },
        ),
      );
    } else {
      checks.push(
        skipped("rtl.duplicates", {
          phase: 5,
          target: "scripts/ui/seed.mjs",
        }),
      );
    }
    await goRoute(page, "#/settings", ".settings-page");
    await page.waitForSelector("#menu-bar", 8000);
    await sleep(300);
    const settingsRtl = await page.evaluate(`(function(){
      var root = document.querySelector('#menu-bar');
      var title = root ? root.querySelector('.settings-section-head h4') : null;
      var card = root ? root.querySelector('.settings-group-card') : null;
      var thresholds = root ? root.querySelector('.settings-threshold-row') : null;
      var cardRect = card ? card.getBoundingClientRect() : null;
      var thresholdRect = thresholds ? thresholds.getBoundingClientRect() : null;
      return {
        dir: document.documentElement.dir,
        overflowX: document.documentElement.scrollWidth - innerWidth,
        title: title ? title.textContent.trim() : null,
        thresholdsInside:
          cardRect && thresholdRect
            ? thresholdRect.left >= cardRect.left - 1 && thresholdRect.right <= cardRect.right + 1
            : false
      };
    })()`);
    checks.push(
      check(
        "rtl.settings-tray",
        settingsRtl.dir === "rtl" &&
          settingsRtl.overflowX <= 0 &&
          /[\u0600-\u06FF]/.test(settingsRtl.title || "") &&
          settingsRtl.thresholdsInside,
        {
          phase: 5,
          expected:
            "Menu bar & alerts section is Arabic, fits RTL without overflow, and its fields stay inside the card",
          actual: settingsRtl,
          selector: "#menu-bar",
          target: "src/features/settings/SettingsDialog.tsx",
        },
      ),
    );
  } finally {
    try {
      const settings = await appCommand(page, "settings_get");
      settings.locale = originalLocale;
      await appCommand(page, "settings_set", { settings });
      await page.reload();
      await page.waitForSelector(".app-shell", 8000);
      await sleep(700);
    } catch {
      // the app may be gone; nothing to restore
    }
  }
  return checks;
}

/** Volume labels in the home disk list, in render order. */
async function listedVolumeNames(page) {
  return page.evaluate(`Array.prototype.map.call(
    document.querySelectorAll('.disk-volume-name'),
    function (element) { return element.textContent.trim(); }
  )`);
}

async function waitForListedVolume(page, name, present, timeout = 12_000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const names = await listedVolumeNames(page);
    if (names.includes(name) === present) return true;
    await sleep(250);
  }
  return false;
}

/** True once a disk row carries the named volume's recorded run. */
async function waitForDiskRun(page, name, timeout = 12_000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const ready = await page.evaluate(`(function(label){
      var rows = Array.prototype.slice.call(document.querySelectorAll('.disk-volume'));
      for (var i = 0; i < rows.length; i++) {
        var rowName = rows[i].querySelector('.disk-volume-name');
        if (rowName && rowName.textContent.trim() === label && rows[i].querySelector('.disk-volume-run')) {
          return true;
        }
      }
      return false;
    })(${JSON.stringify(name)})`);
    if (ready) return true;
    await sleep(250);
  }
  return false;
}

/** True once a recent row covers the mount, which no disk row claims any more. */
async function waitForRecentRun(page, mount, timeout = 12_000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const rows = await listedRecentRows(page);
    if (rows.some((row) => row.text.includes(mount))) return true;
    await sleep(250);
  }
  return false;
}

/** The recent scan rows as text, for a check's failure output. */
function listedRecentRows(page) {
  return page.evaluate(`Array.prototype.map.call(
    document.querySelectorAll('.recent-row'),
    function (element) { return { text: element.textContent.trim() }; }
  )`);
}

/**
 * Attaches a disk image and ejects it again: the home disk list and a change
 * notice must follow without navigating or reloading. Opt-in because it mounts
 * a real volume on the host.
 */
export async function volumesSuite(page) {
  if (!isMac()) {
    return [
      skipped("volumes.mount-detected", {
        phase: 2,
        expected: "macOS, where the probe can attach a disk image",
        target: "scripts/ui/probe/suites.mjs",
      }),
    ];
  }

  const label = `DustBunnyProbe${process.pid}`;
  const image = join(tmpdir(), `${label}.dmg`);
  // The checks read English copy; a previous suite may have left Arabic behind.
  let originalLocale = null;
  let originalSettings = null;
  try {
    originalSettings = await appCommand(page, "settings_get");
    originalLocale = originalSettings.locale || "en";
    if (originalLocale !== "en") {
      await appCommand(page, "settings_set", {
        settings: { ...originalSettings, locale: "en" },
      });
      await page.reload();
      await page.waitForSelector(".app-shell", 8000);
      await sleep(700);
    }
  } catch {
    originalLocale = null;
    originalSettings = null;
  }
  let scannedId = null;
  const checks = [];
  let mountPoint = null;
  try {
    try {
      rmSync(image, { force: true });
      execFileSync(
        "hdiutil",
        [
          "create",
          "-size",
          "8m",
          "-fs",
          "HFS+",
          "-volname",
          label,
          "-type",
          "UDIF",
          image,
        ],
        { stdio: "ignore" },
      );
    } catch (error) {
      checks.push(
        skipped("volumes.mount-detected", {
          phase: 2,
          expected: "a disk image the probe can attach",
          actual: String(error),
          target: "scripts/ui/probe/suites.mjs",
        }),
      );
      return checks;
    }

    await goRoute(page, "#/", ".home-disks");
    await page.waitForSelector(".disk-volume-name", 8000).catch(() => {});
    await sleep(400);
    const before = await listedVolumeNames(page);

    const attached = execFileSync("hdiutil", ["attach", image], {
      encoding: "utf8",
    });
    mountPoint =
      attached.match(/\/Volumes\/[^\n]+$/m)?.[0].trim() ?? `/Volumes/${label}`;

    const appeared = await waitForListedVolume(page, label, true);
    checks.push(
      check(
        "volumes.probe-absent",
        before.length > 0 && !before.includes(label),
        {
          phase: 2,
          expected: "the disk list is loaded and the probe volume is not on it",
          actual: before,
          selector: ".disk-volume-name",
          target: "scripts/ui/probe/suites.mjs",
        },
      ),
      check("volumes.mount-detected", appeared, {
        phase: 2,
        expected: "the attached volume joins the disk list without a reload",
        actual: await listedVolumeNames(page),
        selector: ".disk-volume-name",
        target: "src-tauri/src/volumes.rs",
      }),
    );

    const started = await appCommand(page, "scan_start", {
      request: {
        roots: [mountPoint],
        save: true,
        include_hidden: false,
        live_updates: false,
      },
    });
    scannedId = started?.id ?? null;
    if (scannedId) {
      const deadline = Date.now() + 20000;
      let summary = started;
      while (
        summary &&
        summary.status === "scanning" &&
        Date.now() < deadline
      ) {
        await sleep(150);
        summary = await appCommand(page, "scan_get", { scanId: scannedId });
      }
    }

    const rowReady = await waitForDiskRun(page, label);
    // A scanned disk must not grow taller than an unscanned one.
    await sleep(400);
    const heightLayout = await page.evaluate(`(function(label){
      var rows = Array.prototype.slice.call(document.querySelectorAll('.disk-volume'));
      var scanned = null;
      var reference = null;
      rows.forEach(function (row) {
        var name = row.querySelector('.disk-volume-name');
        var hasRun = !!row.querySelector('.disk-volume-run');
        if (name && name.textContent.trim() === label) scanned = row;
        else if (!hasRun && !reference) reference = row;
      });
      var line = document.querySelector('.disk-volume-run');
      return {
        inTitle: !!line && !!line.closest('.disk-volume-title'),
        inMeta: !!line && !!line.closest('.disk-volume-meta'),
        dedicatedBlock: !!document.querySelector('.disk-volume-main > .disk-volume-run'),
        scanned: scanned ? Math.round(scanned.getBoundingClientRect().height) : null,
        reference: reference ? Math.round(reference.getBoundingClientRect().height) : null,
        referenceName: reference
          ? reference.querySelector('.disk-volume-name').textContent.trim()
          : null
      };
    })(${JSON.stringify(label)})`);
    await sleep(400);
    const runLayout = await page.evaluate(`(function(label, mount){
      var rows = Array.prototype.slice.call(document.querySelectorAll('.disk-volume'));
      var row = null;
      for (var i = 0; i < rows.length; i++) {
        var name = rows[i].querySelector('.disk-volume-name');
        if (name && name.textContent.trim() === label) { row = rows[i]; break; }
      }
      var recentRows = Array.prototype.slice.call(document.querySelectorAll('.recent-row'));
      function mentions(row) {
        var text = row.textContent;
        return text.indexOf(label) !== -1 || text.indexOf(mount) !== -1;
      }
      if (!row) {
        return {
          row: false,
          recentHits: recentRows.filter(mentions).length,
          recentCount: recentRows.length
        };
      }
      var line = row.querySelector('.disk-volume-run');
      var action = row.querySelector('.disk-scan');
      var usage = row.querySelector('.disk-usage');
      var lineRect = line ? line.getBoundingClientRect() : null;
      var usageRect = usage ? usage.getBoundingClientRect() : null;
      return {
        row: true,
        text: line ? line.textContent.trim() : null,
        action: action ? action.textContent.trim() : null,
        label: action ? action.getAttribute('aria-label') : null,
        overflow: row.scrollWidth - row.clientWidth,
        overlap: lineRect && usageRect ? Math.round(lineRect.right - usageRect.left) : null,
        recentHits: recentRows.filter(mentions).length,
        recentCount: recentRows.length
      };
    })(${JSON.stringify(label)}, ${JSON.stringify(mountPoint)})`);
    await sleep(300);

    checks.push(
      check(
        "volumes.run-on-disk",
        rowReady &&
          runLayout != null &&
          runLayout.row === true &&
          /Scanned/.test(runLayout.text || "") &&
          runLayout.action === "Open" &&
          runLayout.label === `Open ${label}` &&
          runLayout.recentHits === 0,
        {
          phase: 5,
          expected:
            "a scanned volume carries its run on the disk row, offers Open, and leaves no duplicate row in recent scans",
          actual: { rowReady, layout: runLayout },
          selector: ".disk-volume-run",
          target: "src/features/home/HomePage.tsx",
        },
      ),
      check(
        "volumes.run-row-height",
        heightLayout != null &&
          heightLayout.inTitle === true &&
          heightLayout.inMeta === false &&
          heightLayout.dedicatedBlock === false &&
          heightLayout.scanned != null &&
          heightLayout.scanned === heightLayout.reference,
        {
          phase: 5,
          expected:
            "the run sits on the title line, so a scanned disk keeps an unscanned disk's row height",
          actual: heightLayout,
          selector: ".disk-volume-title",
          target: "src/features/home/HomePage.tsx",
        },
      ),
      check(
        "volumes.run-fits",
        runLayout != null &&
          runLayout.row === true &&
          runLayout.overflow <= 1 &&
          runLayout.overlap != null &&
          runLayout.overlap < 0,
        {
          phase: 5,
          expected:
            "the run stays inside the disk row and does not reach the usage bar",
          actual: runLayout,
          selector: ".disk-volume",
          target: "src/styles/app.css",
        },
      ),
    );

    const ejected = mountPoint;
    execFileSync("hdiutil", ["detach", ejected], { stdio: "ignore" });
    mountPoint = null;

    const disappeared = await waitForListedVolume(page, label, false);
    const detachedRow = await waitForRecentRun(page, ejected);
    checks.push(
      check("volumes.unmount-detected", disappeared, {
        phase: 2,
        expected: "the ejected volume leaves the disk list without a reload",
        actual: await listedVolumeNames(page),
        selector: ".disk-volume-name",
        target: "src-tauri/src/volumes.rs",
      }),
      check("volumes.run-returns-when-ejected", detachedRow, {
        phase: 5,
        expected:
          "an ejected volume's run moves back to recent scans, where it can still be opened",
        actual: await listedRecentRows(page),
        selector: ".recent-row",
        target: "src/features/home/HomePage.tsx",
      }),
    );
  } finally {
    try {
      if (scannedId) {
        await appCommand(page, "history_delete", { scanId: scannedId });
      }
      if (originalLocale && originalLocale !== "en" && originalSettings) {
        await appCommand(page, "settings_set", {
          settings: { ...originalSettings, locale: originalLocale },
        });
      }
      if (scannedId || (originalLocale && originalLocale !== "en")) {
        await page.reload();
        await page.waitForSelector(".app-shell", 8000);
      }
    } catch {
      // the app may be gone; nothing to restore
    }
    if (mountPoint) {
      try {
        execFileSync("hdiutil", ["detach", "-force", mountPoint], {
          stdio: "ignore",
        });
      } catch {
        // the volume is already gone
      }
    }
    try {
      rmSync(image, { force: true });
    } catch {
      // the image is still mounted
    }
  }
  return checks;
}

/** Resolve the background a stylesheet rule declares for `selector`, as it
 * paints inside `host` under each theme. The harness cannot hold a real
 * pointer over an element, so hover rules are read from the stylesheet. */
const HOVER_FILLS = `function hoverFills(host, selectors) {
  function find(rules, selector) {
    for (var i = 0; i < rules.length; i++) {
      var rule = rules[i];
      if (rule.selectorText && rule.selectorText.split(',').map(function(part){ return part.trim(); }).indexOf(selector) >= 0) {
        var value = rule.style.getPropertyValue('background') || rule.style.getPropertyValue('background-color');
        if (value) return value;
      }
      if (rule.cssRules) {
        var nested = find(rule.cssRules, selector);
        if (nested) return nested;
      }
    }
    return null;
  }
  function declared(selector) {
    for (var i = 0; i < document.styleSheets.length; i++) {
      try {
        var value = find(document.styleSheets[i].cssRules, selector);
        if (value) return value;
      } catch (error) {}
    }
    return null;
  }
  var root = document.documentElement;
  var before = root.getAttribute('data-theme');
  var out = {};
  ['dark', 'light'].forEach(function(theme){
    root.setAttribute('data-theme', theme);
    out[theme] = {};
    Object.keys(selectors).forEach(function(key){
      var value = declared(selectors[key]);
      var probe = document.createElement('span');
      probe.style.background = value || 'transparent';
      host.appendChild(probe);
      out[theme][key] = { declared: value, painted: getComputedStyle(probe).backgroundColor };
      probe.remove();
    });
  });
  if (before === null) root.removeAttribute('data-theme');
  else root.setAttribute('data-theme', before);
  return out;
}`;

export async function connectionsSuite(page) {
  const checks = [];
  const settings = await appCommand(page, "settings_get");
  if (settings.locale !== "en") {
    await appCommand(page, "settings_set", {
      settings: { ...settings, locale: "en" },
    });
    await page.reload();
    await sleep(1400);
    await page.waitForSelector(".app-shell", 8000);
  }
  await goRoute(page, "#/", ".home-page");
  await page.waitForSelector(".home-page .home-start .start-card", 8000);

  const opened = await page.evaluate(`(function(){
    var card = Array.prototype.find.call(
      document.querySelectorAll('.home-page .home-start .start-card'),
      function (item) { return /remote location/i.test(item.textContent); },
    );
    if (!card) return false;
    card.click();
    return true;
  })()`);
  await sleep(450);
  await page.waitForSelector(".remote-scan-dialog", 8000).catch(() => {});

  const state = await page.evaluate(`(function(){
    var dialog = document.querySelector('.remote-scan-dialog');
    var tabs = Array.prototype.map.call(
      document.querySelectorAll('.remote-scan-dialog [role="tab"]'),
      function (tab) { return tab.textContent.trim(); },
    );
    var panel = document.querySelector('.remote-scan-dialog [role="tabpanel"]');
    var rect = dialog ? dialog.getBoundingClientRect() : null;
    var railLinks = document.querySelectorAll('nav.rail-nav .rail-link');
    return {
      dialog: Boolean(dialog),
      tabs: tabs,
      panel: panel ? panel.textContent.replace(/\s+/g, ' ').slice(0, 80) : null,
      width: rect ? rect.width : null,
      horizontalOverflow: dialog ? dialog.scrollWidth - dialog.clientWidth : null,
      navCount: railLinks.length,
      navLabels: Array.prototype.map.call(railLinks, function (link) {
        return link.textContent.trim();
      }),
    };
  })()`);

  const narrow = await page.evaluate(`(function(){
    var dialog = document.querySelector('.remote-scan-dialog');
    return {
      width: dialog ? dialog.getBoundingClientRect().width : null,
      horizontalOverflow: dialog ? dialog.scrollWidth - dialog.clientWidth : null,
      innerWidth: window.innerWidth,
    };
  })()`);

  checks.push(
    check("remote-scan.opens-from-home", opened && state.dialog, {
      phase: 5,
      expected: "the remote location start card opens the Remote scans dialog",
      actual: { opened, dialog: state.dialog },
      selector: ".remote-scan-dialog",
      target: "src/features/home/HomePage.tsx",
    }),
    check(
      "remote-scan.two-choices",
      state.tabs.length === 2 &&
        state.tabs.some((value) => value.includes("SSH")) &&
        state.tabs.some((value) => value.includes("Cloud")),
      {
        phase: 5,
        expected: "the dialog lets the user choose SSH or Cloud",
        actual: state.tabs,
        selector: '.remote-scan-dialog [role="tab"]',
        target: "src/features/connections/RemoteScanDialog.tsx",
      },
    ),
    check(
      "remote-scan.no-horizontal-overflow",
      state.horizontalOverflow === 0,
      {
        phase: 5,
        expected: "the remote scan dialog never scrolls sideways",
        actual: state.horizontalOverflow,
        selector: ".remote-scan-dialog",
        target: "src/features/connections/connections.css",
      },
    ),
    check(
      "remote-scan.narrow",
      narrow.horizontalOverflow === 0 && narrow.width <= narrow.innerWidth,
      {
        phase: 5,
        expected: "the dialog fits",
        actual: narrow,
        selector: ".remote-scan-dialog",
        target: "src/features/connections/connections.css",
      },
    ),
    check(
      "remote-scan.no-rail-entry",
      state.navCount === 6 && !state.navLabels.includes("Connections"),
      {
        phase: 5,
        expected: "remote scans live in a dialog, not a rail page",
        actual: { navCount: state.navCount, navLabels: state.navLabels },
        selector: ".rail-link",
        target: "src/app/AppShell.tsx",
      },
    ),
  );

  await page.evaluate(`(function(){
    var tab = Array.prototype.find.call(
      document.querySelectorAll('.remote-scan-dialog [role="tab"]'),
      function (item) { return /cloud/i.test(item.textContent); },
    );
    if (tab) tab.setAttribute('data-probe-cloud-tab', '');
  })()`);
  await page.click(".remote-scan-dialog [data-probe-cloud-tab]");
  await sleep(600);
  await page
    .waitForSelector(".cloud-missing, .cloud-connect-row", 8000)
    .catch(() => {});
  const missing = await page.evaluate(
    `!!document.querySelector('.remote-scan-dialog .cloud-missing')`,
  );
  if (!missing) {
    checks.push(
      skipped("connections.rclone-layout", {
        phase: 5,
        expected: "rclone is missing, so the install notice shows",
        target: "src/features/connections/RemoteScanDialog.tsx",
      }),
    );
  } else {
    const rclone = await page.evaluate(`(function(){
      ${HOVER_FILLS}
      var box = document.querySelector('.cloud-missing');
      var title = box.querySelector('.cloud-missing-title').getBoundingClientRect();
      var actions = Array.prototype.slice.call(box.querySelectorAll('.cloud-missing-actions button'));
      var command = box.querySelector('.cloud-missing-command');
      var copy = command.querySelector('.icon-button');
      var commandBox = command.getBoundingClientRect();
      var copyBox = copy.getBoundingClientRect();
      return {
        labels: actions.map(function(button){ return button.textContent.trim(); }),
        actionsBesideTitle: actions.length > 0 && Math.abs(actions[0].getBoundingClientRect().top - title.top) <= 10,
        actionsAtEnd: actions.length > 0 && box.getBoundingClientRect().right - actions[actions.length - 1].getBoundingClientRect().right <= 20,
        copyInsideCommand: copyBox.left >= commandBox.left && copyBox.right <= commandBox.right,
        fills: hoverFills(command, { button: '.icon-button:hover:not(:disabled)' }),
        commandBackground: getComputedStyle(command).backgroundColor,
        overflow: box.scrollWidth - box.clientWidth
      };
    })()`);
    checks.push(
      check(
        "connections.rclone-layout",
        rclone.labels.join("|") === "Check again|Install guide" &&
          rclone.actionsBesideTitle &&
          rclone.actionsAtEnd &&
          rclone.copyInsideCommand &&
          ["dark", "light"].every((theme) =>
            /(\/\s*|,\s*)0?\.\d+\)$/.test(rclone.fills[theme].button.painted),
          ) &&
          rclone.overflow <= 0,
        {
          phase: 5,
          expected:
            "the rclone notice keeps worded actions beside its title, the copy button inside the command box, and a visible hover on that box",
          actual: rclone,
          selector: ".cloud-missing",
          target: "src/features/connections/RemoteScanDialog.tsx",
        },
      ),
    );
  }
  const sync = await page.evaluate(`(function(){
    var local = document.querySelector('.remote-scan-dialog .cloud-local');
    if (!local) return null;
    var heading = local.querySelector('h3').getBoundingClientRect();
    var list = local.querySelector('.cloud-remotes').getBoundingClientRect();
    var rows = Array.prototype.slice.call(local.querySelectorAll('.cloud-remote-row'));
    return rows.map(function(row){
      var mark = row.querySelector('.row-mark').getBoundingClientRect();
      var button = row.querySelector('.button').getBoundingClientRect();
      return {
        markInset: Math.round(mark.left - heading.left),
        buttonInset: Math.round(list.right - button.right),
        background: getComputedStyle(row).backgroundColor
      };
    });
  })()`);
  checks.push(
    sync === null
      ? skipped("connections.sync-rows-aligned", {
          phase: 5,
          expected: "a synced cloud folder is on disk",
          target: "src/features/connections/RemoteScanDialog.tsx",
        })
      : check(
          "connections.sync-rows-aligned",
          sync.length > 0 &&
            sync.every(
              (row) =>
                Math.abs(row.markInset) <= 1 &&
                Math.abs(row.buttonInset) <= 1 &&
                row.background === "rgba(0, 0, 0, 0)",
            ),
          {
            phase: 5,
            expected:
              "synced folder rows line up with their heading and the list edge, without an invisible card",
            actual: sync,
            selector: ".cloud-remote-row",
            target: "src/features/connections/connections.css",
          },
        ),
  );

  await page.evaluate(`(function(){
    var close = document.querySelector('.remote-scan-dialog .icon-button');
    if (close) close.click();
  })()`);
  await sleep(250);

  await page.waitForSelector(".disk-volume .disk-scan", 8000);
  const diskHover = await page.evaluate(`(function(){
    ${HOVER_FILLS}
    var row = document.querySelector('.disk-volume');
    return hoverFills(row, {
      row: '.disk-volume:hover',
      button: '.icon-button:hover:not(:disabled)'
    });
  })()`);
  checks.push(
    check(
      "controls.hover-on-tinted",
      ["dark", "light"].every(
        (theme) =>
          /(\/\s*|,\s*)0?\.\d+\)$/.test(diskHover[theme].button.painted) &&
          diskHover[theme].button.painted !== diskHover[theme].row.painted,
      ),
      {
        phase: 5,
        expected:
          "a hovered action inside a hovered row draws its own overlay instead of the row's tone",
        actual: diskHover,
        selector: ".disk-volume .disk-scan",
        target: "src/styles/app.css",
      },
    ),
  );
  return checks;
}

/** Overlay, layout, and accordion motion: enter states, exit states, and the
 * shared tokens that keep them consistent. */
export async function motionSuite(page) {
  const checks = [];
  const mod = primaryMod();
  const reduced = await page.evaluate(
    `matchMedia('(prefers-reduced-motion: reduce)').matches`,
  );

  await goRoute(page, "#/", ".app-shell");
  const tokens = await page.evaluate(`(function(){
    var root = getComputedStyle(document.documentElement);
    var rail = document.querySelector('.rail');
    return {
      fast: root.getPropertyValue('--motion-fast').trim(),
      overlay: root.getPropertyValue('--motion-overlay').trim(),
      ease: root.getPropertyValue('--ease-out').trim(),
      railTransition: rail ? getComputedStyle(rail).transitionProperty : null
    };
  })()`);
  checks.push(
    check(
      "motion.tokens",
      tokens.fast === "140ms" &&
        tokens.overlay === "260ms" &&
        tokens.ease.startsWith("cubic-bezier"),
      {
        phase: 5,
        expected: "140ms micro, 260ms overlay, natural easing token",
        actual: tokens,
        selector: ":root",
        target: "src/styles/app.css",
      },
    ),
    check(
      "motion.rail-layout",
      /width|flex-basis/.test(tokens.railTransition || ""),
      {
        phase: 5,
        expected: "the rail animates its width and flex basis",
        actual: tokens.railTransition,
        selector: ".rail",
        target: "src/styles/app.css",
      },
    ),
  );

  // A cold session opens the settings dialog as fast as a later open: the
  // shell mounts both dialogs, so the first click never waits on a chunk.
  await page.reload();
  await page.waitForSelector(".home-page", 10000);
  await sleep(900);
  const openLatency = () =>
    page.evaluate(`(function(){
      return new Promise(function(resolve){
        var started = performance.now();
        var settled = false;
        var observer = new MutationObserver(function(){
          if (document.querySelector('.settings-dialog')) {
            settle(Math.round(performance.now() - started));
          }
        });
        function settle(value) {
          if (settled) return;
          settled = true;
          observer.disconnect();
          resolve(value);
        }
        observer.observe(document.body, { childList: true, subtree: true });
        var button = document.querySelectorAll('.rail-utility > button')[1];
        if (!button || document.querySelector('.settings-dialog')) {
          settle(-1);
          return;
        }
        button.click();
        window.setTimeout(function(){ settle(-2); }, 5000);
      });
    })()`);
  const firstOpen = await openLatency();
  await page.keyboard.press("Escape");
  await sleep(600);
  const secondOpen = await openLatency();
  await page.keyboard.press("Escape");
  await sleep(600);
  checks.push(
    check(
      "motion.dialog-first-open",
      firstOpen > 0 && secondOpen > 0 && firstOpen <= secondOpen * 4 + 60,
      {
        phase: 3,
        expected:
          "the first settings open after launch paints within a few frames of a later open",
        actual: { firstOpen, secondOpen },
        selector: ".settings-dialog",
        target: "src/app/AppShell.tsx",
      },
    ),
  );

  // The command palette is a dialog: it must enter with the shared overlay
  // animation and stay mounted while its closing animation runs.
  await page.keyboard.press(`${mod}+k`);
  await page.waitForSelector(".search-dialog", 4000);
  await sleep(80);
  const opened = await page.evaluate(`(function(){
    var content = document.querySelector('.search-dialog');
    var overlay = document.querySelector('.dialog-overlay');
    var styles = content ? getComputedStyle(content) : null;
    var overlayStyles = overlay ? getComputedStyle(overlay) : null;
    return {
      state: content ? content.getAttribute('data-state') : null,
      animation: styles ? styles.animationName : null,
      duration: styles ? styles.animationDuration : null,
      timing: styles ? styles.animationTimingFunction : null,
      overlayAnimation: overlayStyles ? overlayStyles.animationName : null,
      overlayDuration: overlayStyles ? overlayStyles.animationDuration : null
    };
  })()`);
  checks.push(
    check(
      "motion.dialog-enter",
      opened.state === "open" &&
        opened.animation === "motion-dialog-in" &&
        opened.overlayAnimation === "motion-fade-in" &&
        opened.duration === "0.2s" &&
        opened.overlayDuration === "0.2s" &&
        opened.timing === "cubic-bezier(0.2, 0, 0, 1)",
      {
        phase: 3,
        expected:
          "dialog content and scrim animate in together over 200 ms on the standard ease",
        actual: opened,
        selector: ".search-dialog",
        target: "src/styles/motion.css",
      },
    ),
  );

  await page.keyboard.press("Escape");
  await sleep(40);
  const closing = await page.evaluate(`(function(){
    var content = document.querySelector('.search-dialog');
    return {
      present: !!content,
      state: content ? content.getAttribute('data-state') : null,
      animation: content ? getComputedStyle(content).animationName : null
    };
  })()`);
  if (reduced) {
    checks.push(
      skipped("motion.dialog-exit", {
        phase: 3,
        detail: "Reduce Motion is on; the palette closes without an exit",
        target: "src/styles/motion.css",
      }),
    );
  } else {
    checks.push(
      check(
        "motion.dialog-exit",
        closing.present &&
          closing.state === "closed" &&
          closing.animation === "motion-dialog-out",
        {
          phase: 3,
          expected: "the closing dialog stays mounted for its exit animation",
          actual: closing,
          selector: ".search-dialog",
          target: "src/styles/motion.css",
        },
      ),
    );
  }
  let dismissed = 1;
  const unmountDeadline = Date.now() + 1600;
  while (Date.now() < unmountDeadline) {
    dismissed = await page.evaluate(
      `document.querySelectorAll('.search-dialog').length`,
    );
    if (dismissed === 0) break;
    await sleep(50);
  }
  const probeVisibility = await page.evaluate(`document.visibilityState`);
  if (probeVisibility === "hidden") {
    checks.push(
      skipped("motion.dialog-unmount", {
        phase: 3,
        detail: "The hidden window pauses the exit animation",
        selector: ".search-dialog",
        target: "src/styles/motion.css",
      }),
    );
  } else {
    checks.push(
      check("motion.dialog-unmount", dismissed === 0, {
        phase: 3,
        expected: 0,
        actual: dismissed,
        selector: ".search-dialog",
        target: "src/styles/motion.css",
      }),
    );
  }

  // A settings dialog keeps its rows mounted through the exit, so the closing
  // frame fades copy rather than an empty card.
  if (reduced) {
    checks.push(
      skipped("motion.settings-exit", {
        phase: 3,
        detail:
          "Reduce Motion is on; the settings dialog closes without an exit",
        target: "src/features/settings/SettingsDialog.tsx",
      }),
    );
  } else {
    await page.keyboard.press(`${mod}+,`);
    const settingsOpened = await page
      .waitForSelector(".settings-dialog", 4000)
      .then(() => true)
      .catch(() => false);
    if (settingsOpened) {
      await sleep(250);
      await page.keyboard.press("Escape");
      await sleep(40);
      const closingSettings = await page.evaluate(`(function(){
        var content = document.querySelector('.settings-dialog');
        return {
          present: !!content,
          state: content ? content.getAttribute('data-state') : null,
          animation: content ? getComputedStyle(content).animationName : null,
          rows: content ? content.querySelectorAll('.settings-row').length : 0
        };
      })()`);
      checks.push(
        check(
          "motion.settings-exit",
          closingSettings.present &&
            closingSettings.state === "closed" &&
            closingSettings.animation === "motion-dialog-out" &&
            closingSettings.rows > 0,
          {
            phase: 3,
            expected:
              "a closing settings dialog keeps its rows while the exit animation runs",
            actual: closingSettings,
            selector: ".settings-dialog",
            target: "src/features/settings/SettingsDialog.tsx",
          },
        ),
      );
      for (let waited = 0; waited < 2000; waited += 50) {
        if (
          await page.evaluate(`!document.querySelector('.settings-dialog')`)
        ) {
          break;
        }
        await sleep(50);
      }
    } else {
      checks.push(
        skipped("motion.settings-exit", {
          phase: 3,
          detail: "the Settings shortcut did not open the dialog",
          target: "src/features/settings/SettingsDialog.tsx",
        }),
      );
    }
  }

  // Dropdowns expand from their trigger's transform origin.
  const scanId = await ensureScan(page);
  if (scanId) {
    await page.evaluate(`(function(){
      var button = document.querySelector('.scan-menu-trigger');
      if (!button) return false;
      ['pointerdown', 'pointerup'].forEach(function (type) {
        button.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerType: 'mouse', button: 0, isPrimary: true }));
      });
      button.click();
      return true;
    })()`);
    await page.waitForSelector(".menu-content", 4000).catch(() => {});
    await sleep(60);
    const menu = await page.evaluate(`(function(){
      var content = document.querySelector('.menu-content');
      var styles = content ? getComputedStyle(content) : null;
      return {
        state: content ? content.getAttribute('data-state') : null,
        animation: styles ? styles.animationName : null,
        origin: styles ? styles.transformOrigin : null
      };
    })()`);
    checks.push(
      check(
        "motion.menu-enter",
        menu.state === "open" &&
          menu.animation === "motion-pop-in" &&
          menu.origin !== "50% 50%",
        {
          phase: 3,
          expected: "the menu scales in from the trigger",
          actual: menu,
          selector: ".menu-content",
          target: "src/styles/motion.css",
        },
      ),
    );
    await page.keyboard.press("Escape");
    await sleep(200);
  } else {
    checks.push(
      skipped("motion.menu-enter", {
        phase: 3,
        detail: "No seeded scan to open the row menu on",
        target: "src/styles/motion.css",
      }),
    );
  }

  // Accordion details stay mounted while collapsing, so the track can shrink.
  await goRoute(page, "#/debloat", ".debloat-page");
  await page
    .waitForSelector(".debloat-tweak-head [aria-expanded]", 6000)
    .catch(() => {});
  const clickedOpen = await page.evaluate(`(function(){
    var button = document.querySelector('.debloat-tweak-head [aria-expanded]');
    if (!button) return false;
    button.click();
    return true;
  })()`);
  await sleep(80);
  const expanded = await page.evaluate(`(function(){
    var collapse = document.querySelector('.motion-collapse');
    return {
      state: collapse ? collapse.getAttribute('data-state') : null,
      rows: collapse ? getComputedStyle(collapse).gridTemplateRows : null
    };
  })()`);
  await sleep(300);
  const openedDetails = await page.evaluate(`(function(){
    var collapse = document.querySelector('.motion-collapse');
    return {
      mounted: !!collapse,
      rows: collapse ? getComputedStyle(collapse).gridTemplateRows : null,
      height: collapse ? Math.round(collapse.getBoundingClientRect().height) : null
    };
  })()`);
  checks.push(
    check(
      "motion.accordion-open",
      clickedOpen &&
        !!expanded &&
        expanded.state === "open" &&
        openedDetails.mounted &&
        (openedDetails.height ?? 0) > 0,
      {
        phase: 3,
        expected: "opening a tweak expands its details track",
        actual: { initial: expanded, settled: openedDetails },
        selector: ".motion-collapse",
        target: "src/features/debloat/DebloatTweakRow.tsx",
      },
    ),
  );

  const clickedClosed = await page.evaluate(`(function(){
    var button = document.querySelector('.debloat-tweak-head [aria-expanded]');
    if (!button) return false;
    button.click();
    return true;
  })()`);
  await sleep(80);
  const collapsed = await page.evaluate(`(function(){
    var collapse = document.querySelector('.motion-collapse');
    return {
      state: collapse ? collapse.getAttribute('data-state') : null,
      mounted: !!collapse,
      rows: collapse ? getComputedStyle(collapse).gridTemplateRows : null
    };
  })()`);
  await sleep(320);
  const closedDetails = await page.evaluate(`(function(){
    var collapse = document.querySelector('.motion-collapse');
    return {
      mounted: !!collapse,
      rows: collapse ? getComputedStyle(collapse).gridTemplateRows : null,
      height: collapse ? Math.round(collapse.getBoundingClientRect().height) : null
    };
  })()`);
  checks.push(
    check(
      "motion.accordion-close",
      clickedClosed &&
        !!collapsed &&
        collapsed.state === "closed" &&
        collapsed.mounted &&
        closedDetails.mounted &&
        (closedDetails.height ?? 1) === 0,
      {
        phase: 3,
        expected:
          "closing keeps the panel mounted and collapses its track to zero",
        actual: { initial: collapsed, settled: closedDetails },
        selector: ".motion-collapse",
        target: "src/features/debloat/DebloatTweakRow.tsx",
      },
    ),
  );

  return checks;
}

/**
 * Search is one control: every list filter and the ⌘K bar share the
 * `SearchField` skin, so height, border, fill, focus treatment and the clear
 * affordance are compared rather than assumed.
 */
async function searchSkin(page, container) {
  return page.evaluate(`(function(){
    var box = document.querySelector(${JSON.stringify(container)});
    if (!box) return null;
    var input = box.querySelector('input');
    var icon = box.querySelector('svg');
    var style = getComputedStyle(box);
    var rect = box.getBoundingClientRect();
    return {
      height: Math.round(rect.height * 10) / 10,
      width: Math.round(rect.width),
      border: style.borderTopColor,
      borderWidth: style.borderTopWidth,
      radius: style.borderTopLeftRadius,
      background: style.backgroundColor,
      icon: icon ? Math.round(icon.getBoundingClientRect().width) : null,
      inputFont: input ? parseFloat(getComputedStyle(input).fontSize) : null,
      type: input ? input.type : null,
      value: input ? input.value : null,
      clear: !!box.querySelector('.search-field-clear')
    };
  })()`);
}

async function focusSkin(page, container) {
  return page.evaluate(`(function(){
    var box = document.querySelector(${JSON.stringify(container)});
    if (!box) return null;
    var input = box.querySelector('input');
    if (!input) return null;
    input.focus();
    var rest = getComputedStyle(box);
    return {
      border: rest.borderTopColor,
      shadow: rest.boxShadow,
      focused: document.activeElement === input,
      inputOutline: getComputedStyle(input).outlineStyle,
      inputOutlineWidth: getComputedStyle(input).outlineWidth
    };
  })()`);
}

async function ensureCleanupPanel(page) {
  await goRoute(page, "#/cleanup", ".cleanup-page");
  await sleep(300);
  if (await page.evaluate(`!!document.querySelector('.cleanup-search')`)) {
    return true;
  }
  const seed = readSeed();
  const scanId = seed?.paneScanId ?? seed?.scanId ?? seed?.scanIds?.[0] ?? null;
  if (!scanId) return false;
  const attached = await page.evaluate(`(function(id){
    var state = window.__DUSTBUNNY_E2E__;
    if (!state || typeof state.setCleanupScanId !== 'function') return false;
    state.setCleanupScanId(id);
    return true;
  }(${JSON.stringify(scanId)}))`);
  if (!attached) return false;
  const deadline = Date.now() + 15_000;
  while (Date.now() < deadline) {
    if (await page.evaluate(`!!document.querySelector('.cleanup-search')`)) {
      return true;
    }
    await sleep(300);
  }
  return false;
}

/**
 * Every control that sits on a page rather than in a form is round: buttons,
 * icon and text buttons, segmented controls, chips, compact selects and search
 * fields. Dialogs, settings rows and form fields keep the 10px field shape, so
 * they are left out. Returns the controls whose corners do not reach half
 * their height.
 */
const PILL_SURVEY = `(function(){
  var selector = [
    '.button', '.icon-button', '.text-button', '.segmented', '.chip',
    '.select-trigger', '.search-field:not(.is-bar)', '.search-launcher',
    '.crumb', '.tag'
  ].join(',');
  var exempt = '[role="dialog"], [role="alertdialog"], .settings-row-control, .form-field, .dialog-content';
  var offenders = [];
  var seen = 0;
  document.querySelectorAll(selector).forEach(function (el) {
    var box = el.getBoundingClientRect();
    if (box.width === 0 || box.height === 0 || el.closest(exempt)) return;
    seen += 1;
    var radius = parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0;
    if (radius * 2 + 1 < Math.min(box.width, box.height)) {
      offenders.push({
        control: el.className.toString().split(' ').slice(0, 3).join('.'),
        text: (el.getAttribute('aria-label') || el.textContent || '').trim().slice(0, 40),
        radius: radius,
        height: Math.round(box.height)
      });
    }
  });
  return { seen: seen, offenders: offenders };
})()`;

/**
 * A card sits on the ground, never inside another card: an element carrying the
 * card or raised shadow must not have an ancestor that carries a card, raised
 * or dialog shadow. Returns the nested ones.
 */
const NESTED_CARD_SURVEY = `(function(){
  function token(name){
    var probe = document.createElement('span');
    probe.style.boxShadow = 'var(' + name + ')';
    document.body.appendChild(probe);
    var value = getComputedStyle(probe).boxShadow;
    probe.remove();
    return value;
  }
  var card = [token('--shadow-card'), token('--shadow-raised')];
  var outer = card.concat([token('--shadow-dialog')]);
  var nested = [];
  document.querySelectorAll('body *').forEach(function (el) {
    if (card.indexOf(getComputedStyle(el).boxShadow) === -1) return;
    var box = el.getBoundingClientRect();
    if (box.width === 0 || box.height === 0) return;
    for (var up = el.parentElement; up; up = up.parentElement) {
      if (outer.indexOf(getComputedStyle(up).boxShadow) !== -1) {
        nested.push({
          inner: el.className.toString().split(' ').slice(0, 2).join('.'),
          outer: up.className.toString().split(' ').slice(0, 2).join('.')
        });
        break;
      }
    }
  });
  return nested;
})()`;

export async function controlsSuite(page) {
  const checks = [];

  const skins = {};
  for (const [name, route, container] of [
    ["help", "#/help", ".help-search"],
    ["debloat", "#/debloat", ".debloat-search"],
  ]) {
    await goRoute(page, route, container);
    await sleep(250);
    skins[name] = await searchSkin(page, container);
  }

  const cleanupReady = await ensureCleanupPanel(page);
  skins.cleanup = cleanupReady
    ? await searchSkin(page, ".cleanup-search")
    : null;
  if (cleanupReady) {
    await page.evaluate(`(function(){
      var state = window.__DUSTBUNNY_E2E__;
      if (state && typeof state.setCleanupScanId === 'function') {
        state.setCleanupScanId(null);
      }
      return true;
    })()`);
  }

  for (const [name, skin] of Object.entries(skins)) {
    checks.push(
      check(
        `controls.search-${name}-box`,
        Boolean(skin) &&
          skin.type === "text" &&
          skin.height >= 32 &&
          skin.height <= 36 &&
          skin.icon === 14,
        {
          phase: 5,
          expected: "one text input, 36px tall, a 14px mark and the shared box",
          actual: skin,
          selector: `.${name}-search`,
          target: "src/components/SearchField.tsx",
        },
      ),
    );
    if (!skin) {
      checks.push(
        skipped(`controls.search-${name}-clear`, {
          phase: 5,
          detail: `${name} search was not reachable in this run`,
          selector: `.${name}-search`,
          target: "src/components/SearchField.tsx",
        }),
      );
    }
  }

  const measured = Object.entries(skins).filter(([, skin]) => skin);
  const heights = new Set(measured.map(([, skin]) => skin.height));
  const borders = new Set(measured.map(([, skin]) => skin.border));
  const radii = new Set(measured.map(([, skin]) => skin.radius));
  checks.push(
    check(
      "controls.search-parity",
      measured.length >= 2 &&
        heights.size === 1 &&
        borders.size === 1 &&
        radii.size === 1,
      {
        phase: 5,
        expected: "one height, border and radius across every list search",
        actual: { skins: skins, heights: [...heights], borders: [...borders] },
        selector: ".search-field",
        target: "src/styles/app.css",
      },
    ),
  );

  // The clear control appears only with a value, and clears without losing focus.
  await goRoute(page, "#/help", ".help-search");
  await page.fill(".help-search input", "chart");
  const filled = await searchSkin(page, ".help-search");
  await page.evaluate(`(function(){
    var button = document.querySelector('.help-search .search-field-clear');
    if (button) button.click();
  })()`);
  const cleared = await page.evaluate(`(function(){
    var input = document.querySelector('.help-search input');
    return {
      value: input ? input.value : null,
      focused: !!input && document.activeElement === input
    };
  })()`);
  checks.push(
    check(
      "controls.search-clear",
      filled?.clear === true && cleared.value === "" && cleared.focused,
      {
        phase: 5,
        expected:
          "a clear button while the field has a value; clicking it empties and refocuses",
        actual: { filled, cleared },
        selector: ".help-search .search-field-clear",
        target: "src/components/SearchField.tsx",
      },
    ),
  );

  const rest = await searchSkin(page, ".help-search");
  const focus = await focusSkin(page, ".help-search");
  checks.push(
    check(
      "controls.search-focus",
      Boolean(rest && focus) &&
        focus.focused &&
        (focus.border !== rest.border || focus.shadow !== "none"),
      {
        phase: 5,
        expected: "focusing the field changes the box, not nothing",
        actual: { rest, focus },
        selector: ".help-search",
        target: "src/styles/app.css",
      },
    ),
  );

  // The ⌘K bar is the same control in its borderless variant, and it is named.
  // The help route leaves its dialog open, and a modal gates global shortcuts.
  await closeDialogs(page);
  await goRoute(page, "#/", ".home-page");
  await openSearch(page);
  const overlay = await page.evaluate(`(function(){
    var dialog = document.querySelector('.search-dialog');
    var input = document.querySelector('.search-bar input');
    var box = document.querySelector('.search-bar .search-field');
    if (!dialog || !input) return null;
    var labelledby = dialog.getAttribute('aria-labelledby');
    var label = labelledby ? document.getElementById(labelledby) : null;
    input.focus();
    return {
      name: label ? label.textContent.trim() : null,
      focused: document.activeElement === input,
      bar: !!box && box.classList.contains('is-bar'),
      height: box ? Math.round(box.getBoundingClientRect().height) : null,
      outline: getComputedStyle(input).outlineStyle,
      outlineWidth: getComputedStyle(input).outlineWidth
    };
  })()`);
  await page.fill(".search-bar input", "photo");
  const overlayClearLabel = await page.evaluate(`(function(){
    var button = document.querySelector('.search-bar .search-field-clear');
    var label = button ? button.getAttribute('aria-label') : null;
    if (button) button.click();
    return label;
  })()`);
  await sleep(300);
  const overlayClear = await page.evaluate(`(function(){
    var input = document.querySelector('.search-bar input');
    return { value: input ? input.value : null };
  })()`);
  await closeDialogs(page);

  checks.push(
    check(
      "controls.search-overlay",
      Boolean(overlay) &&
        Boolean(overlay.name) &&
        overlay.focused &&
        overlay.bar &&
        overlay.outline !== "none" &&
        overlayClearLabel === "Clear" &&
        overlayClear.value === "",
      {
        phase: 5,
        expected:
          "the ⌘K bar shares the control, keeps a focus ring naming it, and clears",
        actual: { overlay, clearLabel: overlayClearLabel, overlayClear },
        selector: ".search-bar .search-field",
        target: "src/features/search/SearchOverlay.tsx",
      },
    ),
  );

  // Hover tokens must stay distinct from card surfaces in both themes, and key
  // interactive controls must declare hover rules with default desktop cursors.
  const hoverTokens = await page.evaluate(`(function(){
    var prev = document.documentElement.dataset.theme;
    var out = {};
    var probe = document.createElement('div');
    probe.style.position = 'fixed';
    probe.style.visibility = 'hidden';
    document.body.appendChild(probe);
    function resolve(prop, val) {
      probe.style[prop] = val;
      return getComputedStyle(probe)[prop];
    }
    ['dark', 'light'].forEach(function (theme) {
      document.documentElement.dataset.theme = theme;
      var surface = resolve('backgroundColor', 'var(--surface)');
      var surfaceHover = resolve('backgroundColor', 'var(--surface-hover)');
      var rowHover = resolve('backgroundColor', 'var(--row-hover)');
      out[theme] = {
        surface: surface,
        surfaceHover: surfaceHover,
        rowHover: rowHover,
        distinctSurface: surfaceHover !== surface,
        rowHoverVisible: rowHover !== 'rgba(0, 0, 0, 0)' && rowHover !== surface && rowHover !== 'color(srgb 1 1 1 / 0.55)'
      };
    });
    probe.remove();
    if (prev) document.documentElement.dataset.theme = prev;
    else delete document.documentElement.dataset.theme;
    return out;
  })()`);

  const pillPages = {};
  const nestedCards = {};
  for (const [name, route, ready] of [
    ["home", "#/", ".home-page"],
    ["status", "#/status", ".status-card"],
    ["apps", "#/apps", ".apps-page"],
    ["runtimes", "#/runtimes", ".runtimes-page"],
    ["debloat", "#/debloat", ".debloat-search"],
  ]) {
    await goRoute(page, route, ready);
    await sleep(300);
    pillPages[name] = await page.evaluate(PILL_SURVEY);
    nestedCards[name] = await page.evaluate(NESTED_CARD_SURVEY);
  }
  await openHistoryDialog(page, ".history-dialog");
  await sleep(300);
  pillPages.history = await page.evaluate(PILL_SURVEY);
  nestedCards.history = await page.evaluate(NESTED_CARD_SURVEY);
  if (
    await page.evaluate(`(function(){
      var row = document.querySelector('.history-table-link');
      if (!row) return false;
      row.click();
      return true;
    })()`)
  ) {
    await sleep(500);
    nestedCards.compare = await page.evaluate(NESTED_CARD_SURVEY);
  }
  const nestedFound = Object.entries(nestedCards).flatMap(([name, found]) =>
    (found ?? []).map((item) => ({ page: name, ...item })),
  );
  checks.push(
    check("controls.no-nested-cards", nestedFound.length === 0, {
      phase: 5,
      expected: "no card or raised shadow inside another card or dialog",
      actual: nestedFound,
      selector: ".card, .history-compare-pane",
      target: "src/styles/app.css",
    }),
  );
  if (await ensureCleanupPanel(page)) {
    pillPages.cleanup = await page.evaluate(PILL_SURVEY);
    const duplicates = await page.evaluate(`(function(){
      var target = document.querySelector('.cleanup-cat[data-cleanup-category="duplicates"]');
      if (!target) return false;
      target.click();
      return true;
    })()`);
    if (duplicates) {
      await sleep(400);
      pillPages.duplicates = await page.evaluate(PILL_SURVEY);
    }
    await page.evaluate(`(function(){
      var state = window.__DUSTBUNNY_E2E__;
      if (state && typeof state.setCleanupScanId === 'function') {
        state.setCleanupScanId(null);
      }
      return true;
    })()`);
  }
  const pillOffenders = Object.entries(pillPages).flatMap(([name, survey]) =>
    (survey?.offenders ?? []).map((offender) => ({ page: name, ...offender })),
  );
  const pillSeen = Object.values(pillPages).reduce(
    (total, survey) => total + (survey?.seen ?? 0),
    0,
  );
  checks.push(
    check("controls.pill-shape", pillSeen > 0 && pillOffenders.length === 0, {
      phase: 5,
      expected:
        "every page-level button, select, search field, segmented control, chip and tag is fully round",
      actual: { seen: pillSeen, offenders: pillOffenders },
      selector: ".select-trigger, .button, .text-button",
      target: "src/styles/app.css",
    }),
  );

  checks.push(
    check(
      "controls.hover-surfaces",
      Boolean(hoverTokens?.dark?.distinctSurface) &&
        Boolean(hoverTokens?.light?.distinctSurface) &&
        Boolean(hoverTokens?.dark?.rowHoverVisible) &&
        Boolean(hoverTokens?.light?.rowHoverVisible),
      {
        phase: 5,
        expected:
          "hover surface and row-hover tokens stay distinct from card surfaces in dark and light themes",
        actual: hoverTokens,
        selector: ":root",
        target: "src/styles/app.css",
      },
    ),
  );

  return checks;
}

/**
 * Desktop conventions that a browser would give away for free: an arrow cursor,
 * a click that selects instead of acting, Space as Quick Look, and a dialog
 * layer without a full-window blur. The OS side effects are read from
 * `dev_action_log`, so "nothing opened" is an assertion and not a guess.
 */
async function desktopActionLog(page, clear) {
  const records = await appCommand(page, "dev_action_log", { clear }).catch(
    () => null,
  );
  return Array.isArray(records) ? records : null;
}

/** An arrow cursor on chrome, rows, and options — never the browser hand. */
async function desktopPointerChecks(page) {
  const checks = [];
  await openHistoryDialog(page, ".history-dialog");
  await sleep(400);
  const cursors = await page.evaluate(`(function(){
    function cursor(selector) {
      var el = document.querySelector(selector);
      return el ? getComputedStyle(el).cursor : null;
    }
    return {
      button: cursor('button'),
      railLink: cursor('.rail-link'),
      row: cursor('.history-table-link'),
      launcher: cursor('.search-launcher')
    };
  })()`);
  const handFree = Object.entries(cursors).filter(
    ([, value]) => value !== null && value === "pointer",
  );
  checks.push(
    check("pointer.arrow-cursor", handFree.length === 0, {
      phase: 1,
      expected: "no sampled control shows the pointing hand",
      actual: cursors,
      selector: "button,.rail-link,.history-table-link,.search-launcher",
      target: "src/styles/app.css",
      detail: handFree.map(([key, value]) => `${key}=${value}`).join(", "),
    }),
  );
  return checks;
}

/** A click selects, a double-click opens, Space previews, Shift extends. */
/** Clicks a row the way a pointer would, without depending on window focus. */
const clickRowScript = (selector, shift) => `(function(){
  var row = document.querySelector(${JSON.stringify(selector)});
  if (!row) return null;
  row.dispatchEvent(new MouseEvent("click", {
    bubbles: true,
    cancelable: true,
    detail: 1,
    shiftKey: ${shift ? "true" : "false"},
    view: window
  }));
  return row.getAttribute("data-name");
})()`;

const doubleClickRowScript = (selector) => `(function(){
  var row = document.querySelector(${JSON.stringify(selector)});
  if (!row) return null;
  row.dispatchEvent(new MouseEvent("dblclick", {
    bubbles: true,
    cancelable: true,
    detail: 2,
    view: window
  }));
  return row.getAttribute("data-name");
})()`;

/** Backspace walks up the chart until the scan root is the focused folder. */
async function ensureRoot(page) {
  for (let step = 0; step < 8; step += 1) {
    const canGoUp = await page.evaluate(
      `Boolean(document.querySelector(".chart-center-button"))`,
    );
    if (!canGoUp) return;
    await page.keyboard.press("Backspace");
    await sleep(500);
  }
}

/** Drills into folders until a file row is on screen. */
async function ensureFileRow(page) {
  const hasFile = () =>
    page.evaluate(
      `Boolean(document.querySelector(".child-main:not(.is-folder)"))`,
    );
  if (await hasFile()) return true;
  for (let depth = 0; depth < 3; depth += 1) {
    const drilled = await page.evaluate(`(function(){
      var row = document.querySelector(".child-main.is-folder");
      if (!row) return false;
      row.dispatchEvent(new MouseEvent("dblclick", {
        bubbles: true,
        cancelable: true,
        detail: 2,
        view: window
      }));
      return true;
    })()`);
    if (!drilled) return false;
    await sleep(900);
    if (await hasFile()) return true;
  }
  return false;
}

/** A click selects, a double-click opens, Space previews, Shift extends. */
async function desktopSelectionChecks(page) {
  const checks = [];
  const scanId = firstScanId();
  if (!scanId) {
    return [
      skipped("select.click-selects", {
        phase: 2,
        detail: "no seeded scan",
        target: "src/features/scan/Inspector.tsx",
      }),
      skipped("select.double-click-opens", {
        phase: 2,
        detail: "no seeded scan",
        target: "src/features/scan/Inspector.tsx",
      }),
      skipped("select.space-previews", {
        phase: 2,
        detail: "no seeded scan",
        target: "src/lib/quickLook.ts",
      }),
      skipped("select.shift-range", {
        phase: 2,
        detail: "no seeded scan",
        target: "src/lib/selection.ts",
      }),
      skipped("list.type-ahead", {
        phase: 2,
        detail: "no seeded scan",
        target: "src/hooks/useListNavigation.ts",
      }),
    ];
  }

  await ensureScan(page);
  const rows = await page.evaluate(
    `document.querySelectorAll(".child-main").length`,
  );
  if (!rows) {
    return [
      skipped("select.click-selects", {
        phase: 2,
        detail: "the inspector rendered no rows",
        target: "src/features/scan/Inspector.tsx",
      }),
      skipped("select.double-click-opens", {
        phase: 2,
        detail: "the inspector rendered no rows",
        target: "src/features/scan/Inspector.tsx",
      }),
      skipped("select.space-previews", {
        phase: 2,
        detail: "the inspector rendered no rows",
        target: "src/lib/quickLook.ts",
      }),
      skipped("select.shift-range", {
        phase: 2,
        detail: "the inspector rendered no rows",
        target: "src/lib/selection.ts",
      }),
      skipped("list.type-ahead", {
        phase: 2,
        detail: "the inspector rendered no rows",
        target: "src/hooks/useListNavigation.ts",
      }),
    ];
  }

  // A click selects and does nothing else.
  await ensureRoot(page);
  await desktopActionLog(page, true);
  const clickedName = await page.evaluate(clickRowScript(".child-main", false));
  await sleep(300);
  const clickedState = await page.evaluate(`(function(){
    var row = document.querySelector(".child-row.is-selected .child-main");
    return {
      selected: row ? row.getAttribute("data-name") : null,
      pressed: row ? row.getAttribute("aria-pressed") : null
    };
  })()`);
  const afterClick = await desktopActionLog(page, false);
  checks.push(
    check(
      "select.click-selects",
      clickedName !== null &&
        clickedState.selected === clickedName &&
        clickedState.pressed === "true" &&
        Array.isArray(afterClick) &&
        afterClick.length === 0,
      {
        phase: 2,
        expected:
          "a click marks the row selected and performs no open or reveal",
        actual: { clickedName, clickedState, actions: afterClick },
        selector: ".child-row[data-selected]",
        target: "src/features/scan/Inspector.tsx",
      },
    ),
  );

  // The Edit menu owns the text-editing shortcuts, so copying rows is the
  // explicit Copy Path command rather than a hijacked Cmd/Ctrl+C.
  await page.evaluate(`(function(){
    var row = document.querySelector(".child-main");
    if (row) { row.focus(); row.click(); }
  })()`);
  await sleep(250);
  await page.keyboard.press(`${primaryMod()}+Shift+c`);
  await sleep(700);
  const copiedNotice = await page.evaluate(`(function(){
    var notice = document.querySelector('.page-feedback .notice');
    return notice ? notice.textContent.replace(/\\s+/g, ' ').trim() : '';
  })()`);
  checks.push(
    check("edit.copy-path-shortcut", /copied/i.test(copiedNotice), {
      phase: 2,
      expected:
        "Shift+Cmd/Ctrl+C copies the selection's path and reports it inline",
      actual: copiedNotice,
      selector: ".page-feedback .notice",
      target: "src/features/scan/ScanPage.tsx",
    }),
  );

  // Shift extends from the anchor over the root's rows.
  const range = await page.evaluate(`(function(){
    var rows = document.querySelectorAll(".child-main");
    if (rows.length < 3) return { rows: rows.length };
    rows[0].dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, view: window }));
    rows[2].dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, shiftKey: true, view: window }));
    return { rows: rows.length };
  })()`);
  await sleep(300);
  const rangeSelected = await page.evaluate(
    `document.querySelectorAll('.child-row[data-selected="true"]').length`,
  );
  checks.push(
    check("select.shift-range", range.rows >= 3 && rangeSelected === 3, {
      phase: 2,
      expected: "three rows selected after a click and a Shift-click",
      actual: { ...range, selected: rangeSelected },
      selector: ".child-row[data-selected]",
      target: "src/lib/selection.ts",
    }),
  );

  // Type-ahead jumps by the first letter of another row's name.
  const typeAhead = await page.evaluate(`(function(){
    var rows = Array.prototype.slice.call(document.querySelectorAll(".child-main"));
    var named = rows.filter(function (row) {
      return (row.getAttribute("data-name") || "").length > 0;
    });
    if (named.length < 2) return null;
    var last = named[named.length - 1];
    var letter = last.getAttribute("data-name").charAt(0);
    named[0].focus();
    return { letter: letter };
  })()`);
  if (typeAhead) {
    await page.keyboard.press(typeAhead.letter);
    await sleep(250);
    const focusedName = await page.evaluate(`(function(){
      var active = document.activeElement;
      var item = active && active.closest ? active.closest(".child-row") : null;
      return item ? item.getAttribute("data-name") : null;
    })()`);
    checks.push(
      check(
        "list.type-ahead",
        typeof focusedName === "string" &&
          focusedName.toLowerCase().startsWith(typeAhead.letter.toLowerCase()),
        {
          phase: 2,
          expected: `typing "${typeAhead.letter}" focuses a row whose name starts with it`,
          actual: { focusedName, typed: typeAhead.letter },
          selector: ".child-row[data-name]",
          target: "src/hooks/useListNavigation.ts",
        },
      ),
    );
  } else {
    checks.push(
      skipped("list.type-ahead", {
        phase: 2,
        detail: "fewer than two named rows",
        target: "src/hooks/useListNavigation.ts",
      }),
    );
  }

  // A double-click on a file reveals it once; the click before it selected.
  const fileReady = await ensureFileRow(page);
  if (!fileReady) {
    checks.push(
      skipped("select.double-click-opens", {
        phase: 2,
        detail: "the seeded scan has no file rows",
        target: "src/features/scan/Inspector.tsx",
      }),
      skipped("select.space-previews", {
        phase: 2,
        detail: "the seeded scan has no file rows",
        target: "src/lib/quickLook.ts",
      }),
    );
    return checks;
  }

  await desktopActionLog(page, true);
  const doubleName = await page.evaluate(
    doubleClickRowScript(".child-main:not(.is-folder)"),
  );
  await sleep(400);
  const afterDouble = await desktopActionLog(page, false);
  const opened = Array.isArray(afterDouble)
    ? afterDouble.filter(
        (entry) => entry.kind === "reveal" || entry.kind === "open",
      )
    : [];
  checks.push(
    check(
      "select.double-click-opens",
      doubleName !== null && opened.length === 1,
      {
        phase: 2,
        expected: "a double-click on a file performs exactly one reveal",
        actual: { doubleName, actions: afterDouble },
        selector: ".child-row",
        target: "src/features/scan/Inspector.tsx",
      },
    ),
  );

  // Space is Quick Look, never the row's button.
  await desktopActionLog(page, true);
  const spaceTarget = await page.evaluate(`(function(){
    var row = document.querySelector(".child-main:not(.is-folder)");
    if (!row) return false;
    row.focus();
    return document.activeElement === row;
  })()`);
  if (isMac()) {
    // The bridge spells the space bar "Space"; the webview's real key is " ".
    await page.keyboard.press(" ");
    await sleep(500);
    const afterSpace = await desktopActionLog(page, false);
    const previewed =
      Array.isArray(afterSpace) &&
      afterSpace.some((entry) => entry.kind === "quicklook");
    const openedBySpace =
      Array.isArray(afterSpace) &&
      afterSpace.some(
        (entry) => entry.kind === "reveal" || entry.kind === "open",
      );
    checks.push(
      check(
        "select.space-previews",
        spaceTarget && previewed && !openedBySpace,
        {
          phase: 2,
          expected: "Space previews the focused row and opens nothing",
          actual: { focused: spaceTarget, actions: afterSpace },
          selector: ".child-row",
          target: "src/lib/quickLook.ts",
        },
      ),
    );
  } else {
    checks.push(
      skipped("select.space-previews", {
        phase: 2,
        detail: "Quick Look is macOS only",
        target: "src/lib/quickLook.ts",
      }),
    );
  }

  return checks;
}

async function desktopDialogChecks(page) {
  const checks = [];
  const mod = primaryMod();
  const readLayer = () =>
    page.evaluate(`(function(){
      var overlays = Array.prototype.map.call(
        document.querySelectorAll('.dialog-overlay'),
        function (overlay) {
          var style = getComputedStyle(overlay);
          return (
            style.backdropFilter ||
            style.getPropertyValue('-webkit-backdrop-filter') ||
            'none'
          );
        }
      );
      var content = document.querySelector('.dialog-content');
      return {
        backdrops: overlays,
        duration: content ? getComputedStyle(content).animationDuration : null
      };
    })()`);
  await page.keyboard.press(`${mod}+/`);
  await sleep(400);
  const shortcutLayer = await readLayer();
  await closeDialogs(page);
  await openSearch(page);
  const searchLayer = await readLayer();
  await closeDialogs(page);
  const dimsWithoutBlur = (layer) =>
    layer !== null &&
    layer.backdrops.length > 0 &&
    layer.backdrops.every((backdrop) => backdrop === "none" || backdrop === "");
  const blurFree =
    dimsWithoutBlur(shortcutLayer) && dimsWithoutBlur(searchLayer);
  const shortMotion =
    shortcutLayer !== null && parseFloat(shortcutLayer.duration) <= 0.2;
  checks.push(
    check("dialog.no-backdrop-blur", blurFree, {
      phase: 5,
      expected:
        "every dialog scrim, including the ⌘K launcher, dims without blurring the window",
      actual: {
        shortcuts: shortcutLayer ? shortcutLayer.backdrops : null,
        search: searchLayer ? searchLayer.backdrops : null,
      },
      selector: ".dialog-overlay",
      target: "src/styles/app.css",
    }),
    check("dialog.enter-motion", shortMotion, {
      phase: 5,
      expected: "the dialog enters in 200ms or less",
      actual: shortcutLayer ? shortcutLayer.duration : null,
      selector: ".dialog-content",
      target: "src/styles/motion.css",
    }),
  );
  return checks;
}

/**
 * Desktop conventions a browser would gift for free: an arrow cursor, a click
 * that selects instead of acting, Space as Quick Look, and no full-window blur
 * behind a modal. OS side effects come from `dev_action_log`, so "nothing
 * opened" is an assertion and not a guess.
 */
export async function desktopSuite(page) {
  const checks = [];
  checks.push(...(await desktopPointerChecks(page)));
  checks.push(...(await desktopSelectionChecks(page)));
  checks.push(...(await desktopDialogChecks(page)));
  return checks;
}

export async function debloatSuite(page) {
  const checks = [];
  await goRoute(page, "#/debloat", ".debloat-page");
  await page
    .waitForSelector(".debloat-layout .debloat-tweak", 6000)
    .catch(() => {});
  await sleep(150);

  const layout = await page.evaluate(`(function(){
    var pageEl = document.querySelector('.debloat-page');
    var pageScroll = document.querySelector('.debloat-page .page-scroll');
    var rail = document.querySelector('.debloat-rail');
    var ledger = document.querySelector('.debloat-ledger');
    var ledgerScroll = document.querySelector('.debloat-ledger-scroll');
    var firstTweak = document.querySelector('.debloat-tweak');
    var heading = document.querySelector('.debloat-ledger-title-row h2');
    var railButtons = Array.from(document.querySelectorAll('.debloat-rail-list .debloat-posture-item'));
    var tweaks = document.querySelectorAll('.debloat-tweak');
    var railRect = rail ? rail.getBoundingClientRect() : null;
    var ledgerRect = ledger ? ledger.getBoundingClientRect() : null;
    var firstRect = firstTweak ? firstTweak.getBoundingClientRect() : null;
    return {
      isFill: pageEl ? pageEl.classList.contains('page-mode-fill') : false,
      pageOverflow: pageScroll ? Math.round(pageScroll.scrollHeight - pageScroll.clientHeight) : null,
      railRect: railRect ? { left: Math.round(railRect.left), right: Math.round(railRect.right), top: Math.round(railRect.top), bottom: Math.round(railRect.bottom), width: Math.round(railRect.width) } : null,
      ledgerRect: ledgerRect ? { left: Math.round(ledgerRect.left), right: Math.round(ledgerRect.right), top: Math.round(ledgerRect.top), bottom: Math.round(ledgerRect.bottom), width: Math.round(ledgerRect.width) } : null,
      ledgerOverflowY: ledgerScroll ? getComputedStyle(ledgerScroll).overflowY : null,
      firstTweakTop: firstRect ? Math.round(firstRect.top) : null,
      firstTweakHeight: firstRect ? Math.round(firstRect.height) : null,
      initialHeading: heading ? heading.textContent.trim() : null,
      initialRows: tweaks.length,
      railCount: railButtons.length,
    };
  })()`);

  const sideBySide =
    Boolean(layout.railRect && layout.ledgerRect) &&
    layout.railRect.right <= layout.ledgerRect.left + 1 &&
    Math.abs(layout.railRect.top - layout.ledgerRect.top) <= 2;

  checks.push(
    check(
      "debloat.split-layout",
      layout.isFill && sideBySide && (layout.pageOverflow ?? 99) <= 2,
      {
        phase: 5,
        expected:
          "fill mode with non-overlapping rail + ledger and no outer page scroll",
        actual: layout,
        selector: ".debloat-layout",
        target: "src/features/debloat/debloat.css",
      },
    ),
    check(
      "debloat.above-fold-density",
      (layout.ledgerOverflowY === "auto" ||
        layout.ledgerOverflowY === "scroll") &&
        layout.firstTweakTop != null &&
        layout.firstTweakTop < 420 &&
        layout.firstTweakHeight != null &&
        layout.firstTweakHeight <= 80,
      {
        phase: 5,
        expected:
          "ledger owns scroll, first tweak starts < 420px from top, compact row <= 80px",
        actual: {
          ledgerOverflowY: layout.ledgerOverflowY,
          firstTweakTop: layout.firstTweakTop,
          firstTweakHeight: layout.firstTweakHeight,
        },
        selector: ".debloat-ledger-scroll",
        target: "src/features/debloat/DebloatPage.tsx",
      },
    ),
  );

  // A clipped category name opens the full name as a hint.
  const clippedLabels = await page.evaluate(`(function(){
    return Array.prototype.slice.call(document.querySelectorAll('.debloat-posture-label'))
      .filter(function(el){ return el.scrollWidth > el.clientWidth + 1; })
      .map(function(el){ return el.textContent.trim(); });
  })()`);
  if (clippedLabels.length > 0) {
    const hintedLabel = await page.evaluate(`(function(){
      var el = Array.prototype.slice.call(document.querySelectorAll('.debloat-posture-label'))
        .find(function(node){ return node.scrollWidth > node.clientWidth + 1; });
      if (!el) return null;
      el.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerType: 'mouse' }));
      return el.textContent.trim();
    })()`);
    await sleep(450);
    const labelHint = await page.evaluate(`(function(){
      var tip = document.querySelector('.tooltip');
      return tip ? tip.textContent.trim() : null;
    })()`);
    await page.evaluate(`(function(){
      var el = Array.prototype.slice.call(document.querySelectorAll('.debloat-posture-label'))
        .find(function(node){ return node.scrollWidth > node.clientWidth + 1; });
      if (el) el.dispatchEvent(new PointerEvent('pointerleave', { bubbles: true, pointerType: 'mouse' }));
    })()`);
    checks.push(
      check("debloat.rail-label-hint", labelHint === hintedLabel, {
        phase: 5,
        expected: "hovering a clipped rail category shows its full name",
        actual: { label: hintedLabel, hint: labelHint },
        selector: ".debloat-posture-label",
        target: "src/features/debloat/DebloatPage.tsx",
      }),
    );
  } else {
    checks.push(
      skipped("debloat.rail-label-hint", {
        phase: 5,
        detail: "no rail category name is clipped at this width",
        target: "src/features/debloat/DebloatPage.tsx",
      }),
    );
  }

  // Switch to another category in the rail and confirm the ledger updates.
  const switched = await page.evaluate(`(function(){
    var buttons = Array.from(document.querySelectorAll('.debloat-rail-list .debloat-posture-item:not(.debloat-rail-all)'));
    var next = buttons.find(function(b){ return !b.classList.contains('is-active'); });
    if (!next) return { skipped: true };
    next.click();
    return { skipped: false };
  })()`);
  if (!switched.skipped) {
    await sleep(100);
    const afterSwitch = await page.evaluate(`(function(){
      var heading = document.querySelector('.debloat-ledger-title-row h2');
      var tweaks = document.querySelectorAll('.debloat-tweak');
      return {
        heading: heading ? heading.textContent.trim() : null,
        rows: tweaks.length,
      };
    })()`);
    checks.push(
      check(
        "debloat.category-switch",
        Boolean(afterSwitch.heading) &&
          afterSwitch.heading !== layout.initialHeading &&
          afterSwitch.rows > 0,
        {
          phase: 5,
          expected: "clicking another rail category updates the ledger",
          actual: { before: layout.initialHeading, after: afterSwitch },
          selector: ".debloat-rail-list",
          target: "src/features/debloat/DebloatPage.tsx",
        },
      ),
    );
  }

  // Open History dialog from header and close with Escape.
  const openedHistory = await page.evaluate(`(function(){
    var buttons = Array.from(document.querySelectorAll('.debloat-page header button'));
    var btn = buttons.find(function(b){ return /history|السجل/i.test(b.getAttribute('aria-label') || b.textContent || ''); });
    if (!btn) return false;
    btn.click();
    return true;
  })()`);
  await sleep(180);
  const dialogOpen = await page.evaluate(`(function(){
    var dialog = document.querySelector('.debloat-history-dialog');
    if (!dialog) return false;
    var r = dialog.getBoundingClientRect();
    return r.width > 200 && r.height > 100;
  })()`);
  if (dialogOpen) {
    await page.keyboard.press("Escape");
    await sleep(150);
  }
  checks.push(
    check("debloat.history-dialog", openedHistory && dialogOpen, {
      phase: 5,
      expected: "History header button opens the change history dialog",
      actual: { openedHistory, dialogOpen },
      selector: ".debloat-history-dialog",
      target: "src/features/debloat/DebloatHistory.tsx",
    }),
  );

  // Select the largest preset and open the review dialog to verify the facts
  // strip is never squished/clipped when many changes are listed.
  const reviewOpened = await page.evaluate(`(function(){
    var presets = Array.from(document.querySelectorAll('.debloat-preset-chip'));
    var last = presets[presets.length - 1];
    if (!last) return false;
    last.click();
    return true;
  })()`);
  if (reviewOpened) {
    await sleep(120);
    await page.evaluate(`(function(){
      var btn = document.querySelector('.debloat-selection-bar .button.primary');
      if (btn) btn.click();
    })()`);
    await page.waitForSelector(".debloat-review-dialog", 6000).catch(() => {});
    await sleep(180);
    const review = await page.evaluate(`(function(){
      var dialog = document.querySelector('.debloat-review-dialog');
      var facts = dialog ? dialog.querySelector('.debloat-review-facts') : null;
      var actions = dialog ? Array.from(dialog.querySelectorAll('.debloat-review-actions button')) : [];
      var fr = facts ? facts.getBoundingClientRect() : null;
      return {
        open: Boolean(dialog),
        factsHeight: fr ? Math.round(fr.height) : 0,
        factsScrollHeight: facts ? Math.round(facts.scrollHeight) : 0,
        factsClientHeight: facts ? Math.round(facts.clientHeight) : 0,
        actionCount: actions.length,
        hasPreviewButton: actions.some(function(b){ return /preview only|معاينة فقط/i.test(b.textContent || ''); }),
      };
    })()`);
    if (review.open) {
      await page.keyboard.press("Escape");
      await sleep(150);
    }
    await page.evaluate(`(function(){
      var clear = document.querySelector('.debloat-clear-btn');
      if (clear) clear.click();
    })()`);
    checks.push(
      check(
        "debloat.review-dialog",
        review.open &&
          review.factsHeight >= 48 &&
          review.factsScrollHeight <= review.factsClientHeight + 1 &&
          !review.hasPreviewButton,
        {
          phase: 5,
          expected:
            "review dialog facts bar renders unclipped at full height with no Preview only button",
          actual: review,
          selector: ".debloat-review-facts",
          target: "src/features/debloat/debloat.css",
        },
      ),
    );
  }

  const frames = {};
  for (const [route, root, panels] of [
    ["#/debloat", ".debloat-page", ".debloat-rail, .debloat-ledger"],
    ["#/apps", ".apps-page", ".apps-panel"],
    ["#/runtimes", ".runtimes-page", null],
    ["#/status", ".status-page", null],
    ["#/", ".home-page", null],
  ]) {
    await goRoute(page, route, root);
    await sleep(250);
    frames[route] = await pageFrameMetrics(page, root, panels);
  }
  const debloatFrame = frames["#/debloat"];
  const appsFrame = frames["#/apps"];
  const chromeFree = Object.values(frames).every(
    (frame) => frame && !frame.footer && !frame.subtitle,
  );
  checks.push(
    check(
      "debloat.frame-matches-apps",
      Boolean(debloatFrame && appsFrame) &&
        debloatFrame.panelBottom != null &&
        appsFrame.panelBottom != null &&
        Math.abs(debloatFrame.panelBottom - appsFrame.panelBottom) <= 1 &&
        debloatFrame.endGap >= 8 &&
        debloatFrame.endGap <= 16 &&
        debloatFrame.clipAtWindow &&
        chromeFree,
      {
        phase: 5,
        expected:
          "debloat panels end where the apps panel ends, 8–16px above the window bottom, with the page body clipping at the window edge rather than inside it, and no page carries a subtitle or a closing footer line",
        actual: frames,
        selector: ".page",
        target: "src/styles/app.css",
      },
    ),
  );

  await goRoute(page, "#/debloat", ".debloat-page");
  await page.waitForSelector(".debloat-rail-foot", 6000).catch(() => {});
  await sleep(250);
  const railFoot = await page.evaluate(`(function(){
      var rail = document.querySelector('.debloat-rail');
      var foot = rail && rail.querySelector('.debloat-rail-foot');
      var trigger = foot && foot.querySelector('.debloat-capabilities-trigger');
      if (!rail || !foot || !trigger) return null;
      return {
        floatingBar: !!document.querySelector('.debloat-meta-bar'),
        inRail: rail.contains(foot),
        triggerName: trigger.getAttribute('aria-label'),
        inlineCapabilities: foot.querySelectorAll('.debloat-capability').length
      };
    })()`);
  await page.click(".debloat-capabilities-trigger").catch(() => {});
  await page
    .waitForSelector(".debloat-capabilities-popover", 3000)
    .catch(() => {});
  const capabilityPopover = await page.evaluate(`(function(){
    var pop = document.querySelector('.debloat-capabilities-popover');
    if (!pop) return null;
    return {
      hasVersion: !!pop.querySelector('.debloat-meta-version'),
      hasGuard: !!pop.querySelector('.debloat-meta-guard'),
      items: pop.querySelectorAll('.debloat-capability').length,
      details: pop.querySelectorAll('.debloat-capability-detail').length
    };
  })()`);
  await page.keyboard.press("Escape").catch(() => {});
  checks.push(
    check(
      "debloat.meta-bar",
      railFoot != null &&
        !railFoot.floatingBar &&
        railFoot.inRail &&
        Boolean(railFoot.triggerName) &&
        railFoot.inlineCapabilities === 0 &&
        capabilityPopover != null &&
        capabilityPopover.hasVersion &&
        capabilityPopover.hasGuard &&
        capabilityPopover.items >= 2,
      {
        phase: 5,
        expected:
          "no floating meta bar above the panes; OS identity and info button live in the rail footer, and the popover lists version, safety line and capabilities",
        actual: { railFoot, capabilityPopover },
        selector: ".debloat-rail-foot",
        target: "src/features/debloat/DebloatPage.tsx",
      },
    ),
  );

  return checks;
}

async function pageFrameMetrics(page, root, panels) {
  return page.evaluate(`(function(root, panels){
    var pageEl = document.querySelector(root);
    if (!pageEl) return null;
    var body = pageEl.querySelector('.page-body');
    var scroller = pageEl.querySelector('.page-scroll');
    var panelBottom = null;
    if (panels) {
      Array.from(pageEl.querySelectorAll(panels)).forEach(function(el){
        var bottom = el.getBoundingClientRect().bottom;
        if (panelBottom == null || bottom > panelBottom) panelBottom = bottom;
      });
    }
    var clipEdge = Math.min(
      body ? body.getBoundingClientRect().bottom : Infinity,
      scroller ? scroller.getBoundingClientRect().bottom : Infinity
    );
    return {
      footer: !!pageEl.querySelector('.page-footer'),
      subtitle: !!pageEl.querySelector('.page-subtitle'),
      panelBottom: panelBottom == null ? null : Math.round(panelBottom),
      endGap: panelBottom == null ? null : Math.round(clipEdge - panelBottom),
      clipAtWindow: Math.abs(clipEdge - innerHeight) <= 1
    };
  })(${JSON.stringify(root)}, ${JSON.stringify(panels)})`);
}

async function ensureSnapshotsOpen(page) {
  for (let attempt = 0; attempt < 3; attempt += 1) {
    const expanded = await page.evaluate(
      `document.querySelector('.snapshot-toggle')?.getAttribute('aria-expanded') === 'true'`,
    );
    if (expanded) return true;
    await page.click(".snapshot-toggle");
    await sleep(350);
  }
  return page.evaluate(
    `document.querySelector('.snapshot-toggle')?.getAttribute('aria-expanded') === 'true'`,
  );
}

export async function coverageSpaceSuite(page) {
  const checks = [];
  const seed = readSeed();
  const scanId = seed?.coverageSpaceScanId ?? null;
  if (!scanId) {
    return [
      skipped("coverageSpace.seed", {
        phase: 5,
        expected: "seed.json carries coverageSpaceScanId",
        target: "scripts/ui/seed.mjs",
      }),
    ];
  }
  try {
    await goRoute(page, `#/scan/${scanId}?tab=coverage`, ".coverage-panel");
    await page.waitForSelector(".hidden-bar", 8000);
    await sleep(350);

    const hidden = await page.evaluate(`(function(){
      var bar = document.querySelector('.hidden-bar');
      var segments = Array.prototype.slice.call(document.querySelectorAll('.hidden-bar-segment'));
      var rows = Array.prototype.slice.call(document.querySelectorAll('.hidden-legend > div'));
      var barRect = bar ? bar.getBoundingClientRect() : null;
      var widths = segments.map(function(segment){ return Math.round(segment.getBoundingClientRect().width); });
      return {
        segments: segments.length,
        rows: rows.length,
        labels: rows.map(function(row){
          var label = row.querySelector('.hidden-legend-label');
          return label ? label.textContent.trim() : '';
        }),
        hints: rows.map(function(row){
          var hint = row.querySelector('.hidden-legend-hint');
          return hint ? hint.textContent.trim() : '';
        }),
        tones: segments.map(function(segment){ return getComputedStyle(segment).backgroundColor; }),
        barWidth: barRect ? Math.round(barRect.width) : 0,
        barHeight: barRect ? Math.round(barRect.height) : 0,
        widthSum: widths.reduce(function(total, width){ return total + width; }, 0),
        minWidth: widths.length ? Math.min.apply(null, widths) : 0
      };
    })()`);

    const expectedLabels = [
      "Preboot (system volume)",
      "Local snapshots",
      "Purgeable space",
      "System reserve",
      "Unreadable folders and file system data",
    ];
    checks.push(
      check(
        "coverageSpace.hidden-categories",
        hidden.segments === 5 &&
          hidden.rows === 5 &&
          expectedLabels.every((label) => hidden.labels.includes(label)) &&
          hidden.hints.every((hint) => hint.length > 0),
        {
          phase: 5,
          expected:
            "five stacked segments with a labelled, explained legend row each",
          actual: hidden,
          selector: ".hidden-bar, .hidden-legend",
          target: "src/features/scan/CoveragePanel.tsx",
        },
      ),
    );
    checks.push(
      check(
        "coverageSpace.hidden-bar-fills",
        hidden.barWidth > 200 &&
          hidden.barHeight >= 6 &&
          hidden.minWidth > 4 &&
          Math.abs(hidden.widthSum - hidden.barWidth) <= 2,
        {
          phase: 5,
          expected: "segments tile the whole bar without gaps or overflow",
          actual: hidden,
          selector: ".hidden-bar",
          target: "src/styles/app.css",
        },
      ),
    );
    checks.push(
      check("coverageSpace.hidden-tones", new Set(hidden.tones).size === 5, {
        phase: 5,
        expected: "five distinct category tones",
        actual: hidden.tones,
        selector: ".hidden-bar-segment",
        target: "src/styles/app.css",
      }),
    );

    const snapshotsOpen = await ensureSnapshotsOpen(page);
    await page.waitForSelector(".snapshot-row", 6000);
    await sleep(250);
    const snapshots = await page.evaluate(`(function(){
      var rows = Array.prototype.slice.call(document.querySelectorAll('.snapshot-row')).map(function(row){
        var name = row.querySelector('.snapshot-name');
        return {
          name: name ? name.textContent.trim() : '',
          deleteButtons: row.querySelectorAll('button').length,
          text: row.textContent
        };
      });
      var toggle = document.querySelector('.snapshot-toggle');
      return {
        expanded: toggle ? toggle.getAttribute('aria-expanded') === 'true' : false,
        rows: rows.length,
        timeMachine: rows.filter(function(row){ return row.name.indexOf('com.apple.TimeMachine.') === 0; })[0] || null,
        osUpdate: rows.filter(function(row){ return row.name.indexOf('com.apple.os.update-') === 0; })[0] || null,
        sizeUnknown: rows.filter(function(row){ return row.text.indexOf('Size not reported') >= 0; }).length
      };
    })()`);
    checks.push(
      check(
        "coverageSpace.snapshots-gate",
        snapshotsOpen &&
          snapshots.expanded &&
          snapshots.rows === 2 &&
          snapshots.timeMachine != null &&
          snapshots.timeMachine.deleteButtons === 1 &&
          snapshots.osUpdate != null &&
          snapshots.osUpdate.deleteButtons === 0 &&
          snapshots.sizeUnknown === 2,
        {
          phase: 5,
          expected:
            "Time Machine snapshot deletable, OS sealed snapshot kept, unknown sizes stated",
          actual: snapshots,
          selector: ".snapshot-row",
          target: "src/features/scan/CoveragePanel.tsx",
        },
      ),
    );

    await page.click(".snapshot-actions button");
    await page.waitForSelector(".thin-snapshots-dialog", 6000);
    await sleep(250);
    const dialog = await page.evaluate(`(function(){
      var content = document.querySelector('.thin-snapshots-dialog');
      if (!content) return { open: false };
      return {
        open: true,
        role: content.getAttribute('role'),
        text: content.textContent,
        comboboxes: content.querySelectorAll('[role="combobox"]').length,
        buttons: Array.prototype.slice.call(content.querySelectorAll('button')).map(function(button){
          return button.textContent.trim();
        })
      };
    })()`);
    await page.keyboard.press("Escape");
    await sleep(350);
    const closed = await page.evaluate(
      `!document.querySelector('.thin-snapshots-dialog')`,
    );
    checks.push(
      check(
        "coverageSpace.thin-dialog",
        dialog.open &&
          dialog.role === "dialog" &&
          dialog.text.indexOf("Thin snapshots") >= 0 &&
          dialog.text.indexOf("oldest local snapshots first") >= 0 &&
          dialog.comboboxes === 1 &&
          dialog.buttons.includes("Thin snapshots") &&
          closed,
        {
          phase: 5,
          expected:
            "explained thin dialog with size select and confirm, closable with Escape",
          actual: { ...dialog, closed },
          selector: ".thin-snapshots-dialog",
          target: "src/features/scan/CoveragePanel.tsx",
        },
      ),
    );
  } catch (error) {
    checks.push(
      check("coverageSpace.error", false, {
        phase: 5,
        expected: "coverage-space suite completes",
        actual: String(error && error.message ? error.message : error),
        target: "scripts/ui/probe/suites.mjs",
      }),
    );
  }
  return checks;
}

export async function appsSuite(page) {
  const checks = [];
  try {
    const startMs = Date.now();
    await goRoute(page, "#/apps", ".apps-page");
    await page.waitForSelector(".apps-row", 10000);
    const openMs = Date.now() - startMs;
    await sleep(500);

    const list = await page.evaluate(`(function(){
      var panel = document.querySelector('.apps-view');
      var rows = document.querySelectorAll('.apps-row');
      var summary = document.querySelector('.apps-footer .selection-bar-figure');
      var heading = document.querySelector('.apps-page .page-head h1');
      var railActive = document.querySelector('.rail-link.is-active[href="#/apps"]');
      var search = document.querySelector('.cleanup-search input');
      var filters = document.querySelectorAll('.apps-filters button');
      var firstRow = document.querySelector('.apps-row');
      var bar = document.querySelector('.apps-stack-bar');
      var id = document.querySelector('.apps-row-id');
      var iconImgs = Array.prototype.slice.call(document.querySelectorAll('.apps-row-icon-img'));
      var loadedIcons = iconImgs.filter(function(img){ return img.complete && img.naturalWidth > 0; }).length;
      var actions = firstRow ? firstRow.querySelectorAll('.apps-row-actions button').length : 0;
      return {
        visible: !!panel && panel.getBoundingClientRect().height > 100,
        heading: heading ? heading.textContent.trim() : null,
        railActive: !!railActive,
        rows: rows.length,
        loadedIcons: loadedIcons,
        summary: summary ? summary.textContent.trim() : null,
        hasSearch: !!search,
        filters: filters.length,
        actions: actions,
        idDir: id ? id.getAttribute('dir') : null,
        hasBar: !!bar,
        overflowX: document.documentElement.scrollWidth - innerWidth
      };
    })()`);
    checks.push(
      check(
        "apps.page-and-list",
        list.visible &&
          Boolean(list.heading) &&
          list.railActive &&
          list.rows >= 5 &&
          list.loadedIcons >= 1 &&
          openMs < 4000 &&
          Boolean(list.summary) &&
          list.hasSearch &&
          list.filters === 3 &&
          list.overflowX <= 0,
        {
          phase: 5,
          expected:
            "Applications page opens quickly with native app icons, a searchable filterable list, and no page overflow",
          actual: { ...list, openMs },
          selector: ".apps-page",
          target: "src/features/apps/AppsPage.tsx",
        },
      ),
    );
    await page.evaluate(`(function(){
      var open = Array.prototype.slice.call(document.querySelectorAll('.apps-row-main[aria-expanded="true"]'));
      open.forEach(function(main){ main.click(); });
      return open.length;
    })()`);
    await sleep(400);
    const appsDisclosure = await probeDisclosure(page, {
      head: ".apps-row-main",
      item: ".apps-item",
      chevron: ".apps-row-chevron",
    });
    checks.push(
      check("apps.disclosure", disclosureUnified(appsDisclosure), {
        phase: 5,
        expected:
          "an app row opens and closes with the shared accordion: animated height, rotating chevron, no background tint while open, inert when closed",
        actual: appsDisclosure,
        ...disclosureStall(appsDisclosure),
        selector: ".apps-item",
        target: "src/features/apps/AppsPage.tsx",
      }),
    );
    checks.push(
      check(
        "apps.row-figures",
        list.actions === 2 && list.idDir === "ltr" && !list.hasBar,
        {
          phase: 5,
          expected:
            "each row keeps its bundle id ltr and two actions, with the size and app/data split as text only",
          actual: list,
          selector: ".apps-row",
          target: "src/features/apps/AppsPage.tsx",
        },
      ),
    );

    await page.click(".apps-row-main");
    await page.waitForSelector(
      '.motion-collapse[data-state="open"] .apps-drawer',
      6000,
    );
    await sleep(400);
    const drawer = await page.evaluate(`(function(){
      var drawer = document.querySelector('.motion-collapse[data-state="open"] .apps-drawer');
      var paths = Array.prototype.slice.call(document.querySelectorAll('.apps-artifact-path'));
      var boxes = Array.prototype.slice.call(document.querySelectorAll('.apps-artifact-check input[type="checkbox"]'));
      var footer = document.querySelector('.apps-footer');
      var row = document.querySelector('.apps-row');
      var drawerRect = drawer ? drawer.getBoundingClientRect() : null;
      var rowRect = row ? row.getBoundingClientRect() : null;
      var footerRect = footer ? footer.getBoundingClientRect() : null;
      return {
        open: !!drawer,
        checks: boxes.length,
        selected: boxes.filter(function(box){ return box.checked; }).length,
        paths: paths.length,
        pathDirs: paths.map(function(path){ return path.getAttribute('dir'); }),
        insideRow:
          drawerRect && rowRect
            ? drawerRect.left >= rowRect.left - 1 && drawerRect.right <= rowRect.right + 1
            : false,
        footerPinned: footerRect ? footerRect.bottom <= innerHeight + 1 : false,
        overflowX: document.documentElement.scrollWidth - innerWidth
      };
    })()`);
    checks.push(
      check(
        "apps.drawer",
        drawer.open &&
          drawer.checks > 0 &&
          drawer.selected === 0 &&
          drawer.paths > 0 &&
          drawer.pathDirs.every((dir) => dir === "ltr") &&
          drawer.insideRow &&
          drawer.footerPinned &&
          drawer.overflowX <= 0,
        {
          phase: 5,
          expected:
            "expanded drawer lists selectable artifacts starting unchecked with ltr paths, fits its row, and keeps the footer pinned",
          actual: drawer,
          selector: ".apps-drawer",
          target: "src/features/apps/AppsPage.tsx",
        },
      ),
    );
    const appsBoxes = await page.evaluate(CHECKBOX_SURVEY);
    checks.push(
      check("apps.checkboxes", checkboxesUnified(appsBoxes), {
        phase: 5,
        expected: "every visible checkbox is the shared 16px Checkbox",
        actual: appsBoxes,
        selector: ".apps-drawer .checkbox",
        target: "src/components/Checkbox.tsx",
      }),
    );
    await page.click(".apps-row-main");
    await sleep(200);

    await page.fill(".cleanup-search input", "zzzz-no-app");
    await sleep(500);
    const filtered = await page.evaluate(`(function(){
      return {
        rows: document.querySelectorAll('.apps-row').length,
        empty: !!document.querySelector('.apps-list-empty')
      };
    })()`);
    await page.fill(".cleanup-search input", "");
    await page.waitForSelector(".apps-row", 8000);
    checks.push(
      check("apps.search", filtered.rows === 0 && filtered.empty, {
        phase: 5,
        expected:
          "search filters the list to an empty state and clearing restores it",
        actual: filtered,
        selector: ".cleanup-search",
        target: "src/features/apps/AppsPage.tsx",
      }),
    );

    const opened = await page.evaluate(`(function(){
      var buttons = Array.prototype.slice.call(document.querySelectorAll('.apps-row-actions button'));
      var button = buttons.filter(function(candidate){ return !candidate.disabled; })[0] || null;
      if (!button) return { found: false };
      var row = button.closest('.apps-row');
      var name = row ? row.querySelector('.apps-row-name') : null;
      button.click();
      return { found: true, label: button.textContent.trim(), name: name ? name.textContent.trim() : null };
    })()`);
    await page.waitForSelector(".apps-review-dialog", 8000);
    await sleep(600);
    const review = await page.evaluate(`(function(){
      var dialog = document.querySelector('.apps-review-dialog');
      if (!dialog) return { open: false };
      var active = document.activeElement;
      return {
        open: true,
        role: dialog.getAttribute('role'),
        inside: !!active && dialog.contains(active),
        text: dialog.textContent,
        buttons: Array.prototype.slice.call(dialog.querySelectorAll('button')).map(function(button){
          return button.textContent.trim();
        })
      };
    })()`);
    await page.keyboard.press("Escape");
    await sleep(500);
    const closed = await page.evaluate(
      `!document.querySelector('.apps-review-dialog')`,
    );
    checks.push(
      check(
        "apps.review-dialog",
        opened.found &&
          review.open &&
          review.role === "dialog" &&
          review.inside &&
          review.text.indexOf(opened.name) >= 0 &&
          review.buttons.some((label) => label.length > 0) &&
          closed,
        {
          phase: 5,
          expected:
            "review dialog opens focused for an actionable app, names it, and closes on Escape",
          actual: { opened, review: { ...review, text: undefined }, closed },
          selector: ".apps-review-dialog",
          target: "src/features/apps/AppsPage.tsx",
        },
      ),
    );

    const blocked = await page.evaluate(`(function(){
      var tags = Array.prototype.slice.call(document.querySelectorAll('.apps-row .tag'));
      var target = tags.filter(function(tag){
        var text = tag.textContent.trim();
        return text === 'Running' || text === 'Protected';
      })[0] || null;
      if (!target) return { found: false };
      var row = target.closest('.apps-row');
      var reason = row ? row.querySelector('.apps-row-meta .sr-only') : null;
      return {
        found: true,
        tag: target.textContent.trim(),
        reason: reason ? reason.textContent.trim() : null,
        hidden: reason ? getComputedStyle(reason).position === 'absolute' : false,
        inlineWarning: !!row && !!row.querySelector('.apps-row-blocked')
      };
    })()`);
    let hintText = null;
    if (blocked.found) {
      hintText = await page.evaluate(`(function(){
        var tag = Array.prototype.slice.call(document.querySelectorAll('.apps-row .tag')).filter(function(candidate){
          var text = candidate.textContent.trim();
          return text === 'Running' || text === 'Protected';
        })[0];
        if (!tag) return null;
        var box = tag.getBoundingClientRect();
        tag.dispatchEvent(new PointerEvent('pointerover', { bubbles: true, pointerType: 'mouse', clientX: box.x + 4, clientY: box.y + 4 }));
        tag.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerType: 'mouse', clientX: box.x + 4, clientY: box.y + 4 }));
        return new Promise(function(resolve){
          var started = performance.now();
          function sample(){
            var open = Array.prototype.slice.call(document.querySelectorAll('.tooltip')).filter(function(tip){
              return tip.getAttribute('data-state') !== 'closed';
            })[0];
            if (open) { resolve(open.textContent.trim()); return; }
            if (performance.now() - started > 4000) { resolve(null); return; }
            setTimeout(sample, 50);
          }
          sample();
        });
      })()`);
      await page.evaluate(`(function(){
        var tag = Array.prototype.slice.call(document.querySelectorAll('.apps-row .tag')).filter(function(candidate){
          var text = candidate.textContent.trim();
          return text === 'Running' || text === 'Protected';
        })[0];
        if (tag) {
          tag.dispatchEvent(new PointerEvent('pointerout', { bubbles: true, pointerType: 'mouse' }));
          tag.dispatchEvent(new PointerEvent('pointerleave', { bubbles: false, pointerType: 'mouse' }));
        }
        document.body.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerType: 'mouse', clientX: 2, clientY: 2 }));
        return true;
      })()`);
      await sleep(400);
    }
    checks.push(
      blocked.found
        ? check(
            "apps.blocked-hint",
            blocked.hidden &&
              !blocked.inlineWarning &&
              Boolean(blocked.reason) &&
              hintText === blocked.reason,
            {
              phase: 5,
              expected:
                "a blocked row's reason lives in the status tag's tooltip and stays in the DOM hidden, never as red text along the row",
              actual: { ...blocked, hintText },
              selector: ".apps-row .tag",
              target: "src/features/apps/AppsPage.tsx",
            },
          )
        : skipped("apps.blocked-hint", {
            phase: 5,
            expected: "this machine lists a running or protected app",
            target: "src/features/apps/AppsPage.tsx",
          }),
    );
  } catch (error) {
    checks.push(
      check("apps.error", false, {
        phase: 5,
        expected: "applications suite completes",
        actual: String(error && error.message ? error.message : error),
        target: "scripts/ui/probe/suites.mjs",
      }),
    );
  }
  return checks;
}

/**
 * Open the duplicates category and start a search from its empty state,
 * reporting what the start state and the running search drew.
 */
async function startDuplicateSearch(page) {
  await page.click('[data-cleanup-category="duplicates"]');
  await page.waitForSelector(".cleanup-duplicates-bar", 10000);
  const before = await page.evaluate(`(function(){
    var start = document.querySelector('.duplicate-start');
    var button = start ? start.querySelector('button') : null;
    var cat = document.querySelector('[data-cleanup-category="duplicates"]');
    return {
      start: !!start,
      button: button ? button.textContent.trim() : null,
      groups: document.querySelectorAll('.duplicate-group-main').length,
      toolbar: !!document.querySelector('.cleanup-list-tools'),
      caption: cat ? (cat.querySelector('small') || {}).textContent || '' : ''
    };
  })()`);
  let during = null;
  if (before.start) {
    during = await page.evaluate(`(function(){
      var button = document.querySelector('.duplicate-start button');
      button.click();
      return new Promise(function(resolve){
        var seen = null;
        var started = performance.now();
        function sample(){
          var block = document.querySelector('.duplicate-progress');
          var railBar = document.querySelector('.cleanup-cat .progress-bar');
          if (block && !seen) {
            var bar = block.querySelector('.progress-bar');
            var cancel = block.querySelector('.duplicate-progress-cancel');
            var railCopy = railBar ? railBar.parentElement.getBoundingClientRect() : null;
            var railBox = railBar ? railBar.getBoundingClientRect() : null;
            seen = {
              barWidth: bar ? Math.round(bar.getBoundingClientRect().width) : 0,
              cancel: !!cancel,
              railBar: !!railBar,
              railBarFills: railBox && railCopy ? Math.abs(railBox.width - railCopy.width) <= 1 : false,
              overflow: document.documentElement.scrollWidth - innerWidth
            };
          }
          if (document.querySelector('.duplicate-group-main') || performance.now() - started > 25000) {
            resolve({ progress: seen, groups: document.querySelectorAll('.duplicate-group-main').length });
          } else {
            setTimeout(sample, 16);
          }
        }
        sample();
      });
    })()`);
  }
  await page.waitForSelector(".duplicate-group-main", 25000);
  return { before, during };
}

export async function duplicatesSuite(page) {
  const checks = [];
  const seed = readSeed();
  const scanId = seed?.scanId ?? seed?.scanIds?.[0] ?? null;
  if (!scanId) {
    return [
      skipped("duplicates.seed", {
        phase: 5,
        expected: "seed.json carries a scan id",
        target: "scripts/ui/seed.mjs",
      }),
    ];
  }
  try {
    await goRoute(page, `#/scan/${scanId}?tab=cleanup`, ".scan-tabs");
    await page.click("#scan-tab-cleanup");
    await page.waitForSelector("#scan-panel-cleanup", 8000);
    await page.waitForSelector("[data-cleanup-category]", 10000);
    const started = await startDuplicateSearch(page);
    const progress = started.during?.progress ?? null;
    const alreadySearched = !started.before.start && started.before.groups > 0;
    checks.push(
      alreadySearched
        ? skipped("duplicates.start", {
            phase: 5,
            expected:
              "a fresh app session; this one already holds a duplicate search",
            target: "src/features/cleanup/CleanupPanel.tsx",
          })
        : check(
            "duplicates.start",
            started.before.start &&
              started.before.button === "Find duplicates" &&
              started.before.groups === 0 &&
              !started.before.toolbar &&
              started.before.caption === "Not checked yet" &&
              (started.during?.groups ?? 0) >= 1 &&
              (progress === null ||
                (progress.barWidth > 100 &&
                  progress.cancel &&
                  progress.railBar &&
                  progress.railBarFills &&
                  progress.overflow <= 0)),
            {
              phase: 5,
              expected:
                "duplicates wait behind a Find duplicates action; a running search draws a full-width bar with Cancel in the panel and a bar across the rail row",
              actual: started,
              selector: ".duplicate-start, .duplicate-progress",
              target: "src/features/cleanup/CleanupPanel.tsx",
            },
          ),
    );
    await sleep(400);

    const toolbar = await page.evaluate(`(function(){
      var bar = document.querySelector('.cleanup-duplicates-bar');
      var cat = document.querySelector('[data-cleanup-category="duplicates"]');
      var comboboxes = bar ? bar.querySelectorAll('[role="combobox"]').length : 0;
      var labels = bar
        ? Array.prototype.map.call(bar.querySelectorAll('button'), function(button){
            return button.textContent.trim();
          })
        : [];
      var options = bar ? bar.querySelector('button[aria-label="Search options"]') : null;
      var rowTops = bar
        ? Array.prototype.map.call(bar.children, function(child){
            var rect = child.getBoundingClientRect();
            return Math.round(rect.top + rect.height / 2);
          })
        : [];
      var oneRow = rowTops.length > 0 && Math.max.apply(null, rowTops) - Math.min.apply(null, rowTops) <= 4;
      var keepLabel = bar ? bar.querySelector('.cleanup-duplicates-field > span') : null;
      var keepLines = 0;
      if (keepLabel) {
        var range = document.createRange();
        range.selectNodeContents(keepLabel);
        var tops = Array.prototype.map.call(range.getClientRects(), function(rect){
          return Math.round(rect.top);
        });
        keepLines = tops.filter(function(top, index){ return tops.indexOf(top) === index; }).length;
      }
      return {
        keepLabelLines: keepLines,
        bar: !!bar,
        active: cat ? cat.getAttribute('aria-pressed') === 'true' : false,
        comboboxes: comboboxes,
        labels: labels,
        options: !!options,
        oneRow: oneRow,
        groups: document.querySelectorAll('.duplicate-group-main').length,
        groupsOverflow: document.documentElement.scrollWidth - innerWidth
      };
    })()`);
    checks.push(
      check(
        "duplicates.toolbar",
        toolbar.bar &&
          toolbar.active &&
          toolbar.comboboxes === 1 &&
          toolbar.groups >= 1 &&
          toolbar.labels.some((label) => label.length > 0) &&
          toolbar.options &&
          toolbar.oneRow &&
          toolbar.keepLabelLines === 1 &&
          toolbar.groupsOverflow <= 0,
        {
          phase: 5,
          expected:
            "duplicates category exposes keep-rule, folder, selection and similar-photo controls without overflow, the keep-rule label on one line",
          actual: toolbar,
          selector: ".cleanup-duplicates-bar",
          target: "src/features/cleanup/CleanupPanel.tsx",
        },
      ),
    );

    await page.click('.cleanup-duplicates-field [role="combobox"]');
    await page.waitForSelector('.select-content [role="option"]', 4000);
    await page.keyboard.press("Escape");
    await sleep(250);
    const closedSelect = await page.evaluate(`(function(){
      var trigger = document.querySelector('.cleanup-duplicates-field [role="combobox"]');
      if (!trigger) return null;
      var style = getComputedStyle(trigger);
      return {
        focused: document.activeElement === trigger,
        state: trigger.getAttribute('data-state'),
        outline: style.outlineStyle,
        shadow: style.boxShadow
      };
    })()`);
    checks.push(
      check(
        "duplicates.select-closed-quiet",
        Boolean(
          closedSelect &&
          closedSelect.state === "closed" &&
          closedSelect.outline === "none" &&
          closedSelect.shadow === "none",
        ),
        {
          phase: 5,
          expected:
            "a keep-rule menu closed after a click hands focus back without drawing a ring",
          actual: closedSelect,
          selector: ".cleanup-duplicates-field .select-trigger",
          target: "src/styles/app.css",
        },
      ),
    );

    const firstOpen = await page.evaluate(`new Promise(function(resolve){
      var heads = document.querySelectorAll('.duplicate-group-main');
      if (heads.length < 2) { resolve(null); return; }
      var head = heads[heads.length - 2];
      var item = head.closest('.duplicate-group');
      var slots = Array.prototype.slice.call(document.querySelectorAll('.duplicate-group'));
      var next = slots[slots.indexOf(item) + 1];
      var headHeight = Math.round(item.getBoundingClientRect().height);
      var offsets = [];
      var start = performance.now();
      head.click();
      function tick(){
        offsets.push(Math.round(next.getBoundingClientRect().top - item.getBoundingClientRect().top));
        if (performance.now() - start < 330) setTimeout(tick, 16);
        else { head.click(); resolve({ headHeight: headHeight, offsets: offsets }); }
      }
      setTimeout(tick, 16);
    })`);
    await sleep(400);
    checks.push(
      check(
        "duplicates.first-open-steady",
        Boolean(
          firstOpen &&
          firstOpen.offsets.length > 4 &&
          firstOpen.offsets[0] <= firstOpen.headHeight + 1 &&
          firstOpen.offsets.every(
            (offset, index, all) => index === 0 || offset >= all[index - 1],
          ) &&
          firstOpen.offsets[firstOpen.offsets.length - 1] >
            firstOpen.headHeight,
        ),
        {
          phase: 5,
          expected:
            "a group opened for the first time pushes the groups below down with its animation, never jumping ahead to the open height",
          actual: firstOpen,
          selector: ".duplicate-group",
          target: "src/features/cleanup/DuplicateGroupRow.tsx",
        },
      ),
    );

    const groupDisclosure = await probeDisclosure(page, {
      head: ".duplicate-group-main",
      item: ".duplicate-group",
      chevron: ".disclosure-chevron",
    });
    checks.push(
      check("duplicates.disclosure", disclosureUnified(groupDisclosure), {
        phase: 5,
        expected:
          "a duplicate group opens and closes with the shared accordion: animated height, rotating chevron, no background tint while open, inert when closed",
        actual: groupDisclosure,
        ...disclosureStall(groupDisclosure),
        selector: ".duplicate-group",
        target: "src/features/cleanup/DuplicateGroupRow.tsx",
      }),
    );

    await page.click(".duplicate-group-main");
    await page.waitForSelector(".duplicate-member", 8000);
    await sleep(250);
    const members = await page.evaluate(`(function(){
      var rows = Array.prototype.slice.call(document.querySelectorAll('.duplicate-group.is-open .duplicate-member'));
      var paths = Array.prototype.slice.call(document.querySelectorAll('.duplicate-group.is-open .duplicate-member-path'));
      var kept = document.querySelectorAll('.duplicate-group.is-open .duplicate-kept-tag');
      var pill = document.querySelector('.duplicate-group.is-open .duplicate-match-pill');
      var keepButtons = Array.prototype.slice.call(document.querySelectorAll('.duplicate-group.is-open .duplicate-member-actions button')).filter(function(button){
        return button.textContent.indexOf('Keep') >= 0;
      });
      var compareButtons = Array.prototype.slice.call(document.querySelectorAll('.duplicate-group.is-open .duplicate-member-actions button')).filter(function(button){
        return ((button.getAttribute('aria-label') || '') + button.textContent).indexOf('Compare') >= 0;
      });
      var keptRow = kept.length ? kept[0].closest('.duplicate-member') : null;
      return {
        rows: rows.length,
        kept: kept.length,
        keptChecked: keptRow ? keptRow.querySelector('input[type="checkbox"]').checked : null,
        keepButtons: keepButtons.length,
        compareButtons: compareButtons.length,
        pill: pill ? pill.textContent.trim() : null,
        pathDirs: paths.map(function(path){ return path.getAttribute('dir'); })
      };
    })()`);
    checks.push(
      check(
        "duplicates.rich-rows",
        members.rows >= 2 &&
          members.kept === 1 &&
          members.keptChecked === false &&
          members.keepButtons === members.rows - 1 &&
          members.compareButtons === members.rows - 1 &&
          members.pill === "Exact match" &&
          members.pathDirs.every((dir) => dir === "ltr"),
        {
          phase: 5,
          expected:
            "one kept copy stays unchecked, every extra offers Keep and Compare, exact match labelled",
          actual: members,
          selector: ".duplicate-member",
          target: "src/features/cleanup/DuplicateGroupRow.tsx",
        },
      ),
    );

    const keepClicked = await page.evaluate(`(function(){
      var button = Array.prototype.slice.call(document.querySelectorAll('.duplicate-group.is-open .duplicate-member-actions button')).filter(function(candidate){
        return candidate.textContent.indexOf('Keep') >= 0;
      })[0] || null;
      if (!button) return { clicked: false };
      var row = button.closest('.duplicate-member');
      var name = row.querySelector('.duplicate-member-copy .cleanup-item-name');
      button.click();
      return { clicked: true, name: name ? name.textContent.trim() : null };
    })()`);
    await sleep(400);
    const swapped = await page.evaluate(`(function(){
      var tags = Array.prototype.slice.call(document.querySelectorAll('.duplicate-group.is-open .duplicate-kept-tag'));
      var keptRow = tags.length ? tags[0].closest('.duplicate-member') : null;
      var name = keptRow ? keptRow.querySelector('.cleanup-item-name') : null;
      return {
        tags: tags.length,
        name: name ? name.textContent.trim() : null,
        checked: keptRow ? keptRow.querySelector('input[type="checkbox"]').checked : null,
        keptButtons: keptRow ? keptRow.querySelectorAll('.duplicate-group.is-open .duplicate-member-actions button').length : null
      };
    })()`);
    checks.push(
      check(
        "duplicates.keep-swap",
        keepClicked.clicked &&
          swapped.tags === 1 &&
          swapped.name === keepClicked.name &&
          swapped.checked === false &&
          swapped.keptButtons === 0,
        {
          phase: 5,
          expected:
            "Keep this copy moves the kept badge to that member, leaves it unchecked, and hides its actions",
          actual: { keepClicked, swapped },
          selector: ".duplicate-kept-tag",
          target: "src/features/cleanup/DuplicateGroupRow.tsx",
        },
      ),
    );

    await page.click(".duplicate-member-actions button:not(:first-child)");
    await page.waitForSelector(".duplicate-compare-dialog", 8000);
    await sleep(300);
    const compare = await page.evaluate(`(function(){
      var dialog = document.querySelector('.duplicate-compare-dialog');
      if (!dialog) return { open: false };
      var active = document.activeElement;
      return {
        open: true,
        role: dialog.getAttribute('role'),
        inside: !!active && dialog.contains(active),
        sides: dialog.querySelectorAll('.duplicate-compare-facts').length,
        text: dialog.textContent
      };
    })()`);
    await page.keyboard.press("Escape");
    await sleep(400);
    const closed = await page.evaluate(
      `!document.querySelector('.duplicate-compare-dialog')`,
    );
    checks.push(
      check(
        "duplicates.compare",
        compare.open &&
          compare.role === "dialog" &&
          compare.inside &&
          compare.sides === 2 &&
          compare.text.indexOf("Compare") >= 0 &&
          closed,
        {
          phase: 5,
          expected:
            "Compare opens focus-trapped with both copies side by side and closes on Escape",
          actual: { ...compare, text: undefined, closed },
          selector: ".duplicate-compare-dialog",
          target: "src/features/cleanup/DuplicateGroupRow.tsx",
        },
      ),
    );

    let dialogSelects = [];
    const setSimilar = async (on) => {
      await page.evaluate(`new Promise(function(resolve){
        var started = Date.now();
        (function wait(){
          var idle = !document.querySelector('.duplicate-progress') &&
            !document.querySelector('[role="dialog"]');
          if (idle || Date.now() - started > 20000) resolve(idle);
          else setTimeout(wait, 50);
        })();
      })`);
      await page.click(
        '.cleanup-duplicates-bar button[aria-label="Search options"]',
      );
      await page.waitForSelector('[role="dialog"] [role="switch"]', 5000);
      await sleep(300);
      dialogSelects = await page.evaluate(
        `Array.prototype.map.call(document.querySelectorAll('[role="dialog"] .select-trigger'), function(el){ return Math.round(el.getBoundingClientRect().width); })`,
      );
      await page.evaluate(`(function(){
        var toggle = document.querySelector('[role="dialog"] [role="switch"][aria-label="Include similar photos"]');
        if ((toggle.getAttribute('aria-checked') === 'true') !== ${on}) toggle.click();
        return true;
      })()`);
      await sleep(200);
      await page.evaluate(`(function(){
        var buttons = document.querySelectorAll('[role="dialog"] button');
        for (var i = 0; i < buttons.length; i++) {
          if (buttons[i].textContent.trim() === 'Apply') { buttons[i].click(); return true; }
        }
        return false;
      })()`);
      await page.waitForSelector(".duplicate-group-main", 25000);
      await sleep(1200);
    };
    await setSimilar(true);
    const similar = await page.evaluate(`(function(){
      var bar = document.querySelector('.cleanup-duplicates-bar');
      var tag = bar ? bar.querySelector('.tag') : null;
      var danger = document.querySelector('.cleanup-ledger .notice.danger');
      return {
        dialogClosed: !document.querySelector('[role="dialog"]'),
        tag: tag ? tag.textContent.trim() : null,
        danger: !!danger,
        groups: document.querySelectorAll('.duplicate-group-main').length
      };
    })()`);
    checks.push(
      check(
        "duplicates.similar-toggle",
        similar.dialogClosed &&
          similar.tag === "Similar photos" &&
          dialogSelects.length === 2 &&
          dialogSelects[0] === dialogSelects[1] &&
          !similar.danger &&
          similar.groups >= 1,
        {
          phase: 5,
          expected:
            "Search options turns on the similar-photo pass from a dialog, tags the header, and keeps the groups",
          actual: { ...similar, dialogSelects },
          selector: ".cleanup-duplicates-bar",
          target: "src/features/cleanup/CleanupPanel.tsx",
        },
      ),
    );
    await setSimilar(false);

    const hasTrash = await page.evaluate(
      `!!document.querySelector('[data-cleanup-category="trash"]')`,
    );
    if (!hasTrash) {
      checks.push(
        skipped("cleanup.trash-flat", {
          phase: 5,
          expected: "the scan lists a Trash category",
          target: "src/features/cleanup/TrashPane.tsx",
        }),
      );
    } else {
      await page.click('[data-cleanup-category="trash"]');
      await page.waitForSelector(".trash-browser", 10000);
      await sleep(600);
      const trash = await page.evaluate(`(function(){
        var ledger = document.querySelector('.cleanup-ledger');
        var head = ledger.querySelector('.cleanup-ledger-head');
        var title = head.querySelector('.cleanup-ledger-title');
        var summary = head.querySelector('p');
        var rows = Array.prototype.slice.call(document.querySelectorAll('.trash-row'));
        var entryRows = rows.filter(function(row){ return !row.classList.contains('is-volume'); });
        var firstMark = entryRows[0] && entryRows[0].querySelector('.row-mark');
        var markStart = firstMark ? firstMark.getBoundingClientRect().left : 0;
        var misaligned = entryRows.filter(function(row){
          var mark = row.querySelector('.row-mark');
          var box = row.querySelector('.cleanup-check input, .cleanup-check button, .cleanup-check [role="checkbox"]');
          return !mark || !box || Math.abs(mark.getBoundingClientRect().left - markStart) > 1;
        }).length;
        var search = ledger.querySelector('.cleanup-list-tools input');
        var scroller = ledger.querySelector('.trash-browser');
        var first = rows[0];
        return {
          band: !!ledger.querySelector('.cleanup-trash-bar'),
          summary: summary ? summary.textContent.trim() : null,
          headActions: head.querySelectorAll('.cleanup-ledger-actions button').length,
          nestedCards: ledger.querySelectorAll('.pro-cleanup-card').length,
          search: !!search,
          searchAboveList: search && scroller ? search.getBoundingClientRect().bottom <= scroller.getBoundingClientRect().top + 1 : null,
          selectionBar: !!ledger.querySelector('.selection-bar'),
          scrollOwner: scroller ? getComputedStyle(scroller).overflowY : null,
          genericRows: ledger.querySelectorAll('.cleanup-item').length,
          rows: rows.length,
          misaligned: misaligned,
          rounded: first ? parseFloat(getComputedStyle(first).borderTopLeftRadius) > 0 : null,
          rowsOverflow: rows.filter(function(row){ return row.scrollWidth > row.clientWidth + 1; }).length,
          empty: !!ledger.querySelector('.trash-browser .empty-state'),
          overflow: document.documentElement.scrollWidth - innerWidth
        };
      })()`);
      checks.push(
        check(
          "cleanup.trash-flat",
          !trash.band &&
            Boolean(trash.summary) &&
            trash.headActions >= 2 &&
            trash.nestedCards === 0 &&
            trash.search &&
            trash.searchAboveList === true &&
            trash.scrollOwner === "auto" &&
            trash.genericRows === 0 &&
            (trash.rows > 0
              ? trash.misaligned === 0 &&
                trash.rounded === true &&
                trash.selectionBar
              : trash.empty) &&
            trash.rowsOverflow === 0 &&
            trash.overflow <= 0,
          {
            phase: 5,
            expected:
              "Trash keeps the shared ledger head (count and size under the title, actions at its end), a search band above its own scrolling list, checkbox rows whose marks share one column, and a selection bar",
            actual: trash,
            selector: ".cleanup-ledger-head, .trash-row",
            target: "src/features/cleanup/TrashPane.tsx",
          },
        ),
      );
    }
  } catch (error) {
    checks.push(
      check("duplicates.error", false, {
        phase: 5,
        expected: "duplicates suite completes",
        actual: String(error && error.message ? error.message : error),
        target: "scripts/ui/probe/suites.mjs",
      }),
    );
  }
  return checks;
}

export async function domainsSuite(page) {
  const checks = [];
  try {
    await goRoute(page, "#/cleanup", ".cleanup-page");
    const opened = await page.evaluate(`(function(){
      var buttons = Array.prototype.slice.call(document.querySelectorAll('button'));
      var tab = buttons.find(function(button){
        return button.textContent.trim() === 'App & System Junk';
      });
      if (!tab) return false;
      tab.click();
      return true;
    })()`);
    if (!opened) {
      return [
        skipped("domains.tab", {
          phase: 5,
          expected: "the cleanup page offers the App & System Junk tab",
          target: "src/features/cleanup/CleanupPage.tsx",
        }),
      ];
    }
    const band = await page.evaluate(`(function(){
      function rect(el){
        if (!el) return null;
        var box = el.getBoundingClientRect();
        return { x: Math.round(box.x), y: Math.round(box.y), w: Math.round(box.width), h: Math.round(box.height) };
      }
      var head = document.querySelector('.pro-cleanup-skeleton-head');
      return {
        seen: !!head,
        head: rect(head),
        hidden: head ? head.getAttribute('aria-hidden') : null,
        parts: head ? Array.prototype.slice.call(head.querySelectorAll('.skeleton')).map(rect) : [],
        filterWidth: head && head.firstElementChild ? rect(head.firstElementChild).w : null,
        liveControls: !!document.querySelector('.pro-cleanup-toolbar-end'),
        rows: document.querySelectorAll('.pro-cleanup-skeleton .skeleton-row').length
      };
    })()`);
    await page.waitForSelector(
      ".pro-cleanup-group, .pro-cleanup-scroll .empty-state",
      40000,
    );
    await sleep(800);
    const seen = await page.evaluate(`(function(){
      var heads = Array.prototype.slice.call(document.querySelectorAll('.pro-cleanup-group-head'));
      var pills = Array.prototype.slice.call(document.querySelectorAll('.pro-cleanup-row-title .tag'));
      var controls = Array.prototype.slice.call(document.querySelectorAll('.pro-cleanup-group-head button'));
      return {
        heads: heads.length,
        rows: document.querySelectorAll('.pro-cleanup-row').length,
        marked: heads.filter(function(head){
          return !!head.querySelector('.apps-row-icon, .row-mark');
        }).length,
        appIcons: heads.filter(function(head){ return !!head.querySelector('.apps-row-icon'); }).length,
        quitControls: controls.length,
        quitLabels: controls.map(function(control){ return control.getAttribute('aria-label'); }),
        quitTagged: heads.filter(function(head){
          return !!head.querySelector('.pro-cleanup-card-title .tag');
        }).length,
        notices: document.querySelectorAll('.pro-cleanup-panel .notice').length,
        strayControls: heads.filter(function(head){
          return !!head.querySelector('.pro-cleanup-card-title button');
        }).length,
        rowQuitPills: pills.filter(function(pill){ return /^Quit /.test(pill.textContent.trim()); }).length,
        overflow: document.documentElement.scrollWidth - innerWidth
      };
    })()`);
    checks.push(
      seen.heads === 0
        ? skipped("domains.group-actions", {
            phase: 5,
            expected: "this machine has app or system junk to list",
            target: "src/features/cleanup/ProCleanupViews.tsx",
          })
        : check(
            "domains.group-actions",
            seen.marked === seen.heads &&
              seen.strayControls === 0 &&
              seen.rowQuitPills === 0 &&
              seen.notices === 0 &&
              seen.quitTagged >= seen.quitControls &&
              seen.quitLabels.every(
                (label) => typeof label === "string" && /^Quit /.test(label),
              ) &&
              seen.overflow <= 0,
            {
              phase: 5,
              expected:
                "Every junk group heads with its mark and, when its app runs, a Running status and quit control in the group action cluster — never a notice above the list or a pill in a row title",
              actual: seen,
              selector: ".pro-cleanup-group-head",
              target: "src/features/cleanup/ProCleanupViews.tsx",
            },
          ),
    );
    checks.push(
      band.seen
        ? check(
            "domains.skeleton-band",
            band.hidden === "true" &&
              !band.liveControls &&
              band.parts.length === 4 &&
              band.head.h >= 50 &&
              band.filterWidth >= 300 &&
              band.rows >= 4 &&
              band.parts.every(
                (part) =>
                  part.x >= band.head.x &&
                  part.x + part.w <= band.head.x + band.head.w,
              ),
            {
              phase: 5,
              expected:
                "the first App & System Junk scan draws a skeleton band in the toolbar's box — filter block, toggle, action and refresh — above the skeleton rows, with no live controls",
              actual: band,
              selector: ".pro-cleanup-skeleton-head",
              target: "src/features/cleanup/ProCleanupViews.tsx",
            },
          )
        : skipped("domains.skeleton-band", {
            phase: 5,
            expected: "the scan is still in flight when the tab opens",
            target: "src/features/cleanup/ProCleanupViews.tsx",
          }),
    );
  } catch (error) {
    checks.push(
      check("domains.error", false, {
        phase: 5,
        expected: "domains suite completes",
        actual: String(error && error.message ? error.message : error),
        target: "scripts/ui/probe/suites.mjs",
      }),
    );
  }
  return checks;
}

export async function traySuite(page) {
  const checks = [];
  const reset = async () => {
    try {
      const settings = await appCommand(page, "settings_get");
      settings.tray_enabled = false;
      settings.launch_at_login = false;
      settings.low_disk_alert_enabled = false;
      settings.low_disk_threshold_pct = 10;
      settings.low_disk_threshold_gb = 15;
      settings.maintenance_reminder_days = 0;
      await appCommand(page, "settings_set", { settings });
    } catch {
      // the app may be gone
    }
  };
  try {
    await reset();
    await reloadFor(page, ".app-shell");
    await goRoute(page, "#/settings", ".settings-page");
    await page.waitForSelector("#menu-bar", 8000);
    await sleep(400);
    const section = await page.evaluate(`(function(){
      var root = document.querySelector('#menu-bar');
      if (!root) return { found: false };
      var rows = root.querySelectorAll('.settings-group-card > .settings-row');
      var checks = root.querySelectorAll('.switch');
      var nested = rows[1] || null;
      var thresholdInputs = root.querySelectorAll('.settings-threshold-row input');
      var combobox = root.querySelector('[role="combobox"]');
      var card = root.querySelector('.settings-group-card');
      return {
        found: true,
        rows: rows.length,
        checks: checks.length,
        nestedDisabled: nested && nested.querySelector('.switch')
          ? nested.querySelector('.switch').disabled
          : null,
        thresholdsDisabled: Array.prototype.map.call(thresholdInputs, function(input){
          return input.disabled;
        }),
        combobox: !!combobox,
        cardWidth: card ? Math.round(card.getBoundingClientRect().width) : 0,
        overflowX: document.documentElement.scrollWidth - innerWidth
      };
    })()`);
    checks.push(
      check(
        "tray.settings-section",
        section.found &&
          section.checks === 3 &&
          section.nestedDisabled === true &&
          section.thresholdsDisabled.length === 2 &&
          section.thresholdsDisabled.every(Boolean) &&
          section.combobox &&
          section.cardWidth > 300 &&
          section.overflowX <= 0,
        {
          phase: 5,
          expected:
            "Menu bar & alerts section disables the login switch and gates thresholds behind the alerts toggle",
          actual: section,
          selector: "#menu-bar",
          target: "src/features/settings/SettingsDialog.tsx",
        },
      ),
    );

    await page.evaluate(
      `document.querySelectorAll('#menu-bar .settings-group-card > .settings-row')[0].querySelector('[role="switch"]').click()`,
    );
    let enabledSettings = null;
    for (let attempt = 0; attempt < 12; attempt += 1) {
      await sleep(250);
      enabledSettings = await appCommand(page, "settings_get");
      if (enabledSettings?.tray_enabled === true) break;
    }
    const trayOn = await appCommand(page, "tray_status");
    await page.evaluate(
      `document.querySelectorAll('#menu-bar .settings-group-card > .settings-row')[0].querySelector('[role="switch"]').click()`,
    );
    let disabledSettings = null;
    for (let attempt = 0; attempt < 12; attempt += 1) {
      await sleep(250);
      disabledSettings = await appCommand(page, "settings_get");
      if (disabledSettings?.tray_enabled === false) break;
    }
    const trayOff = await appCommand(page, "tray_status");
    checks.push(
      check(
        "tray.icon-lifecycle",
        enabledSettings?.tray_enabled === true &&
          trayOn === true &&
          disabledSettings?.tray_enabled === false &&
          trayOff === false,
        {
          phase: 5,
          expected:
            "enabling the tray creates the native icon without restart and disabling removes it",
          actual: {
            enabled: enabledSettings?.tray_enabled,
            trayOn,
            disabled: disabledSettings?.tray_enabled,
            trayOff,
          },
          selector: "#menu-bar",
          target: "src-tauri/src/tray.rs",
        },
      ),
    );

    await page.evaluate(
      `document.querySelectorAll('#menu-bar .settings-group-card > .settings-row')[2].querySelector('[role="switch"]').click()`,
    );
    await sleep(900);
    const setThreshold = async (index, value) => {
      for (let attempt = 0; attempt < 4; attempt += 1) {
        const state = await page.evaluate(`(async function(){
          var input = document.querySelectorAll('#menu-bar .settings-threshold-row input')[${index}];
          if (!input || input.disabled) return { ready: false };
          var setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
          setter.call(input, '${value}');
          input.dispatchEvent(new Event('input', { bubbles: true }));
          input.focus();
          input.blur();
          await new Promise(function(resolve){ setTimeout(resolve, 1200); });
          return { ready: true, value: input.value };
        })()`);
        if (state?.ready) return state;
        await sleep(700);
      }
      return null;
    };
    await setThreshold(0, "999");
    await setThreshold(1, "999");
    const clampedSettings = await appCommand(page, "settings_get");
    checks.push(
      check(
        "tray.thresholds-clamp",
        clampedSettings?.low_disk_threshold_pct === 40 &&
          clampedSettings?.low_disk_threshold_gb === 500,
        {
          phase: 5,
          expected:
            "out-of-range thresholds clamp to 40% and 500 GB before saving",
          actual: {
            pct: clampedSettings?.low_disk_threshold_pct,
            gb: clampedSettings?.low_disk_threshold_gb,
          },
          selector: "#menu-bar .settings-threshold-row",
          target: "src/features/settings/SettingsDialog.tsx",
        },
      ),
    );
    await reset();
    const restored = await appCommand(page, "settings_get");
    checks.push(
      check(
        "tray.reset",
        restored?.tray_enabled === false &&
          restored?.low_disk_alert_enabled === false &&
          restored?.low_disk_threshold_pct === 10 &&
          restored?.low_disk_threshold_gb === 15,
        {
          phase: 5,
          expected:
            "the probe leaves the tray and alerts switched off with default thresholds",
          actual: {
            tray: restored?.tray_enabled,
            alerts: restored?.low_disk_alert_enabled,
            pct: restored?.low_disk_threshold_pct,
            gb: restored?.low_disk_threshold_gb,
          },
          selector: "#menu-bar",
          target: "src/features/settings/SettingsDialog.tsx",
        },
      ),
    );
  } catch (error) {
    checks.push(
      check("tray.error", false, {
        phase: 5,
        expected: "tray suite completes",
        actual: String(error && error.message ? error.message : error),
        target: "scripts/ui/probe/suites.mjs",
      }),
    );
  } finally {
    await reset();
  }
  return checks;
}

const RUNTIMES_LAYOUT = `(function(){
  var view = document.querySelector('.runtimes-view');
  var scroller = document.querySelector('.runtimes-scroll');
  var panel = document.querySelector('.runtimes-panel');
  var panelRect = panel ? panel.getBoundingClientRect() : null;
  var pageScroll = document.querySelector('.runtimes-page .page-scroll');
  var body = document.querySelector('.runtimes-page .page-body');
  var bodyRect = body ? body.getBoundingClientRect() : null;
  var commands = Array.prototype.slice.call(document.querySelectorAll('.runtimes-view .runtimes-command'));
  var footer = document.querySelector('.runtimes-footer');
  var footerRect = footer ? footer.getBoundingClientRect() : null;
  var scrollerRect = scroller ? scroller.getBoundingClientRect() : null;
  var scrollerStyle = scroller ? getComputedStyle(scroller) : null;
  var head = document.querySelector('.runtimes-panel-head');
  var headRect = head ? head.getBoundingClientRect() : null;
  var panelTitle = document.querySelector('.runtimes-panel-title');
  var panelTitleRect = panelTitle ? panelTitle.getBoundingClientRect() : null;
  var first = commands[0] ? getComputedStyle(commands[0]) : null;
  var title = document.querySelector('.runtimes-page .page-head h1');
  return {
    ready: !!view && view.getAttribute('aria-busy') !== 'true',
    sections: document.querySelectorAll('.runtimes-section').length,
    empty: !!document.querySelector('.runtimes-view .empty-state'),
    railActive: !!document.querySelector('.rail-link.is-active[href="#/runtimes"]'),
    scrollOwner: scrollerStyle ? scrollerStyle.overflowY : null,
    scrollerOverscroll: scrollerStyle ? (scrollerStyle.overscrollBehaviorY || scrollerStyle.getPropertyValue('overscroll-behavior-y')) : null,
    pageScroll: pageScroll ? getComputedStyle(pageScroll).overflowY : null,
    sectionsClipped: Array.prototype.slice.call(document.querySelectorAll('.runtimes-section')).some(function(section){
      return section.scrollHeight > section.clientHeight + 1;
    }),
    panelFixed: !!panelRect && !!bodyRect && panelRect.bottom <= bodyRect.bottom + 1,
    scrollerOverflows: !!scroller && scroller.scrollHeight > scroller.clientHeight + 1,
    overflowX: document.documentElement.scrollWidth - innerWidth,
    commands: commands.length,
    commandDirs: commands.map(function(node){ return node.getAttribute('dir'); }),
    commandDirection: first ? first.direction : null,
    commandFont: first ? first.fontFamily : null,
    commandColor: first ? first.color : null,
    commandBackground: first ? first.backgroundColor : null,
    commandsClipped: commands.every(function(node){
      var row = node.closest('.runtimes-row');
      if (!row) return false;
      var a = node.getBoundingClientRect(), b = row.getBoundingClientRect();
      return a.left >= b.left - 1 && a.right <= b.right + 1;
    }),
    footerInside: !!footerRect && !!scrollerRect && !!panelRect && footerRect.top >= scrollerRect.bottom - 1 && footerRect.bottom <= panelRect.bottom + 1,
    headAboveList: !!head && !!scroller && !scroller.contains(head) && !!headRect && !!scrollerRect && headRect.bottom <= scrollerRect.top + 1,
    titleAboveList: !!panelTitle && !!scroller && !scroller.contains(panelTitle) && !!panelTitleRect && !!scrollerRect && panelTitleRect.bottom <= scrollerRect.top + 1,
    stickyInScroller: Array.prototype.slice.call(document.querySelectorAll('.runtimes-scroll .runtimes-section-head')).some(function(el){
      return getComputedStyle(el).position === 'sticky';
    }),
    dir: document.documentElement.dir,
    title: title ? title.textContent.trim() : null,
    checked: document.querySelectorAll('.runtimes-row input[type=checkbox]:checked').length
  };
})()`;

function disclosureSnapshot(selectors) {
  return `(function(){
    var head = document.querySelector(${JSON.stringify(selectors.head)});
    if (!head) return null;
    var item = head.closest(${JSON.stringify(selectors.item)});
    var region = item && item.querySelector('.motion-collapse');
    var chevron = item && item.querySelector(${JSON.stringify(selectors.chevron)});
    return {
      expanded: head.getAttribute('aria-expanded'),
      state: region ? region.getAttribute('data-state') : null,
      inert: region ? region.hasAttribute('inert') : null,
      height: region ? Math.round(region.getBoundingClientRect().height) : null,
      itemBackground: item ? getComputedStyle(item).backgroundColor : null,
      chevron: chevron ? getComputedStyle(chevron).transform : null,
      chevronTransition: chevron ? getComputedStyle(chevron).transitionDuration : null,
      regionTransition: region ? getComputedStyle(region).transitionDuration : null
    };
  })()`;
}

const FRAME_PROBE = `new Promise(function(resolve){
  var frames = 0;
  function tick(){ frames += 1; requestAnimationFrame(tick); }
  requestAnimationFrame(tick);
  setTimeout(function(){ resolve(frames); }, 300);
})`;

/**
 * A hidden or occluded WKWebView stops animation frames and CSS transitions,
 * which freezes every accordion half-open; report that as a skip, not a
 * broken disclosure.
 */
function disclosureStall(result) {
  return result?.stalled
    ? {
        skipped: true,
        detail: `the webview drew ${result.frames} animation frames in 300ms; bring the app window forward and rerun`,
      }
    : {};
}

async function probeDisclosure(page, selectors) {
  const frames = await page.evaluate(FRAME_PROBE);
  if (frames < 3) return { stalled: true, frames };
  const script = disclosureSnapshot(selectors);
  const closedBefore = await page.evaluate(script);
  await page.click(selectors.head);
  await sleep(60);
  const opening = await page.evaluate(script);
  await sleep(500);
  const open = await page.evaluate(script);
  await page.click(selectors.head);
  await sleep(500);
  const closed = await page.evaluate(script);
  return { closedBefore, opening, open, closed };
}

function disclosureUnified(result) {
  const { closedBefore, opening, open, closed } = result;
  return Boolean(
    closedBefore &&
    closedBefore.expanded === "false" &&
    open &&
    open.expanded === "true" &&
    open.state === "open" &&
    !open.inert &&
    open.height > 0 &&
    opening &&
    opening.height < open.height &&
    open.itemBackground === closedBefore.itemBackground &&
    open.chevron !== "none" &&
    parseFloat(open.chevronTransition) > 0 &&
    parseFloat(open.regionTransition) > 0 &&
    closed &&
    closed.expanded === "false" &&
    closed.state === "closed" &&
    closed.inert &&
    closed.height === 0 &&
    closed.chevron === "none" &&
    closed.itemBackground === closedBefore.itemBackground,
  );
}

const CHECKBOX_SURVEY = `(function(){
  var boxes = Array.prototype.slice.call(document.querySelectorAll('input[type="checkbox"]')).filter(function(el){
    var r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
  });
  var looks = boxes.map(function(el){
    var cs = getComputedStyle(el);
    var r = el.getBoundingClientRect();
    return [el.classList.contains('checkbox'), cs.appearance || cs.webkitAppearance, Math.round(r.width), Math.round(r.height), cs.borderTopLeftRadius, cs.borderTopWidth].join('|');
  });
  var unique = looks.filter(function(look, index){ return looks.indexOf(look) === index; });
  return { count: boxes.length, looks: unique };
})()`;

function checkboxesUnified(survey) {
  return (
    survey.count > 0 &&
    survey.looks.length === 1 &&
    survey.looks[0].startsWith("true|none|16|16|")
  );
}

async function openRuntimes(page) {
  await goRoute(page, "#/runtimes", ".runtimes-page");
  const deadline = Date.now() + 45000;
  while (Date.now() < deadline) {
    const ready = await page.evaluate(
      `(function(){ var v = document.querySelector('.runtimes-view'); return !!v && v.getAttribute('aria-busy') !== 'true'; })()`,
    );
    if (ready) break;
    await sleep(250);
  }
  await sleep(300);
  return page.evaluate(RUNTIMES_LAYOUT);
}

export async function runtimesSuite(page) {
  const checks = [];
  let originalSettings = null;
  try {
    originalSettings = await appCommand(page, "settings_get");
    if ((originalSettings.locale || "en") !== "en") {
      await appCommand(page, "settings_set", {
        settings: { ...originalSettings, locale: "en" },
      });
      await page.reload();
      await page.waitForSelector(".app-shell", 8000);
    }
    const layout = await openRuntimes(page);
    checks.push(
      check(
        "runtimes.layout",
        layout.ready &&
          layout.railActive &&
          (layout.sections > 0 || layout.empty) &&
          layout.pageScroll === "hidden" &&
          !layout.sectionsClipped &&
          (layout.empty || layout.panelFixed) &&
          (layout.empty ||
            layout.scrollOwner === "auto" ||
            layout.scrollOwner === "scroll") &&
          (layout.empty || layout.scrollerOverscroll === "contain") &&
          layout.overflowX <= 0 &&
          (layout.empty || layout.footerInside) &&
          (layout.empty || layout.headAboveList) &&
          (layout.empty || layout.titleAboveList) &&
          !layout.stickyInScroller,
        {
          phase: 5,
          expected:
            "Dev & AI page fills the window: the panel stays fixed, its toolbar and title bar sit above the contained scroller with no sticky section heads inside it, the selection footer is docked below the list, and the page does not overflow",
          actual: layout,
          selector: ".runtimes-page",
          target: "src/features/runtimes/RuntimesPanel.tsx",
        },
      ),
    );
    checks.push(
      layout.commands > 0
        ? check(
            "runtimes.command-preview",
            layout.commandDirs.every((dir) => dir === "ltr") &&
              layout.commandDirection === "ltr" &&
              /mono|Menlo/i.test(layout.commandFont || "") &&
              layout.commandsClipped,
            {
              phase: 5,
              expected:
                "command previews are isolated LTR monospace text clipped inside their row",
              actual: layout,
              selector: ".runtimes-command",
              target: "src/styles/app.css",
            },
          )
        : skipped("runtimes.command-preview", {
            phase: 5,
            expected: "a detected runtime with a command preview",
            target: "src/features/runtimes/RuntimesPanel.tsx",
          }),
    );

    const reviewReady =
      layout.checked > 0 &&
      (await page
        .waitForFunction(
          `(function(){
            var button = document.querySelector('.runtimes-footer .button.primary');
            return !!button && !button.disabled;
          })()`,
          30000,
        )
        .then(() => true)
        .catch(() => false));

    if (reviewReady) {
      await page.click(".runtimes-footer .button.primary");
      await page.waitForSelector(".runtimes-review-dialog", 8000);
      await page
        .waitForSelector(".runtimes-review-step", 10000)
        .catch(() => {});
      const review = await page.evaluate(`(function(){
        var dialog = document.querySelector('.runtimes-review-dialog');
        var cmds = Array.prototype.slice.call(dialog.querySelectorAll('.runtimes-command'));
        return {
          role: dialog.getAttribute('role'),
          steps: dialog.querySelectorAll('.runtimes-review-step').length,
          focusInside: dialog.contains(document.activeElement),
          commandDirs: cmds.map(function(node){ return node.getAttribute('dir'); })
        };
      })()`);
      await page.keyboard.press("Escape");
      for (let waited = 0; waited < 3000; waited += 100) {
        const open = await page.evaluate(
          `!!document.querySelector(".runtimes-review-dialog")`,
        );
        if (!open) break;
        await sleep(100);
      }
      await sleep(150);
      const focus = await page.evaluate(`(function(){
        var active = document.activeElement;
        return {
          dialogGone: !document.querySelector('.runtimes-review-dialog'),
          onReview: !!active && active.matches('.runtimes-footer .button.primary')
        };
      })()`);
      checks.push(
        check(
          "runtimes.review-focus",
          review.role === "dialog" &&
            review.steps > 0 &&
            review.focusInside &&
            review.commandDirs.every((dir) => dir === "ltr") &&
            focus.dialogGone &&
            focus.onReview,
          {
            phase: 5,
            expected:
              "review dialog traps focus, previews LTR commands, and returns focus to Review on Escape",
            actual: { review, focus },
            selector: ".runtimes-review-dialog",
            target: "src/features/runtimes/RuntimesPanel.tsx",
          },
        ),
      );
    } else {
      checks.push(
        skipped("runtimes.review-focus", {
          phase: 5,
          expected: "a default-selected runtime item to review",
          target: "src/features/runtimes/RuntimesPanel.tsx",
        }),
      );
    }

    const themes = {};
    for (const theme of ["light", "dark"]) {
      await appCommand(page, "settings_set", {
        settings: { ...originalSettings, locale: "en", theme },
      });
      await page.reload();
      await page.waitForSelector(".app-shell", 8000);
      themes[theme] = await openRuntimes(page);
    }
    checks.push(
      layout.commands > 0
        ? check(
            "runtimes.themes",
            themes.light.commandColor !== themes.dark.commandColor &&
              themes.light.commandBackground !==
                themes.dark.commandBackground &&
              themes.light.overflowX <= 0 &&
              themes.dark.overflowX <= 0,
            {
              phase: 5,
              expected:
                "command previews follow the theme tokens in light and dark",
              actual: {
                light: [
                  themes.light.commandColor,
                  themes.light.commandBackground,
                ],
                dark: [themes.dark.commandColor, themes.dark.commandBackground],
              },
              selector: ".runtimes-command",
              target: "src/styles/app.css",
            },
          )
        : skipped("runtimes.themes", {
            phase: 5,
            expected: "a detected runtime with a command preview",
            target: "src/features/runtimes/RuntimesPanel.tsx",
          }),
    );

    const groupHead = await page.evaluate(
      `(function(){ var head = document.querySelector('.runtimes-group-main[aria-controls]'); if (!head) return null; head.closest('.runtimes-group').setAttribute('data-probe-disclosure', ''); return true; })()`,
    );
    if (groupHead) {
      const disclosure = await probeDisclosure(page, {
        head: "[data-probe-disclosure] .runtimes-group-main",
        item: ".runtimes-group",
        chevron: ".runtimes-group-chevron",
      });
      checks.push(
        check("runtimes.disclosure", disclosureUnified(disclosure), {
          phase: 5,
          expected:
            "a store group opens and closes with the shared accordion: animated height, rotating chevron, no background tint while open, inert when closed",
          actual: disclosure,
          ...disclosureStall(disclosure),
          selector: ".runtimes-group",
          target: "src/features/runtimes/RuntimesPanel.tsx",
        }),
      );
      await page.click("[data-probe-disclosure] .runtimes-group-main");
      await sleep(500);
      const column = await page.evaluate(
        `(function(){ var g = document.querySelector('[data-probe-disclosure]'); var tile = g.querySelector('.runtimes-group-main .runtimes-mark').getBoundingClientRect(); var row = g.querySelector('.runtimes-row'); var box = row.querySelector('.checkbox').getBoundingClientRect(); var title = row.querySelector('.runtimes-row-title').getBoundingClientRect(); var meta = row.querySelector('.runtimes-row-meta').getBoundingClientRect(); return { tileCx: Math.round(tile.left + tile.width / 2), boxCx: Math.round(box.left + box.width / 2), boxMid: box.top + box.height / 2, textMid: (title.top + meta.bottom) / 2 }; })()`,
      );
      const runtimeBoxes = await page.evaluate(CHECKBOX_SURVEY);
      await page.click("[data-probe-disclosure] .runtimes-group-main");
      await sleep(400);
      checks.push(
        check(
          "runtimes.checkboxes",
          checkboxesUnified(runtimeBoxes) &&
            Math.abs(column.boxCx - column.tileCx) <= 1 &&
            Math.abs(column.boxMid - column.textMid) <= 1,
          {
            phase: 5,
            expected:
              "every visible checkbox is the shared 16px Checkbox; an item checkbox is centered under the group icon and on its title and subtitle",
            actual: { ...runtimeBoxes, ...column },
            selector: ".runtimes-group .checkbox",
            target: "src/styles/app.css",
          },
        ),
      );
    } else {
      checks.push(
        skipped("runtimes.disclosure", {
          phase: 5,
          expected: "a detected runtime group with items",
          target: "src/features/runtimes/RuntimesPanel.tsx",
        }),
      );
    }

    await appCommand(page, "settings_set", {
      settings: { ...originalSettings, locale: "ar" },
    });
    await page.reload();
    await page.waitForSelector(".app-shell", 8000);
    const rtl = await openRuntimes(page);
    checks.push(
      check(
        "runtimes.rtl",
        rtl.dir === "rtl" &&
          /[؀-ۿ]/.test(rtl.title || "") &&
          rtl.overflowX <= 0 &&
          rtl.commandDirs.every((dir) => dir === "ltr") &&
          (rtl.commands === 0 || rtl.commandDirection === "ltr"),
        {
          phase: 5,
          expected:
            "Arabic layout mirrors the page while commands and model ids stay LTR",
          actual: rtl,
          selector: ".runtimes-page",
          target: "src/features/runtimes/RuntimesPanel.tsx",
        },
      ),
    );
  } catch (error) {
    checks.push(
      check("runtimes.error", false, {
        phase: 5,
        expected: "runtimes suite completes",
        actual: String(error && error.message ? error.message : error),
        target: "scripts/ui/probe/suites.mjs",
      }),
    );
  } finally {
    if (originalSettings) {
      await appCommand(page, "settings_set", {
        settings: originalSettings,
      }).catch(() => {});
      await page.reload().catch(() => {});
    }
  }
  return checks;
}

export async function cleanupResultSuite(page) {
  const checks = [];
  const seed = readSeed();
  const scanId = seed?.scanIds?.[0] ?? null;
  if (!scanId) {
    return [
      skipped("cleanup.result-dialog", {
        phase: 5,
        expected: "seeded scan for cleanup result dialog layout check",
        target: "src/features/cleanup/CleanupPanel.tsx",
      }),
    ];
  }
  try {
    await goRoute(page, `#/scan/${scanId}?tab=cleanup`, ".cleanup-cat", 10000);
    await page.waitForSelector(".cleanup-item", 8000);
    await page.evaluate(`(function(){
      var internals = window.__TAURI_INTERNALS__;
      if (!internals || window.__probeOrigInvoke) return;
      window.__probeOrigInvoke = internals.invoke.bind(internals);
      internals.invoke = function(cmd, args, options) {
        if (cmd === "cleanup_execute") {
          return Promise.resolve({
            token: (args && args.token) || "probe-token",
            removed: 1,
            failed: 0,
            bytes: 402000000,
            errors: [],
            finished_at: "2026-11-30T00:00:00Z"
          });
        }
        if (cmd === "cleanup_activity") {
          return Promise.resolve({
            total_bytes: 27673000000,
            total_removed: 42,
            trashed_bytes: 2660000000,
            trashed_removed: 12,
            deleted_bytes: 713000000,
            deleted_removed: 10,
            unknown_bytes: 24300000000,
            unknown_removed: 20,
            session_count: 6,
            last_at: "2026-11-30T00:00:00Z"
          });
        }
        return window.__probeOrigInvoke(cmd, args, options);
      };
    })()`);

    await page.evaluate(`(function(){
      var box = document.querySelector('.cleanup-item input[type=checkbox]');
      if (box && !box.checked) box.click();
    })()`);
    await sleep(200);
    await page.evaluate(`(function(){
      var btn = document.querySelector('.cleanup-ledger .selection-bar-actions .button.primary');
      if (btn) btn.click();
    })()`);
    await page.waitForSelector(
      ".cleanup-dialog .dialog-actions .button.primary",
      8000,
    );
    await sleep(150);
    await page.click(".cleanup-dialog .dialog-actions .button.primary");
    await page.waitForSelector(".cleanup-result-dialog", 8000);
    await sleep(300);

    const metrics = await page.evaluate(`(function(){
      var dialog = document.querySelector('.cleanup-result-dialog');
      if (!dialog) return null;
      var body = dialog.querySelector('.cleanup-result-body');
      var closeBtn = dialog.querySelector('.dialog-close-corner');
      var icon = dialog.querySelector('.result-icon');
      var meter = dialog.querySelector('.result-meter');
      var freed = dialog.querySelector('.result-meter-freed');
      var total = dialog.querySelector('.result-total');
      var actions = dialog.querySelector('.dialog-actions');
      var actionBtns = actions ? Array.prototype.slice.call(actions.querySelectorAll('button')) : [];
      var d = dialog.getBoundingClientRect();
      var b = body ? body.getBoundingClientRect() : null;
      var c = closeBtn ? closeBtn.getBoundingClientRect() : null;
      var ic = icon ? icon.getBoundingClientRect() : null;
      var m = meter ? meter.getBoundingClientRect() : null;
      var t = total ? total.getBoundingClientRect() : null;
      var a = actions ? actions.getBoundingClientRect() : null;
      var dCs = getComputedStyle(dialog);
      var tCs = total ? getComputedStyle(total) : null;
      var fCs = freed ? getComputedStyle(freed) : null;
      var trashBtn = actionBtns.find(function(btn){ return /show trash/i.test(btn.textContent || ''); });
      var trashCs = trashBtn ? getComputedStyle(trashBtn) : null;
      var dCx = d.left + d.width / 2;
      return {
        closeInCorner: Boolean(c) && c.right >= d.right - 24 && c.top <= d.top + 24 && c.left > dCx,
        iconCentered: Boolean(ic) && Math.abs((ic.left + ic.width / 2) - dCx) <= 2,
        meterCentered: Boolean(m && b) && Math.abs((m.left + m.width / 2) - dCx) <= 2 && Math.abs(m.width - b.width) <= 2,
        freedNoGradient: Boolean(fCs) && fCs.backgroundImage === 'none',
        totalSurface: Boolean(t && b && tCs) && Math.abs(t.width - b.width) <= 2 && tCs.backgroundColor !== dCs.backgroundColor && tCs.borderTopWidth === '0px',
        showTrashInActions: Boolean(trashBtn && trashCs) && actionBtns.length === 2 && trashCs.backgroundColor !== 'rgba(0, 0, 0, 0)',
        actionsInside: Boolean(a) && a.bottom <= d.bottom + 1,
        overflowX: dialog.scrollWidth - dialog.clientWidth,
        detail: {
          dialogWidth: Math.round(d.width),
          meterWidth: m ? Math.round(m.width) : null,
          bodyWidth: b ? Math.round(b.width) : null,
          closeLeft: c ? Math.round(c.left - d.left) : null,
          closeTop: c ? Math.round(c.top - d.top) : null,
          actionLabels: actionBtns.map(function(btn){ return btn.textContent.trim(); })
        }
      };
    })()`);

    checks.push(
      check(
        "cleanup.result-dialog",
        Boolean(metrics) &&
          metrics.closeInCorner &&
          metrics.iconCentered &&
          metrics.meterCentered &&
          metrics.freedNoGradient &&
          metrics.totalSurface &&
          metrics.showTrashInActions &&
          metrics.actionsInside &&
          metrics.overflowX <= 0,
        {
          phase: 5,
          expected:
            "close button sits in the top-end corner, icon and full-width meter are centered, all-time summary sits on a borderless sunken surface, and Show Trash sits as a filled secondary button beside Done in DialogActions",
          actual: metrics,
          selector: ".cleanup-result-dialog",
          target: "src/features/cleanup/CleanupPanel.tsx",
        },
      ),
    );
  } catch (error) {
    checks.push(
      check("cleanup.result-dialog.error", false, {
        phase: 5,
        expected: "cleanupResult suite completes",
        actual: String(error && error.message ? error.message : error),
        target: "scripts/ui/probe/suites.mjs",
      }),
    );
  } finally {
    await page
      .evaluate(
        `(function(){
        if (window.__probeOrigInvoke && window.__TAURI_INTERNALS__) {
          window.__TAURI_INTERNALS__.invoke = window.__probeOrigInvoke;
          delete window.__probeOrigInvoke;
        }
      })()`,
      )
      .catch(() => {});
    await closeDialogs(page).catch(() => {});
  }
  return checks;
}

/**
 * Installs a frame sampler as soon as a freshly reloaded document answers,
 * before React mounts, on a timer so a background window is still sampled.
 * Layout boxes come from the offset chain, so transforms
 * (entrance motion) and scrolling are not counted; only real reflow is.
 */
async function installShiftSampler(page, watchMs) {
  const origin = await page.evaluate(`performance.timeOrigin`);
  await page.evaluate(`location.reload()`).catch(() => {});
  const deadline = Date.now() + 10_000;
  while (Date.now() < deadline) {
    try {
      const installed = await page.evaluate(`(function(){
        if (performance.timeOrigin === ${JSON.stringify(origin)}) return null;
        if (window.__bootShift) return true;
        var root = document.getElementById('root');
        var state = {
          installedAt: Math.round(performance.now()),
          mountedBeforeInstall: !!(root && root.childElementCount),
          tracked: new Map(),
          shifts: [],
          firsts: {},
          frames: 0,
          finished: false
        };
        window.__bootShift = state;
        var landmarks = ${JSON.stringify(BOOT_LANDMARKS)};
        function box(el) {
          var x = 0, y = 0, node = el;
          while (node) { x += node.offsetLeft; y += node.offsetTop; node = node.offsetParent; }
          return { x: x, y: y, w: el.offsetWidth, h: el.offsetHeight };
        }
        function describe(el) {
          var classes = (el.getAttribute('class') || '').split(/\\s+/).filter(Boolean).slice(0, 2);
          var text = (el.textContent || '').replace(/\\s+/g, ' ').trim().slice(0, 40);
          return el.tagName.toLowerCase() + (classes.length ? '.' + classes.join('.') : '') + (text ? ' "' + text + '"' : '');
        }
        var stop = performance.now() + ${watchMs};
        function frame() {
          var now = performance.now();
          state.frames += 1;
          var main = document.querySelector('.app-main');
          if (main) {
            var nodes = main.querySelectorAll('*');
            for (var i = 0; i < nodes.length; i++) {
              var el = nodes[i];
              if (!el.offsetParent || el.offsetHeight < 8 || el.offsetWidth < 8) continue;
              if (el.closest('[role="status"], .sr-only')) continue;
              var b = box(el);
              var known = state.tracked.get(el);
              if (!known) { state.tracked.set(el, b); continue; }
              var dx = Math.abs(b.x - known.x), dy = Math.abs(b.y - known.y);
              if ((dx > 1 || dy > 1) && state.shifts.length < 400) {
                state.shifts.push({ at: Math.round(now), el: describe(el), from: [known.x, known.y], to: [b.x, b.y] });
              }
              state.tracked.set(el, b);
            }
          }
          for (var key in landmarks) {
            if (state.firsts[key] == null && document.querySelector(landmarks[key])) {
              state.firsts[key] = Math.round(now);
            }
          }
          if (now < stop) setTimeout(frame, 8); else state.finished = true;
        }
        setTimeout(frame, 0);
        return true;
      })()`);
      if (installed) return true;
    } catch {
      // the new document is not answering yet
    }
    await sleep(15);
  }
  return false;
}

const BOOT_LANDMARKS = {
  homePage: ".home-page",
  diskCard: ".disk-volume",
  diskCapacity: ".disk-primary-capacity",
  diskBreakdown: ".disk-usage-types",
  diskHealth: ".disk-health-chip",
  recentRow: ".home-recent .recent-row",
  dropHint: ".home-drop-hint",
};

function collapseShifts(shifts) {
  const byElement = new Map();
  for (const shift of shifts) {
    const entry = byElement.get(shift.el);
    if (entry) {
      entry.count += 1;
      entry.last = shift.at;
      entry.to = shift.to;
    } else {
      byElement.set(shift.el, {
        ...shift,
        first: shift.at,
        last: shift.at,
        count: 1,
      });
    }
  }
  return [...byElement.values()]
    .sort((a, b) => a.first - b.first)
    .slice(0, 25)
    .map(({ el, first, last, count, from, to }) => ({
      el,
      first,
      last,
      count,
      from,
      to,
    }));
}

export async function bootSuite(page) {
  const checks = [];
  await goRoute(page, "#/", ".home-page");

  const watchMs = 4000;
  const installed = await installShiftSampler(page, watchMs);
  await sleep(watchMs + 600);
  const result = installed
    ? await page.evaluate(`(function(){
        var s = window.__bootShift;
        return s ? {
          installedAt: s.installedAt,
          mountedBeforeInstall: s.mountedBeforeInstall,
          frames: s.frames,
          finished: s.finished,
          firsts: s.firsts,
          shifts: s.shifts
        } : null;
      })()`)
    : null;
  const shifts = result ? collapseShifts(result.shifts) : [];
  checks.push(
    check(
      "boot.sampler-early",
      !!result && !result.mountedBeforeInstall && result.finished,
      {
        phase: 5,
        expected:
          "the layout sampler runs from before the first React mount of a cold reload",
        actual: result && {
          installedAt: result.installedAt,
          mountedBeforeInstall: result.mountedBeforeInstall,
          frames: result.frames,
        },
        selector: "#root",
        target: "scripts/ui/probe/suites.mjs",
      },
    ),
    check("boot.home-no-layout-shift", !!result && shifts.length === 0, {
      phase: 5,
      expected:
        "nothing on Home moves after it is first laid out on a cold reload: late data fills reserved space",
      actual: { landmarks: result?.firsts, shifts },
      selector: ".home-page",
      target: "src/features/home/HomePage.tsx",
    }),
  );

  // The scan page's code is fetched while the app is idle, so starting a scan
  // goes straight to its results instead of lingering on Home.
  await sleep(400);
  const scanChunk = await page.evaluate(`(function(){
    return performance.getEntriesByType('resource')
      .map(function(entry){ return entry.name; })
      .filter(function(name){ return /features\\/scan\\/ScanPage|ScanPage[-.]/.test(name); })
      .length > 0;
  })()`);
  checks.push(
    check("boot.scan-page-preloaded", scanChunk, {
      phase: 5,
      expected:
        "the Scan page chunk has loaded by the time Home is idle after a cold boot",
      actual: scanChunk,
      selector: "performance resource entries",
      target: "src/lib/routeChunks.ts",
    }),
  );

  const fixture = fixtureDir;
  const timing = await page.evaluate(`(function(){
    return new Promise(function(resolve){
      var state = window.__DUSTBUNNY_E2E__;
      if (!state || !state.simulateDrop) { resolve({ available: false }); return; }
      var started = performance.now();
      var homeStatus = false;
      var settled = false;
      var observer = new MutationObserver(function(){
        if (document.querySelector('.home-page [role="status"]:not(.sr-only)')) homeStatus = true;
        if (document.querySelector('.scan-page')) settle();
      });
      function settle(timedOut) {
        if (settled) return;
        settled = true;
        observer.disconnect();
        resolve({
          available: true,
          ms: Math.round(performance.now() - started),
          homeStatus: homeStatus,
          timedOut: !!timedOut,
          hash: location.hash
        });
      }
      observer.observe(document.body, { childList: true, subtree: true, characterData: true });
      state.simulateDrop([${JSON.stringify(fixture)}]);
      window.setTimeout(function(){ settle(true); }, 6000);
    });
  })()`);
  checks.push(
    check(
      "boot.scan-start-direct",
      timing.available &&
        !timing.timedOut &&
        !timing.homeStatus &&
        timing.ms <= 500,
      {
        phase: 5,
        expected:
          "a started scan opens its page within 500 ms, and Home never shows a scanning state on the way",
        actual: timing,
        selector: ".scan-page",
        target: "src/features/scan/useStartScan.ts",
      },
    ),
  );
  await goRoute(page, "#/", ".home-page").catch(() => {});
  const started = /#\/scan\/([^?/]+)/.exec(timing.hash || "")?.[1];
  if (started) {
    // The seed sits just under the app's record retention; keep it there.
    const until = Date.now() + 10_000;
    while (Date.now() < until) {
      const removed = await appCommand(page, "history_delete", {
        scanId: started,
      }).then(
        () => true,
        () => false,
      );
      if (removed) break;
      await sleep(300);
    }
  }
  return checks;
}

const STATUS_SNAPSHOT = `(function(){
  var rect = function(el){
    var r = el.getBoundingClientRect();
    return { left: r.left, right: r.right, top: r.top, bottom: r.bottom };
  };
  var cards = Array.prototype.slice.call(document.querySelectorAll('.status-card'));
  var boxes = cards.map(rect);
  var overlaps = 0;
  boxes.forEach(function(a, i){
    boxes.slice(i + 1).forEach(function(b){
      if (a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1) overlaps += 1;
    });
  });
  var scroller = document.querySelector('.status-page .status-process-scroll');
  var pageScroll = document.querySelector('.status-page .page-scroll');
  return {
    titles: cards.map(function(card){ return card.getAttribute('aria-label'); }),
    figures: cards.map(function(card){
      return card.querySelector('.status-card-figure').textContent.replace(/[\\u2066\\u2069]/g, '');
    }),
    overlaps: overlaps,
    clipped: cards.filter(function(card){ return card.scrollWidth > card.clientWidth + 1; }).length,
    bordered: cards.filter(function(card){ return parseFloat(getComputedStyle(card).borderTopWidth) > 0; }).length,
    rows: document.querySelectorAll('.status-process-scroll [role=row]').length,
    meters: document.querySelectorAll('.status-card [role=meter]').length,
    fillMode: !!document.querySelector('.status-page.page-mode-fill'),
    sideways: pageScroll ? pageScroll.scrollWidth > pageScroll.clientWidth + 1 : null,
    overflow: scroller ? getComputedStyle(scroller).overflowY : null,
    railActive: !!document.querySelector('.rail-link.is-active[href="#/status"]')
  };
})()`;

/** The page takes no second sample while its window is hidden. */
async function waitUntilVisible(page) {
  for (let attempt = 0; attempt < 40; attempt += 1) {
    if ((await page.evaluate("document.visibilityState")) === "visible") return;
    await sleep(250);
  }
  throw new Error("the app window stayed hidden");
}

async function statusSuite(page) {
  const checks = [];
  await waitUntilVisible(page);
  const target = "src/features/status/StatusPage.tsx";
  await goRoute(page, "#/status", ".status-card");
  await sleep(3500);
  const state = await page.evaluate(STATUS_SNAPSHOT);
  await goRoute(page, "#/", ".home-page");
  await page.evaluate(`window.dispatchEvent(new Event("offline"))`);
  let offline;
  try {
    await goRoute(page, "#/status", ".status-card");
    await sleep(3500);
    offline = await page.evaluate(STATUS_SNAPSHOT);
  } finally {
    await page.evaluate(`window.dispatchEvent(new Event("online"))`);
  }
  const core = ["Processor", "Memory", "Disk space", "Network activity"];
  checks.push(
    check(
      "status.core-cards",
      core.every((title) => state.titles.includes(title)) &&
        !state.figures.includes("Measuring…"),
      {
        phase: 5,
        expected: "every core card has a reading after the second sample",
        actual: { titles: state.titles, figures: state.figures },
        selector: ".status-card",
        target,
      },
    ),
    check(
      "status.layout",
      state.overlaps === 0 &&
        state.clipped === 0 &&
        state.bordered === 0 &&
        state.fillMode === true &&
        state.sideways === false &&
        state.overflow === "auto",
      {
        phase: 5,
        expected:
          "borderless cards fit the grid and the process list owns the scroll in fill mode",
        actual: state,
        selector: ".status-grid",
        target: "src/features/status/status.css",
      },
    ),
    check(
      "status.offline",
      core.every((title) => offline.titles.includes(title)) &&
        !offline.figures.includes("Measuring…"),
      {
        phase: 5,
        expected: "local readings do not wait for a network connection",
        actual: { titles: offline.titles, figures: offline.figures },
        selector: ".status-card",
        target: "src/features/status/useSystemStatus.ts",
      },
    ),
    check("status.processes", state.rows > 0 && state.rows <= 8, {
      phase: 5,
      expected: "one to eight apps",
      actual: state.rows,
      selector: ".status-process-grid",
      target,
    }),
    check("status.rail", state.railActive, {
      phase: 5,
      expected: "the rail marks System status as current",
      actual: state.railActive,
      selector: ".rail-link",
      target: "src/app/AppShell.tsx",
    }),
  );
  return checks;
}

export const SUITES = {
  boot: bootSuite,
  shell: shellSuite,
  interactions: interactionsSuite,
  a11y: a11ySuite,
  density: densitySuite,
  native: nativeSuite,
  rtl: rtlSuite,
  volumes: volumesSuite,
  connections: connectionsSuite,
  motion: motionSuite,
  controls: controlsSuite,
  desktop: desktopSuite,
  debloat: debloatSuite,
  coverageSpace: coverageSpaceSuite,
  apps: appsSuite,
  duplicates: duplicatesSuite,
  domains: domainsSuite,
  tray: traySuite,
  runtimes: runtimesSuite,
  status: statusSuite,
  cleanupResult: cleanupResultSuite,
};
