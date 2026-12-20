import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow, UserAttentionType } from "@tauri-apps/api/window";
import { isTauri } from "./api";
import type { Theme } from "./types";

export function appReady(): Promise<void> {
  return isTauri()
    ? invoke("app_ready").then(() => undefined)
    : Promise.resolve();
}

/**
 * Opens the Windows 11 Snap Layouts flyout for the focused window and records
 * it, so `dismissSnapLayouts` can close it again.
 */
export async function showSnapLayouts(): Promise<void> {
  if (!isTauri()) return;
  await getCurrentWindow()
    .setFocus()
    .then(() => invoke("plugin:decorum|show_snap_overlay"))
    .then(() => new Promise((resolve) => setTimeout(resolve, 150)))
    .then(() => invoke("snap_layouts_track"))
    .catch(() => {});
}

/** Closes the flyout `showSnapLayouts` opened, if it is still in front. */
export function dismissSnapLayouts(): Promise<void> {
  if (!isTauri()) return Promise.resolve();
  return invoke("snap_layouts_dismiss")
    .then(() => undefined)
    .catch(() => {});
}

export function setWindowTheme(theme: Theme): Promise<void> {
  return isTauri()
    ? invoke("set_window_theme", { theme }).then(() => undefined)
    : Promise.resolve();
}

const BASE_TITLE = "DustBunny";

/** Mission Control and the window menu read this even with the title hidden. */
export async function setWindowTitle(suffix?: string): Promise<void> {
  if (!isTauri()) return;
  const title = suffix ? `${BASE_TITLE} — ${suffix}` : BASE_TITLE;
  await getCurrentWindow()
    .setTitle(title)
    .catch(() => {});
}

let backgroundSignaled = false;

/**
 * A hidden window still has a Dock tile. Work that finished while the app was
 * in the background asks for attention and leaves a badge until it is seen.
 */
export async function signalBackgroundCompletion(title: string): Promise<void> {
  if (!isTauri()) return;
  backgroundSignaled = true;
  const window = getCurrentWindow();
  await Promise.all([
    setWindowTitle(title),
    window.requestUserAttention(UserAttentionType.Critical).catch(() => {}),
    window.setBadgeLabel("•").catch(() => {}),
  ]);
}

export async function clearBackgroundSignal(): Promise<void> {
  if (!isTauri() || !backgroundSignaled) return;
  backgroundSignaled = false;
  const window = getCurrentWindow();
  await Promise.all([window.setBadgeLabel().catch(() => {}), setWindowTitle()]);
}

/** True when the user is looking at another app or the window is hidden. */
export function isInBackground(): boolean {
  return document.hidden || !document.hasFocus();
}

/** Signals the Dock only when the work finished while the window was away. */
export function signalIfInBackground(title: string): void {
  if (isInBackground()) void signalBackgroundCompletion(title);
}
