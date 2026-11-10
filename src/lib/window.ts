import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "./api";
import type { Theme } from "./types";

export function appReady(): Promise<void> {
  return isTauri()
    ? invoke("app_ready").then(() => undefined)
    : Promise.resolve();
}

export function setWindowTheme(theme: Theme): Promise<void> {
  return isTauri()
    ? invoke("set_window_theme", { theme }).then(() => undefined)
    : Promise.resolve();
}
