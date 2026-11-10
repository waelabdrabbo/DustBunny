import { PluginClient, TauriPage } from "@srsholmes/tauri-playwright";
import { readSession, socketPath } from "./paths.mjs";

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

export async function connect(options = {}) {
  const session = readSession();
  const socket =
    options.socket ||
    process.env.DUSTBUNNY_E2E_SOCKET ||
    session?.socket ||
    socketPath();
  const client = new PluginClient(socket);
  await client.connect();
  const page = new TauriPage(client);
  if (options.timeout) page.setDefaultTimeout(options.timeout);
  return { client, page, session, socket };
}

export async function withPage(fn, options = {}) {
  const context = await connect(options);
  try {
    return await fn(context);
  } finally {
    try {
      context.client.disconnect();
    } catch {
      // the socket may already be gone if the app exited
    }
  }
}

/** Evaluate a function with JSON-serializable arguments inside the webview. */
export function evaluate(page, fn, ...args) {
  const call = `(${fn.toString()})(${args.map((arg) => JSON.stringify(arg)).join(",")})`;
  return page.evaluate(call);
}

export async function waitFor(page, fn, timeout = 5000, interval = 100) {
  const deadline = Date.now() + timeout;
  let last;
  while (Date.now() < deadline) {
    last = await page.evaluate(`(${fn.toString()})()`);
    if (last) return last;
    await sleep(interval);
  }
  return last;
}

export async function goRoute(page, hash, selector, timeout = 6000) {
  await page.evaluate(
    `(function(){ location.hash = ${JSON.stringify(hash)}; return location.hash; })()`,
  );
  if (selector) await page.waitForSelector(selector, timeout);
  await sleep(150);
}

export function appCommand(page, command, args = {}) {
  return page.evaluate(
    `window.__TAURI_INTERNALS__.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`,
  );
}

export async function appInfo(page) {
  return appCommand(page, "app_info");
}

export async function windowInfo(page) {
  try {
    return await appCommand(page, "dev_window_info");
  } catch (error) {
    return { error: String(error) };
  }
}
