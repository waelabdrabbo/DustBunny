import { check, skipped } from "../lib/checks.mjs";
import { appCommand, evaluate, goRoute, sleep, waitFor, windowInfo } from "../lib/client.mjs";
import { readSeed } from "../lib/paths.mjs";
import {
  activeElementScript,
  ariaTreeScript,
  contextMenuScript,
  domTreeScript,
  scrollbarScript,
  styleMapScript,
} from "./injected.mjs";

const CURRENT_PLATFORM = process.platform === "darwin" ? "macos" : process.platform;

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

async function ensureScan(page) {
  const scanId = firstScanId();
  if (!scanId) return null;
  await goRoute(page, `#/scan/${scanId}?tab=results`, ".scan-tabs");
  await page.click("#scan-tab-results");
  await sleep(250);
  return scanId;
}

async function openSearch(page) {
  await page.keyboard.press(`${primaryMod()}+k`);
  await page.waitForSelector('[role="dialog"]', 4000);
  await sleep(200);
}

async function closeDialogs(page) {
  for (let i = 0; i < 3; i += 1) {
    const count = await page.evaluate(`document.querySelectorAll('[role="dialog"]').length`);
    if (!count) return;
    await page.keyboard.press("Escape");
    await sleep(200);
  }
}

export async function shellSuite(page) {
  const checks = [];
  await goRoute(page, "#/", ".home-page");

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
    var homeSummary = document.querySelector('.home-summary');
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
      pageAnimation: page ? getComputedStyle(page).animationName : null,
      pagePaddingTop: page ? parseFloat(getComputedStyle(page).paddingBlockStart) : null,
      titleSize: title ? parseFloat(getComputedStyle(title).fontSize) : null,
      radiusLg: rs.getPropertyValue('--radius-lg').trim(),
      homeHero: !!homeHero,
      homeSummary: !!homeSummary,
      scrollbarRules: 0
    };
  })()`);

  const scrollbar = await page.evaluate(scrollbarScript());
  data.scrollbarRules = scrollbar.rules.length;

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
    check("rail-link.cursor", data.linkCursor === "default", {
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
    check("page.entry-animation", data.pageAnimation === "none", {
      phase: 5,
      expected: "none",
      actual: data.pageAnimation,
      selector: ".page",
      target: "src/styles/app.css",
    }),
    check("display-title.size", data.titleSize != null && data.titleSize <= 36, {
      phase: 5,
      expected: "<= 36px",
      actual: data.titleSize,
      selector: ".display-title",
      target: "src/styles/app.css",
    }),
    check("home.compact-summary", !data.homeHero && data.homeSummary, {
      phase: 5,
      expected: "home-hero removed, home-summary present",
      actual: { homeHero: data.homeHero, homeSummary: data.homeSummary },
      selector: ".home-hero",
      target: "src/features/home/HomePage.tsx",
    }),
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
    check("titlebar.drag-strip-height", data.dragRect != null && Math.abs(data.dragRect.height - 38) <= 2, {
      phase: 3,
      expected: "38px",
      actual: data.dragRect?.height ?? null,
      selector: "[data-tauri-drag-region]",
      target: "src/styles/app.css",
    }),
    check("rail.titlebar-inset", data.railPaddingTop != null && data.railPaddingTop >= 56, {
      phase: 3,
      expected: ">= 56px",
      actual: data.railPaddingTop,
      selector: ".rail",
      target: "src/styles/app.css",
    }),
    check("caption.custom-buttons", data.captionButtons === 0, {
      phase: 0,
      expected: 0,
      actual: data.captionButtons,
      selector: "[data-window-control]",
      target: "native frame",
    }),
    check("rail.width", data.railWidth != null && data.railWidth >= 196 && data.railWidth <= 220, {
      phase: 5,
      expected: "196–220px",
      actual: data.railWidth,
      selector: ".rail",
      target: "src/styles/app.css",
    }),
    check("button.height", data.buttonHeight != null && data.buttonHeight <= 34, {
      phase: 5,
      expected: "<= 34px",
      actual: data.buttonHeight,
      selector: ".button",
      target: "src/styles/app.css",
    }),
    check("radius.large", data.radiusLg === "10px" || data.radiusLg === "8px", {
      phase: 5,
      expected: "8–10px",
      actual: data.radiusLg,
      selector: ":root",
      target: "src/styles/app.css",
    }),
  );

  return checks;
}

export async function interactionsSuite(page) {
  const checks = [];
  const mod = primaryMod();

  await goRoute(page, "#/", ".app-shell");

  await page.keyboard.press(`${mod}+,`);
  await sleep(400);
  const settingsHash = await page.evaluate("location.hash");
  checks.push(
    check("shortcut.settings", settingsHash.includes("/settings"), {
      phase: 0,
      expected: "#/settings",
      actual: settingsHash,
      target: "src/app/App.tsx",
    }),
  );
  await goRoute(page, "#/", ".app-shell");

  await openSearch(page);
  const searchOpen = await page.evaluate(`document.querySelectorAll('[role="dialog"]').length > 0`);
  await page.keyboard.press("Escape");
  await sleep(300);
  const searchClosed = await page.evaluate(`document.querySelectorAll('[role="dialog"]').length === 0`);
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

  // Global shortcuts must not leak through an open modal.
  await page.keyboard.press(`${mod}+o`);
  await page.waitForSelector(".scan-wizard", 4000);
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

  // Single-letter shortcuts must ignore a focused <select>.
  const scanId = await ensureScan(page);
  if (scanId) {
    await page.click(".segmented button:nth-child(2)");
    await sleep(250);
    const beforeChart = await page.evaluate(
      `(function(){ var b=document.querySelector('.segmented button.is-active'); return b?b.textContent.trim():null; })()`,
    );
    await page.focus(".explorer-controls select");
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
        selector: ".explorer-controls select",
        target: "src/features/scan/ScanPage.tsx",
      }),
    );
  } else {
    checks.push(skipped("shortcut.select-typing", { phase: 2, target: "src/features/scan/ScanPage.tsx" }));
  }

  // Context menu: suppressed web menu, recorded native model.
  await goRoute(page, "#/history", ".history-card");
  await page.evaluate(`(function(){
    window.__DUSTBUNNY_E2E__ = window.__DUSTBUNNY_E2E__ || {};
    window.__DUSTBUNNY_E2E__.suppressNativeMenu = true;
    window.__DUSTBUNNY_E2E__.lastContextMenu = null;
  })()`);
  const contextResult = await page.evaluate(contextMenuScript(".history-card"));
  await sleep(300);
  const contextModel = await page.evaluate(`window.__DUSTBUNNY_E2E__ && window.__DUSTBUNNY_E2E__.lastContextMenu`);
  checks.push(
    check("contextmenu.suppressed", contextResult?.defaultPrevented === true, {
      phase: 2,
      expected: true,
      actual: contextResult?.defaultPrevented ?? null,
      selector: ".history-card",
      target: "src/main.tsx",
    }),
    check(
      "contextmenu.native-model",
      !!contextModel && Array.isArray(contextModel.items) && contextModel.items.length >= 2,
      {
        phase: 2,
        expected: ">= 2 items",
        actual: contextModel,
        selector: ".history-card",
        target: "src/lib/native-context-menu.ts",
      },
    ),
  );

  // Native confirmation instead of window.confirm.
  await page.evaluate(`(function(){
    window.__UI_CONFIRM_CALLED__ = false;
    window.confirm = function(){ window.__UI_CONFIRM_CALLED__ = true; return false; };
    window.__DUSTBUNNY_E2E__ = window.__DUSTBUNNY_E2E__ || {};
    window.__DUSTBUNNY_E2E__.suppressNativeDialog = true;
    window.__DUSTBUNNY_E2E__.lastConfirm = null;
  })()`);
  try {
    await page.click(".history-card-actions .icon-button.danger");
    await sleep(350);
  } catch {
    // the card may be gone after a previous interaction
  }
  const confirmState = await page.evaluate(`(function(){
    return {
      webConfirm: !!window.__UI_CONFIRM_CALLED__,
      nativeConfirm: window.__DUSTBUNNY_E2E__ ? window.__DUSTBUNNY_E2E__.lastConfirm : null
    };
  })()`);
  checks.push(
    check(
      "dialog.confirm-native",
      confirmState.nativeConfirm != null && confirmState.webConfirm === false,
      {
        phase: 2,
        expected: "native confirm recorded, window.confirm untouched",
        actual: confirmState,
        selector: ".history-card-actions .icon-button.danger",
        target: "src/features/history/HistoryPage.tsx",
      },
    ),
  );

  // Arrow-key navigation on history cards.
  await page.focus(".history-card-main");
  await page.keyboard.press("ArrowDown");
  await sleep(200);
  const focusedCard = await page.evaluate(activeElementScript());
  checks.push(
    check(
      "list.arrow-navigation",
      focusedCard != null &&
        focusedCard.tag === "button" &&
        /history-card-main/.test(focusedCard.className || ""),
      {
        phase: 2,
        expected: "second history card focused",
        actual: focusedCard,
        selector: ".history-card-main",
        target: "src/features/history/HistoryPage.tsx",
      },
    ),
  );

  // Cleanup review shortcut advertised in the sheet.
  if (scanId) {
    await goRoute(page, `#/scan/${scanId}?tab=cleanup`, ".cleanup-item", 8000);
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
    await closeDialogs(page);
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
    checks.push(skipped("shortcut.cleanup-review", { phase: 2, target: "src/features/cleanup/CleanupPanel.tsx" }));
  }

  // Folder drops open the scan wizard with the dropped roots.
  const dragState = await page.evaluate(`(function(){
    var state = window.__DUSTBUNNY_E2E__;
    if (!state || !state.simulateDrag || !state.simulateDrop) return { available: false };
    state.simulateDrag(true);
    return { available: true };
  })()`);
  await sleep(150);
  const overlayVisible = await page.evaluate(`!!document.querySelector('.drop-overlay')`);
  const dropState = await page.evaluate(`(function(){
    var state = window.__DUSTBUNNY_E2E__;
    if (!state || !state.simulateDrop) return { available: false };
    state.simulateDrop(['/tmp/dustbunny-ui/fixture']);
    return { available: true };
  })()`);
  await sleep(300);
  let wizardRoots = [];
  if (dropState.available) {
    try {
      await page.waitForSelector(".scan-wizard", 3000);
      wizardRoots = await page.evaluate(
        `Array.from(document.querySelectorAll('.root-path')).map(function(el){ return el.textContent; })`,
      );
    } catch {
      wizardRoots = [];
    }
    await closeDialogs(page);
  }
  checks.push(
    check("drop.overlay", dragState.available && overlayVisible, {
      phase: 4,
      expected: "drop overlay visible while dragging",
      actual: { available: dragState.available, overlayVisible },
      selector: ".drop-overlay",
      target: "src/components/DropOverlay.tsx",
    }),
    check(
      "drop.opens-wizard",
      dropState.available && wizardRoots.some((root) => String(root).includes("fixture")),
      {
        phase: 4,
        expected: "wizard prefilled with the dropped folder",
        actual: wizardRoots,
        selector: ".scan-wizard",
        target: "src/lib/useDragDrop.ts",
      },
    ),
  );

  return checks;
}

