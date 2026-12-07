#!/usr/bin/env node
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { appCommand, goRoute, sleep, withPage } from "../lib/client.mjs";
import { check, summarize, writeResult } from "../lib/checks.mjs";
import { latestRoot, readSeed, resultsRoot } from "../lib/paths.mjs";
import {
  activeElementScript,
  ariaTreeScript,
  clearHighlightScript,
  domTreeScript,
  highlightScript,
  styleMapScript,
} from "./injected.mjs";
import { PROBE_WINDOW, SUITES } from "./suites.mjs";

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    mode: { type: "string", default: "tauri" },
    suite: { type: "string" },
    phase: { type: "string", default: "99" },
    selectors: { type: "string" },
    selector: { type: "string" },
    depth: { type: "string", default: "4" },
    route: { type: "string" },
    theme: { type: "string" },
    width: { type: "string" },
    height: { type: "string", default: "900" },
    name: { type: "string" },
    value: { type: "string" },
    script: { type: "string" },
    path: { type: "string" },
    button: { type: "string", default: "left" },
    soft: { type: "boolean", default: false },
    json: { type: "boolean", default: false },
  },
});

const command = positionals[0] || "connect";
const phase = Number(values.phase);

function print(value) {
  process.stdout.write(`${JSON.stringify(value, null, 2)}\n`);
}

function artifactDir() {
  const stamp = new Date().toISOString().replace(/[:.]/g, "-");
  const dir = join(resultsRoot, "artifacts", stamp);
  mkdirSync(dir, { recursive: true });
  return dir;
}

async function connectAnd(fn) {
  return withPage(async ({ page, session, socket }) =>
    fn({ page, session, socket }),
  );
}

async function setAppTheme(page, theme) {
  const settings = await appCommand(page, "settings_get");
  if (!settings || settings.theme === theme) return settings;
  settings.theme = theme;
  await appCommand(page, "settings_set", { settings });
  await page.reload();
  await page.waitForSelector(".app-shell", 8000);
  await sleep(600);
  return settings;
}

async function resize(page, width, height) {
  if (!width) return;
  await appCommand(page, "dev_set_window_size", {
    width: Number(width),
    height: Number(height),
  });
  await sleep(600);
}

async function commandConnect() {
  const payload = await connectAnd(async ({ page, session, socket }) => {
    const info = await appCommand(page, "app_info");
    const window = await appCommand(page, "dev_window_info").catch((error) => ({
      error: String(error),
    }));
    return {
      socket,
      session,
      url: await page.url(),
      title: await page.title(),
      app: info,
      window,
    };
  });
  print(payload);
}

async function commandStyles() {
  const selectors = (
    values.selectors || "body,.app-shell,.rail,.app-main,button"
  )
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
  const payload = await connectAnd(async ({ page }) => {
    const styles = await page.evaluate(styleMapScript(selectors));
    return { selectors, styles };
  });
  print(payload);
}

async function commandDom() {
  const payload = await connectAnd(async ({ page }) => {
    return page.evaluate(
      domTreeScript({
        selector: values.selector || "body",
        depth: Number(values.depth),
      }),
    );
  });
  print(payload);
}

async function commandAria() {
  const payload = await connectAnd(async ({ page }) => {
    return page.evaluate(
      ariaTreeScript({ selector: values.selector || "body" }),
    );
  });
  print(payload);
}

async function commandHighlight() {
  const selectors = (values.selectors || ".rail,.page-head")
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
  const dir = artifactDir();
  const payload = await connectAnd(async ({ page }) => {
    const boxes = await page.evaluate(highlightScript(selectors));
    await sleep(200);
    const path = join(dir, values.name || "highlight.png");
    await page.screenshot({ path });
    await page.evaluate(clearHighlightScript());
    return { selectors, boxes, artifact: path };
  });
  print(payload);
}