export async function a11ySuite(page) {
  const checks = [];
  await ensureScan(page);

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
  const tabsWithControls = tabs.filter((tab) => tab.controls && tab.panelExists).length;
  checks.push(
    check("tabs.aria-controls", tabs.length >= 4 && tabsWithControls === tabs.length, {
      phase: 2,
      expected: `${tabs.length} tabs with resolvable aria-controls`,
      actual: tabs,
      selector: '[role="tab"]',
      target: "src/features/scan/ScanPage.tsx",
    }),
    check("tabs.tabpanel", await page.evaluate(`document.querySelectorAll('[role="tabpanel"]').length > 0`), {
      phase: 2,
      expected: true,
      actual: await page.evaluate(`document.querySelectorAll('[role="tabpanel"]').length`),
      selector: '[role="tabpanel"]',
      target: "src/features/scan/ScanPage.tsx",
    }),
  );

  await page.focus('[role="tab"]');
  await page.keyboard.press("ArrowRight");
  await sleep(200);
  const focusedTab = await page.evaluate(activeElementScript());
  checks.push(
    check(
      "tabs.arrow-navigation",
      focusedTab != null && focusedTab.role === "tab" && focusedTab.selected === "true",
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
    check("search.combobox-role", search.hasInput && search.inputRole === "combobox", {
      phase: 2,
      expected: "combobox",
      actual: search,
      selector: ".search-bar input",
      target: "src/features/search/SearchOverlay.tsx",
    }),
    check("search.activedescendant", !!search.activeId, {
      phase: 2,
      expected: "aria-activedescendant set",
      actual: search,
      selector: ".search-bar input",
      target: "src/features/search/SearchOverlay.tsx",
    }),
    check("search.option-ids", search.optionCount > 0 && search.optionIds.every(Boolean), {
      phase: 2,
      expected: "every option has an id",
      actual: search,
      selector: '[role="option"]',
      target: "src/features/search/SearchOverlay.tsx",
    }),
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

  const aria = await page.evaluate(ariaTreeScript({ selector: ".app-shell", maxNodes: 250 }));
  const flags = (aria.tree || "")
    .split("\n")
    .filter((line) => /\[unnamed\]|\[tab-without-controls\]|\[nested-interactive/.test(line));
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

export async function densitySuite(page) {
  const checks = [];
  await goRoute(page, "#/", ".home-page");

  const home = await page.evaluate(`(function(){
    var cs = getComputedStyle(document.documentElement);
    var title = document.querySelector('.display-title');
    var page = document.querySelector('.page');
    var buttons = Array.from(document.querySelectorAll('.button')).filter(function(b){return b.offsetWidth>0;});
    var button = buttons[0];
    var field = document.querySelector('.field');
    return {
      titleSize: title ? parseFloat(getComputedStyle(title).fontSize) : null,
      pagePaddingTop: page ? parseFloat(getComputedStyle(page).paddingBlockStart) : null,
      buttonHeight: button ? button.getBoundingClientRect().height : null,
      buttonRadius: button ? getComputedStyle(button).borderRadius : null,
      fieldHeight: field ? field.getBoundingClientRect().height : null,
      titlebarHeight: parseFloat(cs.getPropertyValue('--titlebar-height')) || 0,
      radiusSm: cs.getPropertyValue('--radius-sm').trim(),
      radiusLg: cs.getPropertyValue('--radius-lg').trim(),
      railWidth: (function(){ var r=document.querySelector('.rail'); return r?r.getBoundingClientRect().width:null; })(),
      hero: !!document.querySelector('.home-hero'),
      summary: !!document.querySelector('.home-summary')
    };
  })()`);

  checks.push(
    check("density.title-size", home.titleSize != null && home.titleSize <= 36, {
      phase: 5,
      expected: "<= 36px",
      actual: home.titleSize,
      selector: ".display-title",
      target: "src/styles/app.css",
    }),
    check(
      "density.page-padding",
      home.pagePaddingTop != null && home.pagePaddingTop <= 36 + home.titlebarHeight,
      {
        phase: 5,
        expected: "<= 36px plus the overlay title bar",
        actual: home.pagePaddingTop,
        selector: ".page",
        target: "src/styles/app.css",
      },
    ),
    check("density.button-height", home.buttonHeight != null && home.buttonHeight <= 34, {
      phase: 5,
      expected: "<= 34px",
      actual: home.buttonHeight,
      selector: ".button",
      target: "src/styles/app.css",
    }),
    check("density.radii", home.radiusLg === "10px", {
      phase: 5,
      expected: "10px",
      actual: { lg: home.radiusLg, sm: home.radiusSm },
      selector: ":root",
      target: "src/styles/app.css",
    }),
    check("density.rail-width", home.railWidth != null && home.railWidth <= 220, {
      phase: 5,
      expected: "<= 220px",
      actual: home.railWidth,
      selector: ".rail",
      target: "src/styles/app.css",
    }),
    check("density.home-summary", !home.hero && home.summary, {
      phase: 5,
      expected: "compact summary",
      actual: home,
      selector: ".home-summary",
      target: "src/features/home/HomePage.tsx",
    }),
  );

  const scanId = await ensureScan(page);
  if (scanId) {
    const separator = await page.evaluate(`document.querySelectorAll('[role="separator"]').length`);
    checks.push(
      check("density.splitter", separator >= 1, {
        phase: 5,
        expected: ">= 1",
        actual: separator,
        selector: '[role="separator"]',
        target: "src/components/SplitResizer.tsx",
      }),
    );
    if (separator >= 1) {
      try {
        const before = await page.evaluate(
          `parseInt(document.querySelector('[role="separator"]').getAttribute('aria-valuenow'), 10)`,
        );
        await page.focus('[role="separator"]');
        await page.keyboard.press("ArrowLeft");
        await sleep(200);
        const after = await page.evaluate(
          `parseInt(document.querySelector('[role="separator"]').getAttribute('aria-valuenow'), 10)`,
        );
        const stored = await page.evaluate(
          `Number(localStorage.getItem('dustbunny.inspectorWidth'))`,
        );
        checks.push(
          check("density.splitter-keyboard", after !== before && stored === after, {
            phase: 5,
            expected: "ArrowLeft narrows the inspector and persists the width",
            actual: { before, after, stored },
            selector: '[role="separator"]',
            target: "src/components/SplitResizer.tsx",
          }),
        );
      } catch (error) {
        checks.push(
          skipped("density.splitter-keyboard", { phase: 5, detail: String(error) }),
        );
      }
    }
  }

  // 980px minimum width must not collapse the sidebar into a mobile rail.
  try {
    await appCommand(page, "dev_set_window_size", { width: 980, height: 640 });
    await sleep(700);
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
      check("density.narrow-rail", narrow.labelVisible && narrow.wordmarkVisible, {
        phase: 5,
        expected: "rail labels visible at 980px",
        actual: narrow,
        selector: ".rail",
        target: "src/styles/app.css",
      }),
      check(
        "density.narrow-split",
        narrow.inspectorVisible &&
          narrow.explorerColumns != null &&
          narrow.explorerColumns.split(/\s+/).filter(Boolean).length >= 2,
        {
          phase: 5,
          expected: "inspector remains beside the chart at 980px",
          actual: narrow,
          selector: ".explorer-body",
          target: "src/styles/app.css",
        },
      ),
    );
  } finally {
    try {
      await appCommand(page, "dev_set_window_size", { width: 1440, height: 900 });
      await sleep(500);
    } catch {
      // app may be gone; nothing to restore
    }
  }

  // Manual rail collapse must be available and reversible.
  await goRoute(page, "#/", ".home-page");
  try {
    await page.click(".rail-collapse");
    await sleep(250);
    const collapsed = await page.evaluate(`(function(){
      var rail = document.querySelector('.rail');
      var label = document.querySelector('.rail-link span');
      return {
        className: rail ? rail.className : null,
        width: rail ? rail.getBoundingClientRect().width : null,
        labelVisible: label ? label.getBoundingClientRect().width > 0 : false
      };
    })()`);
    await page.click(".rail-collapse");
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
          expanded === false,
        {
          phase: 5,
          expected: "collapses to 64px and expands again",
          actual: { collapsed, expanded },
          selector: ".rail-collapse",
          target: "src/app/AppShell.tsx",
        },
      ),
    );
  } catch (error) {
    checks.push(skipped("density.rail-collapse", { phase: 5, detail: String(error) }));
  }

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
    check("native.drag-strip", attrs.strip != null && Math.abs(attrs.strip.height - 38) <= 2, {
      phase: 3,
      expected: "38px drag strip",
      actual: attrs.strip,
      selector: "[data-tauri-drag-region]",
      target: "src/components/WindowDragStrip.tsx",
    }),
    check("native.menu-model", attrs.menu != null && Array.isArray(attrs.menu.sections), {
      phase: 3,
      expected: "menu model recorded",
      actual: attrs.menu,
      selector: "native",
      target: "src/lib/native-menu.ts",
    }),
  );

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
    checks.push(skipped("native.theme-sync", { phase: 3, detail: String(error) }));
  }

  // Close-to-hide and geometry restore, only once vibrancy means the macOS
  // close handler is in place (otherwise closing would quit the app).
  if (attrs.material === "vibrancy") {
    try {
      await appCommand(page, "dev_set_window_size", { width: 1200, height: 780 });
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
      checks.push(skipped("native.close-hide", { phase: 3, detail: String(error) }));
      checks.push(skipped("native.reopen", { phase: 3, detail: String(error) }));
    }
  } else {
    checks.push(skipped("native.close-hide", { phase: 3 }));
    checks.push(skipped("native.reopen", { phase: 3 }));
  }

  return checks;
}

export const SUITES = {
  shell: shellSuite,
  interactions: interactionsSuite,
  a11y: a11ySuite,
  density: densitySuite,
  native: nativeSuite,
};