async function commandShot() {
  const dir = artifactDir();
  const payload = await connectAnd(async ({ page }) => {
    if (values.theme) await setAppTheme(page, values.theme);
    if (values.width) {
      // the window width is applied before the route so layout is stable
      await resize(page, values.width, values.height);
    }
    if (values.route) {
      await goRoute(page, values.route, null);
      await sleep(500);
    }
    const name =
      values.name ||
      `shot-${values.theme || "current"}-${values.width || "default"}`;
    const path = join(dir, `${name}.png`);
    await page.screenshot({ path });
    return {
      path,
      url: await page.url(),
      theme: await page.evaluate("document.documentElement.dataset.theme"),
      innerWidth: await page.evaluate("window.innerWidth"),
      innerHeight: await page.evaluate("window.innerHeight"),
    };
  });
  print(payload);
}

async function commandPress() {
  const key = positionals[1] || values.selector;
  if (!key) throw new Error('usage: ui:probe press "Meta+k"');
  const payload = await connectAnd(async ({ page }) => {
    await page.keyboard.press(key);
    await sleep(350);
    return {
      key,
      hash: await page.evaluate("location.hash"),
      active: await page.evaluate(activeElementScript()),
      dialogs: await page.evaluate(
        `document.querySelectorAll('[role="dialog"]').length`,
      ),
    };
  });
  print(payload);
}

async function commandEval() {
  const script = values.script ?? positionals[1];
  if (!script)
    throw new Error('usage: ui:probe eval --script "document.title"');
  const payload = await connectAnd(async ({ page }) => ({
    script,
    result: await page.evaluate(script),
  }));
  print(payload);
}

async function commandFill() {
  const selector = values.selector;
  const value = values.value ?? positionals[1] ?? "";
  if (!selector)
    throw new Error(
      'usage: ui:probe fill --selector ".search-bar input" --value "photo"',
    );
  const payload = await connectAnd(async ({ page }) => {
    await page.fill(selector, value);
    await sleep(500);
    return {
      selector,
      value,
      active: await page.evaluate(activeElementScript()),
      dialogs: await page.evaluate(
        `document.querySelectorAll('[role="dialog"]').length`,
      ),
    };
  });
  print(payload);
}

async function commandClick() {
  const selector = values.selector;
  if (!selector)
    throw new Error('usage: ui:probe click --selector ".history-card"');
  const payload = await connectAnd(async ({ page }) => {
    if (values.button === "right") {
      const result = await page.evaluate(
        `(function(){
          var el = document.querySelector(${JSON.stringify(selector)});
          if (!el) return { error: "not found" };
          el.scrollIntoView({ block: "center" });
          var rect = el.getBoundingClientRect();
          var event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: rect.left + 12, clientY: rect.top + 12, button: 2 });
          el.dispatchEvent(event);
          return { defaultPrevented: event.defaultPrevented, rect: { x: rect.left, y: rect.top, width: rect.width, height: rect.height } };
        })()`,
      );
      await sleep(350);
      const contextMenu = await page.evaluate(`(function(){
        var menu = document.querySelector('[role="menu"]');
        if (!menu) return null;
        var rect = menu.getBoundingClientRect();
        return {
          items: Array.prototype.map.call(
            menu.querySelectorAll('[role="menuitem"]'),
            function (item) {
              return {
                label: item.textContent.trim(),
                disabled: item.hasAttribute('data-disabled'),
              };
            },
          ),
          rect: { x: rect.left, y: rect.top, width: rect.width, height: rect.height },
        };
      })()`);
      await page.keyboard.press("Escape");
      await sleep(150);
      return {
        selector,
        button: "right",
        result,
        contextMenu,
        dialogs: await page.evaluate(
          `document.querySelectorAll('[role="dialog"]').length`,
        ),
      };
    }
    await page.click(selector);
    await sleep(350);
    return {
      selector,
      button: "left",
      hash: await page.evaluate("location.hash"),
      active: await page.evaluate(activeElementScript()),
    };
  });
  print(payload);
}

async function commandProbe() {
  const suites = (values.suite || "shell")
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
  const results = [];
  const startedAt = new Date().toISOString();

  for (const name of suites) {
    const suite = SUITES[name];
    if (!suite) {
      results.push({
        suite: name,
        checks: [
          check(`suite.${name}`, false, {
            expected: "known suite",
            actual: Object.keys(SUITES),
            target: "scripts/ui/probe/suites.mjs",
          }),
        ],
      });
      continue;
    }
    try {
      const checks = await connectAnd(async ({ page }) => {
        await page.waitForSelector(".app-shell", 8000);
        await resize(page, PROBE_WINDOW.width, PROBE_WINDOW.height);
        return suite(page);
      });
      const file = writeResult(`probe-${name}`, {
        suite: name,
        startedAt,
        phase,
        checks,
        summary: summarize(checks, phase),
      });
      results.push({ suite: name, checks, file });
    } catch (error) {
      const failure = [
        check(`suite.${name}.error`, false, {
          expected: "suite completed",
          actual: String(error?.stack || error),
          target: "scripts/ui/probe/suites.mjs",
        }),
      ];
      writeResult(`probe-${name}`, {
        suite: name,
        startedAt,
        phase,
        checks: failure,
        summary: summarize(failure, phase),
      });
      results.push({ suite: name, checks: failure });
    }
  }

  const all = results.flatMap((item) => item.checks);
  const summary = summarize(all, phase);
  const output = { mode: values.mode, phase, suites: results, summary };
  print(output);
  if (!values.soft && summary.failed > 0) process.exitCode = 1;
}

function commandReport() {
  mkdirSync(latestRoot, { recursive: true });
  const files = readdirSync(latestRoot).filter((file) =>
    file.endsWith(".json"),
  );
  const runs = files.map((file) =>
    JSON.parse(readFileSync(join(latestRoot, file), "utf8")),
  );
  const checks = runs.flatMap((run) => run.checks || []);
  const summary = summarize(checks, Number(values.phase));
  const failures = checks.filter((item) => !item.skipped && !item.pass);
  const byTarget = new Map();
  for (const failure of failures) {
    const target = failure.target || "unmapped";
    if (!byTarget.has(target)) byTarget.set(target, []);
    byTarget.get(target).push(failure);
  }
  const lines = [
    "# macOS native UX probe",
    "",
    `Generated: ${new Date().toISOString()}`,
    "",
    `Passed: ${summary.passed} · Failed: ${summary.failed} · Skipped: ${summary.skipped} · Not yet enforced: ${summary.notYetEnforced}`,
    "",
    "## Failures by target",
    "",
  ];
  if (failures.length === 0) {
    lines.push("No failures.", "");
  } else {
    for (const [target, items] of byTarget) {
      lines.push(`### ${target}`, "");
      for (const item of items) {
        lines.push(
          `- \`${item.id}\` (phase ${item.phase}) expected ${JSON.stringify(item.expected)}, actual ${JSON.stringify(item.actual)}`,
        );
        if (item.detail)
          lines.push(`  - ${String(item.detail).split("\n").join("\n    ")}`);
      }
      lines.push("");
    }
  }
  lines.push(
    "## All checks",
    "",
    "| check | phase | result | actual | target |",
    "|---|---|---|---|---|",
  );
  for (const item of checks.sort((a, b) => a.id.localeCompare(b.id))) {
    const result = item.skipped ? "skip" : item.pass ? "pass" : "FAIL";
    lines.push(
      `| ${item.id} | ${item.phase} | ${result} | ${String(JSON.stringify(item.actual) ?? "").slice(0, 160)} | ${item.target || ""} |`,
    );
  }
  const body = `${lines.join("\n")}\n`;
  mkdirSync(resultsRoot, { recursive: true });
  writeFileSync(join(resultsRoot, "report.md"), body);
  writeFileSync(
    join(resultsRoot, "report.json"),
    `${JSON.stringify({ generatedAt: new Date().toISOString(), summary, checks }, null, 2)}\n`,
  );
  process.stdout.write(body);
  if (!values.soft && summary.failed > 0) process.exitCode = 1;
}

const handlers = {
  connect: commandConnect,
  styles: commandStyles,
  dom: commandDom,
  aria: commandAria,
  highlight: commandHighlight,
  shot: commandShot,
  press: commandPress,
  fill: commandFill,
  click: commandClick,
  probe: commandProbe,
  eval: commandEval,
  report: commandReport,
};

try {
  const handler = handlers[command];
  if (!handler) {
    throw new Error(
      `unknown command: ${command} (${Object.keys(handlers).join(", ")})`,
    );
  }
  await handler();
} catch (error) {
  process.stderr.write(`${error?.stack || error}\n`);
  process.exitCode = 1;
}
